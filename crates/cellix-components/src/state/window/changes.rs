//! Reject and Accept by a suggested edit on a page, for the one pointed at or the caret's, as on
//! frames. The server settles it, in the text the person saw.

use cellix_render::Grid;
use cellix_wire::state::{CaretStep, CaretsFrom, ObjectId};

use super::{Out, Window};
use crate::look::Look;
use crate::selection::{ChangeChips, Chips};
use crate::state::replica::Replica;

/// A suggestion by where it starts in one revision of a file, in one pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Target {
    pane: usize,
    file: ObjectId,
    revision: u64,
    start: u64,
}

#[derive(Debug, Default)]
pub(super) struct Part {
    pointed: Option<Target>,
    /// Where the pointer was when that was worked out.
    from: Option<(u16, u16)>,
    drawn: Option<(Target, ChangeChips)>,
    visible: Option<(Target, ChangeChips)>,
}

impl Part {
    pub fn begin(&mut self) {
        self.drawn = None;
    }

    pub fn present(&mut self) {
        self.visible = self.drawn;
    }

    pub fn points(&self, x: u16, y: u16) -> bool {
        self.drawn.is_some_and(|(_, c)| c.hit(x, y).is_some())
    }
}

impl Window {
    /// The suggestion to offer on the page in use, and its buttons.
    fn change_offer(&mut self, replica: &Replica) -> Option<(Target, ChangeChips)> {
        let file = self.file()?;
        if self.over().is_some()
            || !self.on_page(self.focus)
            || !self.bars_stand(replica, file)
            || self.multiple.is_some()
            || replica.minor < cellix_wire::state::TRACKING_SINCE
        {
            return None;
        }
        let revision = replica.doc(file)?.head.revision;
        let (page, area) = self.page_at(revision)?;
        let of = |start| Target {
            pane: self.focus,
            file,
            revision,
            start,
        };
        let stands = |t: &Target| *t == of(t.start);
        let mut pointed = self.selection_bar.changes.pointed.filter(stands);
        if self.selection_bar.changes.from != self.hover {
            let (x, y) = self.hover.unwrap_or((u16::MAX, u16::MAX));
            let under = page.change_at(area, x, y);
            // It stays while the pointer is on its buttons, or on the way to them.
            let held = pointed.is_some_and(|p| {
                page.change_chips(area, Some(p.start))
                    .is_some_and(|(at, chips)| {
                        at == p.start
                            && (chips.hit(x, y).is_some() || (under.is_none() && chips.between(y)))
                    })
            });
            if !held {
                pointed = under.map(of);
            }
        }
        let (start, chips) = page.change_chips(area, pointed.map(|p| p.start))?;
        let target = of(start);
        self.selection_bar.changes.from = self.hover;
        self.selection_bar.changes.pointed = pointed;
        Some((target, chips))
    }

    pub(super) fn draw_change_chips(&mut self, replica: &Replica, grid: &mut Grid, look: Look<'_>) {
        let offer = self.change_offer(replica);
        if let Some((_, chips)) = &offer {
            let hover = self.hover;
            chips.draw(grid, Chips { look, hover });
        }
        self.selection_bar.changes.drawn = offer;
    }

    pub(super) fn press_change_chips(
        &mut self,
        replica: &Replica,
        x: u16,
        y: u16,
    ) -> Option<Vec<Out>> {
        let (target, chips) = self.selection_bar.changes.visible?;
        let accept = chips.hit(x, y)?;
        let stands = self.file() == Some(target.file)
            && self.focus == target.pane
            && self.pending() == 0
            && self.multiple.is_none()
            && (replica.doc(target.file))
                .is_some_and(|d| d.known && d.head.revision == target.revision);
        self.selection_bar.changes.pointed = None;
        if !stands {
            self.said = Some("The text changed. Look at the suggestion again".into());
            return Some(Vec::new());
        }
        let from = CaretsFrom::Selection {
            anchor: target.start,
            head: target.start,
        };
        let step = CaretStep::SettleChange { accept, all: false };
        Some(self.caret_step_from(replica, target.file, from, step))
    }
}
