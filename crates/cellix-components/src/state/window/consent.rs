//! The card where an agent asks to start another, in a state window (1.107). A press answers
//! only the card this window's screen showed, whole and long enough to be read, and names it,
//! so the server holds it to that question.

use std::time::Instant;

use cellix_render::{Cell, Grid, Rect};
use cellix_wire::consent::{Choice, Consent};
use cellix_wire::state::{Action, SHELL};
use cellix_wire::{Input, MouseKind};

use super::side::Side;
use super::{Out, QUESTION_WAIT, Window, question};
use crate::acp::{CARD_CHANGED, CARD_JUST_CAME};
use crate::consent::{CARD_HIDDEN, Card, Place};
use crate::look::Look;
use crate::state::replica::Replica;

const CHOICES: [Choice; 3] = [Choice::Deny, Choice::Always, Choice::Allow];

/// The card as one draw left it.
#[derive(Clone, Debug)]
struct Drawn {
    ask: Consent,
    card: Card,
    nudge: f32,
    /// All it asks stands in view, with nothing over it.
    whole: bool,
    /// Deny does, whatever covers the rest.
    deny: bool,
}

impl Drawn {
    /// Its cells where Deny is.
    fn deny_cells(&self) -> Rect {
        let (cells, x) = &self.card.buttons[0];
        Rect::new(*x, self.card.row(), cells.chars().count() as u16, 1)
    }
}

#[derive(Debug)]
struct Seen {
    drawn: Drawn,
    /// Since when it has stood there, and since when whole.
    since: Instant,
    whole_since: Instant,
}

/// The paint so far, and the cells of the card and of Deny, as it drew them.
type Check = (usize, [Vec<Cell>; 2]);

#[derive(Debug, Default)]
pub(super) struct Part {
    drawn: Option<Drawn>,
    check: Option<Check>,
    visible: Option<Seen>,
    /// The card answered, and when: a second press of a double one says nothing more.
    sent: Option<(String, Instant)>,
}

fn cells(area: Rect, grid: &Grid) -> Vec<Cell> {
    (area.y..area.bottom().min(grid.height()))
        .flat_map(|y| (area.x..area.right().min(grid.width())).map(move |x| (x, y)))
        .map(|(x, y)| grid.cell(x, y).clone())
        .collect()
}

impl Part {
    pub(super) fn begin(&mut self) {
        self.drawn = None;
        self.check = None;
    }

    /// Whether what was drawn since covers it.
    pub(super) fn finish(&mut self, grid: &Grid) {
        let (Some((mark, [card, deny])), Some(drawn)) = (self.check.take(), &mut self.drawn) else {
            return;
        };
        let stands = |area: Rect, before: &[Cell]| {
            let units = |n: u16| cellix_render::units(f32::from(n));
            let inside = (
                units(area.x) + 1,
                units(area.y) + 1,
                units(area.right()) - 1,
                units(area.bottom()) - 1,
            );
            area.right() <= grid.width()
                && area.bottom() <= grid.height()
                && cells(area, grid) == before
                && !grid.paint_since(mark).iter().any(|p| p.inks_in(inside))
        };
        drawn.whole &= stands(drawn.card.area, &card);
        drawn.deny = stands(drawn.deny_cells(), &deny);
    }

    /// Whether it stands on the screen now.
    pub(super) fn up(&self) -> bool {
        self.visible.is_some()
    }

    pub(super) fn presented(&mut self, now: Instant) {
        let Some(drawn) = self.drawn.clone().filter(|_| self.check.is_none()) else {
            self.visible = None;
            return;
        };
        let same = (self.visible.as_ref()).filter(|s| {
            s.drawn.ask == drawn.ask
                && s.drawn.card.area == drawn.card.area
                && s.drawn.card.buttons == drawn.card.buttons
        });
        let whole = same.filter(|s| s.drawn.whole && drawn.whole);
        self.visible = Some(Seen {
            since: (same.filter(|s| s.drawn.deny && drawn.deny)).map_or(now, |s| s.since),
            whole_since: whole.map_or(now, |s| s.whole_since),
            drawn,
        });
    }

    pub(super) fn unseen(&mut self) {
        self.begin();
        self.visible = None;
    }
}

impl Window {
    /// Whether anything of the window's stands over it, as on frames.
    fn consent_waits(&self, replica: &Replica) -> bool {
        self.menu.is_some()
            || self.palette.is_open()
            || self.prompt.is_some()
            || self.discard_prompt()
            || self.plan.feedback.is_some()
            || self.comments.emoji.is_some()
            || self.page.confirm.is_some()
            || question::asked(replica).is_some()
    }

    /// Whether anything stands over the window's files and pages, for the client's own tips.
    pub fn overlay_is_open(&self, replica: &Replica) -> bool {
        self.worktree.is_some()
            || self.editing_runner()
            || self.comments.todo.is_some()
            || self.comments.inspecting.is_some()
            || self.consent_waits(replica)
    }

    pub(super) fn draw_consent(&mut self, grid: &mut Grid, look: Look, replica: &Replica) {
        let Some(ask) = replica.shell.consent.as_deref() else {
            return;
        };
        if self.consent_waits(replica) {
            return;
        }
        let layout = self.layout();
        let place = Place {
            // At the left it leaves the corner to the file.
            pane: layout.side.filter(|side| !side.left).map(Side::whole),
            size: self.size,
        };
        let agents = self.agents_layout();
        let probe = Card::new(&self.card_surface(look, None), &place, ask);
        let in_pane = (place.pane).is_some_and(|p| p.contains(probe.area.x, probe.area.y));
        let edges = super::stopped::Edges::new(look, &layout, (self.size.0, agents, in_pane));
        let surface = self.card_surface(look, Some(&edges));
        let whole = probe.draw(&surface, ask, grid);
        let drawn = Drawn {
            ask: ask.clone(),
            nudge: surface.card_button_nudge(),
            card: probe,
            whole,
            deny: true,
        };
        let before = [
            cells(drawn.card.area, grid),
            cells(drawn.deny_cells(), grid),
        ];
        // No caret shows through it.
        let area = drawn.card.area;
        if grid.cursor.is_some_and(|(x, y)| area.contains(x, y)) {
            (grid.caret, grid.cursor) = (None, None);
        }
        self.consent.check = Some((grid.mark_paint(), before));
        self.consent.drawn = Some(drawn);
    }

    /// Whether the pointer is on one of its buttons, for the hand, or on the card at all.
    pub(super) fn over_consent(&self) -> Option<bool> {
        let seen = self.consent.visible.as_ref()?;
        let (x, y) = self.pointer;
        (seen.drawn.card.area.contains(x as u16, y as u16)).then(|| {
            seen.drawn
                .card
                .button_at(self.pointer, seen.drawn.nudge)
                .is_some()
        })
    }

    /// A press on the card, which takes every press on it. None for one elsewhere.
    pub(super) fn press_consent(&mut self, replica: &Replica, input: &Input) -> Option<Vec<Out>> {
        let Input::Mouse {
            kind: MouseKind::Left,
            x,
            y,
            ..
        } = input
        else {
            return None;
        };
        if self.consent_waits(replica) {
            return None;
        }
        let (at, now) = ((*x as u16, *y as u16), Instant::now());
        let Some(seen) = &self.consent.visible else {
            // Drawn, and not known to have reached the screen: nothing there was read.
            let new = self.consent.drawn.as_ref()?;
            return new.card.area.contains(at.0, at.1).then(|| {
                self.said = Some(CARD_JUST_CAME.into());
                Vec::new()
            });
        };
        if !seen.drawn.card.area.contains(at.0, at.1) {
            return None;
        }
        let Some(which) = seen.drawn.card.button_at((*x, *y), seen.drawn.nudge) else {
            return Some(Vec::new());
        };
        let card = seen.drawn.ask.card.clone();
        let again = std::time::Duration::from_millis(500);
        if (self.consent.sent.as_ref())
            .is_some_and(|(of, when)| *of == card && now.duration_since(*when) < again)
        {
            return Some(Vec::new());
        }
        let choice = CHOICES[which];
        let (stands, since) = if choice == Choice::Deny {
            (seen.drawn.deny, seen.since)
        } else {
            (seen.drawn.whole, seen.whole_since)
        };
        let stood = now.saturating_duration_since(since);
        let refused = if replica.shell.consent.as_deref() != Some(&seen.drawn.ask) {
            Some(CARD_CHANGED)
        } else if !stands {
            Some(CARD_HIDDEN)
        } else if stood < QUESTION_WAIT {
            Some(CARD_JUST_CAME)
        } else {
            None
        };
        if let Some(why) = refused {
            self.said = Some(why.into());
            return Some(Vec::new());
        }
        self.consent.sent = Some((card.clone(), now));
        let ms = u32::try_from(stood.as_millis()).unwrap_or(u32::MAX);
        Some(self.act_on(replica, SHELL, Action::Consent { card, choice, ms }))
    }
}
