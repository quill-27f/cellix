//! What a window's rows showed the person, and since when, so that a press acts on the row
//! they saw: a list that changed between the frame they looked at and their press must not
//! hand the press to whatever row is there now (claude-state's finding for 0.39.2).
//!
//! Each draw of a window has a number (`Draws`). A window this process draws shows each draw
//! as it's made; a server's window shows one once its client acknowledges the frame made from
//! it, so the time a row has stood is the person's, not the server's. A surface notes the rows
//! it drew in each draw, each with its identity (`RowsShown::drew`), and a press reads what
//! the row showed (`RowsShown::at`): the identity, and since when the row has shown it. A
//! button that approves, discards, removes or starts something takes a press only once its row
//! has stood `DIALOG_ARM` (`stood`), as a dialog's buttons do.
//!
//! A row's buttons are noted as they were drawn, each with its columns (`drew_with`), and a
//! press acts only on a button the window showed under it (`pressed`): not on plain text, nor
//! on a button that appears only on hover until a frame with it is shown, nor where a button
//! has moved to. A row's time goes by its identity only, so a button coming with the hover
//! doesn't start it again; a row that left the window, in any frame shown, and came back does.
//!
//! A server's draw that changed nothing visible makes no frame (`Draws::made`), so the window
//! goes on showing the draw before, and a press reads that one's rows. Where such a draw
//! changed only what a row stands for, not how it looks, a press there reads the identity the
//! row had before: the surface finds it gone and refuses, and what it says on refusing changes
//! the screen, so a frame goes with the new identity and the next press, once it has stood,
//! takes it. A window slow to acknowledge, or hidden, goes on reading the rows of the last
//! frame it acknowledged; the server sends it no more than three frames meanwhile, and none of
//! those is ever dropped here before it's shown.

#![allow(
    dead_code,
    reason = "0.39.2's surfaces come in their own commits, each using a part: drop this once Clippy is clean without it"
)]

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How many shown draws are kept, how many draws are remembered as having made a frame or
/// not, and how many draws a surface keeps waiting to be shown before it drops one that made
/// no frame. A frame's own draw waits however many come after it.
const KEPT: usize = 64;

/// A window's draws, by number, and when it showed them.
#[derive(Debug, Default)]
pub(crate) struct Draws {
    number: u64,
    /// The draws shown, oldest first, as (number, since when).
    shown: VecDeque<(u64, Instant)>,
    /// Draws a server made a frame from, and draws it made none from (`made`).
    framed: VecDeque<u64>,
    unframed: VecDeque<u64>,
}

impl Draws {
    /// A draw starts: its number. A window that shows what it draws (`on_ack` false) shows it
    /// now; a server's shows it when its frame is acknowledged (`shown`).
    pub(crate) fn begin(&mut self, on_ack: bool, now: Instant) -> u64 {
        self.number += 1;
        if !on_ack {
            self.shown(self.number, now);
        }
        self.number
    }

    /// The number of the last draw.
    pub(crate) fn number(&self) -> u64 {
        self.number
    }

    /// A server made a frame from draw `number`, or none (`frame` false) since nothing
    /// visible changed: the window shows no draw of its own for that one.
    pub(crate) fn made(&mut self, number: u64, frame: bool) {
        let list = if frame {
            &mut self.framed
        } else {
            &mut self.unframed
        };
        list.push_back(number);
        while list.len() > KEPT {
            list.pop_front();
        }
    }

    /// The window shows draw `number`, from `now`: acknowledgements only go forward.
    pub(crate) fn shown(&mut self, number: u64, now: Instant) {
        if self.shown.back().is_some_and(|(last, _)| *last >= number) {
            return;
        }
        self.shown.push_back((number, now));
        while self.shown.len() > KEPT {
            self.shown.pop_front();
        }
    }

    /// When draw `number` came on the window: with the first draw shown from it on.
    fn shown_at(&self, number: u64) -> Option<Instant> {
        self.shown
            .iter()
            .find(|(shown, _)| *shown >= number)
            .map(|(_, at)| *at)
    }

    /// The last draw shown before draw `before`.
    fn last_shown_before(&self, before: u64) -> u64 {
        (self.shown.iter().rev())
            .map(|(number, _)| *number)
            .find(|number| *number < before)
            .unwrap_or(0)
    }

    /// Whether a draw after `after` and before `before` was shown, or made a frame that a
    /// later acknowledgement showed with its own.
    fn shown_between(&self, after: u64, before: u64) -> bool {
        let between = |n: &u64| after < *n && *n < before;
        self.shown.iter().any(|(n, _)| between(n)) || self.framed.iter().any(between)
    }

    fn framed(&self, number: u64) -> bool {
        self.framed.contains(&number)
    }

    fn unframed(&self, number: u64) -> bool {
        self.unframed.contains(&number)
    }
}

/// A row as drawn: its `y`, its identity, and its buttons, each as (which, first column, the
/// column after its last).
pub(crate) type Row<K, B> = (u16, K, Vec<(B, u16, u16)>);

/// One surface's rows as its window showed them: each row by its `y`, with the identity drawn
/// there (a key, an id, a path, a hunk's text), the buttons it had, and since when the row has
/// shown that identity. `B` names a row's buttons, where it has any.
#[derive(Debug)]
pub(crate) struct RowsShown<K, B = ()> {
    /// Drawn and not yet shown, oldest first, as (the draw's number, its rows).
    drawn: Vec<(u64, Vec<Row<K, B>>)>,
    /// What the window shows: each row, and since when it has shown its identity.
    shown: Vec<(Row<K, B>, Instant)>,
    /// The draw `shown` is from.
    shown_draw: u64,
}

impl<K, B> Default for RowsShown<K, B> {
    fn default() -> Self {
        Self {
            drawn: Vec::new(),
            shown: Vec::new(),
            shown_draw: 0,
        }
    }
}

impl<K: PartialEq + Clone, B: Copy> RowsShown<K, B> {
    /// This surface drew `rows` in the draw going on (`Draws::begin`), with no buttons. A draw
    /// it isn't in drew none of its rows, so they're gone from the window once that draw is
    /// shown.
    pub(crate) fn drew(&mut self, draws: &Draws, rows: Vec<(u16, K)>) {
        let rows = rows.into_iter().map(|(y, key)| (y, key, Vec::new()));
        self.drew_with(draws, rows.collect());
    }

    /// The same, with each row's buttons as drawn in this draw: only those really drawn, so a
    /// button shown on hover is listed only in a draw with the hover.
    pub(crate) fn drew_with(&mut self, draws: &Draws, rows: Vec<Row<K, B>>) {
        let number = draws.number();
        // The draw going on is shown already in a window this process draws, and this
        // surface is in it.
        self.settle(draws, number);
        if let Some(last) = self.drawn.last_mut()
            && last.0 == number
        {
            last.1 = rows;
            return;
        }
        self.drawn.push((number, rows));
        // Only a draw no frame is known to have been made from may go, oldest first.
        if self.drawn.len() > KEPT
            && let Some(at) = self.drawn.iter().position(|(n, _)| !draws.framed(*n))
        {
            self.drawn.remove(at);
        }
    }

    /// Takes in what the window has shown since: each draw it shows in turn, a row keeping
    /// its time where the same identity stays on it. A draw that made no frame never showed.
    /// Draws from `drawing` on are still being drawn: none of them took this surface's rows
    /// away.
    fn settle(&mut self, draws: &Draws, drawing: u64) {
        while let Some((number, _)) = self.drawn.first() {
            if draws.unframed(*number) {
                self.drawn.remove(0);
                continue;
            }
            let Some(at) = draws.shown_at(*number) else {
                break;
            };
            let (number, rows) = self.drawn.remove(0);
            // A frame shown between without this surface took its rows away, whether or not
            // anything looked in the meantime.
            let shown = if draws.shown_between(self.shown_draw, number) {
                Vec::new()
            } else {
                std::mem::take(&mut self.shown)
            };
            self.shown = rows
                .into_iter()
                .map(|(y, key, buttons)| {
                    let since = shown
                        .iter()
                        .find(|((was_y, was, _), _)| *was_y == y && *was == key)
                        .map_or(at, |(_, since)| *since);
                    ((y, key, buttons), since)
                })
                .collect();
            self.shown_draw = number;
        }
        // A draw shown since without this surface in it took its rows away: every draw still
        // waiting comes after it.
        let last = draws.last_shown_before(drawing);
        if last > self.shown_draw {
            self.shown.clear();
            self.shown_draw = last;
        }
    }

    /// What row `y` shows on the window: its identity and since when it has shown it.
    pub(crate) fn at(&mut self, draws: &Draws, y: u16) -> Option<(&K, Instant)> {
        self.settle(draws, u64::MAX);
        self.shown
            .iter()
            .find(|((row, ..), _)| *row == y)
            .map(|((_, key, _), since)| (key, *since))
    }

    /// The button the window showed under column `x` of row `y`: which, the row's identity,
    /// and since when the row has shown it. None where it showed no button there.
    pub(crate) fn pressed(&mut self, draws: &Draws, x: u16, y: u16) -> Option<(&K, B, Instant)> {
        self.settle(draws, u64::MAX);
        let ((_, key, buttons), since) = self.shown.iter().find(|((row, ..), _)| *row == y)?;
        let (button, ..) = buttons
            .iter()
            .find(|(_, from, to)| (*from..*to).contains(&x))?;
        Some((key, *button, *since))
    }

    /// Every row the window shows, as (y, identity, since when).
    #[cfg(test)]
    pub(crate) fn rows(&mut self, draws: &Draws) -> Vec<(u16, &K, Instant)> {
        self.settle(draws, u64::MAX);
        let rows = self.shown.iter();
        rows.map(|((y, key, _), since)| (*y, key, *since)).collect()
    }
}

/// A row shown `since` has stood long enough by `now` for a press that loses or starts
/// something: `arm` is `DIALOG_ARM`, or nothing in a unit test that doesn't ask for it.
pub(crate) fn stood(since: Instant, now: Instant, arm: Duration) -> bool {
    now.saturating_duration_since(since) >= arm
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARM: Duration = Duration::from_millis(300);

    /// A window this process draws shows each draw at once; a row keeps its time while its
    /// identity stays, and starts again when another moves under it.
    #[test]
    fn a_row_shown_at_once_keeps_its_time_until_another_moves_under_it() {
        let start = Instant::now();
        let mut draws = Draws::default();
        let mut rows: RowsShown<&str> = RowsShown::default();
        draws.begin(false, start);
        rows.drew(&draws, vec![(3, "a"), (5, "b")]);
        assert_eq!(rows.at(&draws, 3), Some((&"a", start)));
        assert_eq!(rows.at(&draws, 4), None);
        let later = start + Duration::from_millis(200);
        draws.begin(false, later);
        // A row above went: b moved up to 3.
        rows.drew(&draws, vec![(3, "b")]);
        let (key, since) = rows.at(&draws, 3).unwrap();
        assert_eq!((*key, since), ("b", later));
        assert!(!stood(since, later + Duration::from_millis(100), ARM));
        assert!(stood(since, later + ARM, ARM));
        draws.begin(false, later + ARM);
        rows.drew(&draws, vec![(3, "b")]);
        assert_eq!(rows.at(&draws, 3).map(|(_, s)| s), Some(later), "b stayed");
    }

    /// A server's window shows a draw once its frame is acknowledged: until then a press reads
    /// the rows of the frame before, and the new row's time starts at the acknowledgement.
    #[test]
    fn a_server_s_window_shows_rows_from_the_acknowledgement() {
        let start = Instant::now();
        let mut draws = Draws::default();
        let mut rows: RowsShown<&str> = RowsShown::default();
        let first = draws.begin(true, start);
        rows.drew(&draws, vec![(3, "a")]);
        assert_eq!(rows.at(&draws, 3), None, "nothing shown before the ack");
        let acked = start + Duration::from_millis(50);
        draws.shown(first, acked);
        assert_eq!(rows.at(&draws, 3), Some((&"a", acked)));
        let second = draws.begin(true, start + Duration::from_millis(100));
        rows.drew(&draws, vec![(3, "b")]);
        assert_eq!(
            rows.at(&draws, 3).map(|(k, _)| *k),
            Some("a"),
            "b not shown yet"
        );
        let acked = start + Duration::from_millis(900);
        draws.shown(second, acked);
        assert_eq!(rows.at(&draws, 3), Some((&"b", acked)));
    }

    /// A draw that made no frame is shown with the next that did, and an acknowledgement of a
    /// later frame shows every draw before it.
    #[test]
    fn a_later_acknowledgement_shows_the_draws_before_it() {
        let start = Instant::now();
        let mut draws = Draws::default();
        let mut rows: RowsShown<&str> = RowsShown::default();
        let one = draws.begin(true, start);
        rows.drew(&draws, vec![(3, "a")]);
        let two = draws.begin(true, start);
        rows.drew(&draws, vec![(3, "b")]);
        let acked = start + Duration::from_millis(40);
        draws.shown(two, acked);
        assert_eq!(rows.at(&draws, 3), Some((&"b", acked)));
        draws.shown(one, acked + ARM);
        assert_eq!(
            rows.at(&draws, 3),
            Some((&"b", acked)),
            "acks go forward only"
        );
    }

    /// A server's window keeps the rows of the frame it acknowledged however many draws come
    /// after that make no frame (a clock, an agent's output elsewhere): a press still reads
    /// them, not nothing.
    #[test]
    fn draws_that_make_no_frame_leave_the_rows_shown() {
        let start = Instant::now();
        let mut draws = Draws::default();
        let mut rows: RowsShown<&str> = RowsShown::default();
        let shown = draws.begin(true, start);
        rows.drew(&draws, vec![(3, "a")]);
        draws.made(shown, true);
        draws.shown(shown, start);
        for _ in 0..100 {
            let n = draws.begin(true, start);
            rows.drew(&draws, vec![(3, "a")]);
            draws.made(n, false);
        }
        assert_eq!(rows.at(&draws, 3), Some((&"a", start)));
    }

    /// The same while its frame is still on its way: a sent frame's draw waits for its
    /// acknowledgement however many draws without a frame come after it.
    #[test]
    fn a_sent_frame_s_rows_wait_for_its_acknowledgement() {
        let start = Instant::now();
        let mut draws = Draws::default();
        let mut rows: RowsShown<&str> = RowsShown::default();
        let sent = draws.begin(true, start);
        rows.drew(&draws, vec![(3, "a")]);
        draws.made(sent, true);
        for _ in 0..100 {
            let n = draws.begin(true, start);
            rows.drew(&draws, vec![(3, "a")]);
            // Not known yet for the last: its frame is being made.
            draws.made(n, false);
        }
        assert_eq!(rows.at(&draws, 3), None, "not shown yet");
        let acked = start + ARM;
        draws.shown(sent, acked);
        assert_eq!(rows.at(&draws, 3), Some((&"a", acked)));
    }

    /// A draw that changed what a row stands for but not how it looks makes no frame, so the
    /// row goes on reading as it was: a press there is refused by its surface, the refusal's
    /// words make a frame, and once that's shown and has stood, the next press takes the new
    /// identity. One press more, not never.
    #[test]
    fn a_row_that_changed_only_its_identity_is_taken_one_press_later() {
        let start = Instant::now();
        let mut draws = Draws::default();
        let mut rows: RowsShown<&str> = RowsShown::default();
        let one = draws.begin(true, start);
        rows.drew(&draws, vec![(3, "a")]);
        draws.made(one, true);
        draws.shown(one, start);
        // b looks as a did: no frame.
        let same_look = draws.begin(true, start + ARM);
        rows.drew(&draws, vec![(3, "b")]);
        draws.made(same_look, false);
        assert_eq!(
            rows.at(&draws, 3).map(|(k, _)| *k),
            Some("a"),
            "the press is refused"
        );
        // The refusal is said on the status row: that's a frame, with b.
        let said = draws.begin(true, start + ARM);
        rows.drew(&draws, vec![(3, "b")]);
        draws.made(said, true);
        let acked = start + ARM + Duration::from_millis(30);
        draws.shown(said, acked);
        let (key, since) = rows.at(&draws, 3).unwrap();
        assert_eq!((*key, since), ("b", acked));
        assert!(stood(since, acked + ARM, ARM), "the next press takes b");
    }

    /// A window slow to acknowledge, or hidden, reads the rows of the last frame it
    /// acknowledged, never none; when it acknowledges the later ones, theirs.
    #[test]
    fn a_slow_or_hidden_window_reads_the_last_frame_it_acknowledged() {
        let start = Instant::now();
        let mut draws = Draws::default();
        let mut rows: RowsShown<&str> = RowsShown::default();
        let one = draws.begin(true, start);
        rows.drew(&draws, vec![(3, "a")]);
        draws.made(one, true);
        draws.shown(one, start);
        // Three frames out, as many as a server sends unacknowledged, and nothing more drawn.
        let mut last = one;
        for _ in 0..3 {
            last = draws.begin(true, start);
            rows.drew(&draws, vec![(3, "b")]);
            draws.made(last, true);
        }
        for _ in 0..10 {
            assert_eq!(rows.at(&draws, 3).map(|(k, _)| *k), Some("a"));
        }
        let acked = start + ARM * 4;
        draws.shown(last, acked);
        assert_eq!(rows.at(&draws, 3), Some((&"b", acked)));
    }

    /// A row that left the window and came back starts its time again, with no press between
    /// to notice it went: on a server's window whichever of its frames were acknowledged one
    /// by one, and on a window this process draws (codex-106's review of 0.39.2, 7).
    #[test]
    fn a_row_that_left_and_came_back_starts_its_time_again() {
        for acks in [vec![0, 1, 2], vec![0, 2], vec![2]] {
            let start = Instant::now();
            let mut draws = Draws::default();
            let mut rows: RowsShown<&str> = RowsShown::default();
            let mut numbers = Vec::new();
            for with in [true, false, true] {
                let n = draws.begin(true, start);
                if with {
                    rows.drew(&draws, vec![(3, "a")]);
                }
                draws.made(n, true);
                numbers.push(n);
            }
            for &i in &acks {
                draws.shown(numbers[i], start + ARM * (i as u32 + 1));
            }
            let back = start + ARM * 3;
            assert_eq!(rows.at(&draws, 3), Some((&"a", back)), "acks {acks:?}");
        }
        let start = Instant::now();
        let mut draws = Draws::default();
        let mut rows: RowsShown<&str> = RowsShown::default();
        for (i, with) in [true, false, true].into_iter().enumerate() {
            draws.begin(false, start + ARM * i as u32);
            if with {
                rows.drew(&draws, vec![(3, "a")]);
            }
        }
        assert_eq!(
            rows.at(&draws, 3),
            Some((&"a", start + ARM * 2)),
            "drawn here"
        );
    }

    /// A press acts on a button only where the frame shown had it: not on the row's plain
    /// text, nor on a button drawn only on hover before a frame with the hover is shown, nor
    /// where a button has moved from. The hover's button doesn't start the row's time again.
    #[test]
    fn a_press_finds_only_a_button_the_window_showed() {
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Button {
            Close,
            Give,
        }
        let start = Instant::now();
        let mut draws = Draws::default();
        let mut rows: RowsShown<&str, Button> = RowsShown::default();
        let one = draws.begin(true, start);
        rows.drew_with(&draws, vec![(3, "a", vec![(Button::Give, 10, 16)])]);
        draws.made(one, true);
        draws.shown(one, start);
        assert_eq!(
            rows.pressed(&draws, 12, 3),
            Some((&"a", Button::Give, start))
        );
        assert_eq!(rows.pressed(&draws, 2, 3), None, "the row's words");
        assert_eq!(rows.pressed(&draws, 12, 4), None, "another row");
        // The hover brings Close at the row's end, in a frame not yet shown.
        let hover = draws.begin(true, start + ARM);
        let both = vec![(Button::Close, 20, 22), (Button::Give, 10, 16)];
        rows.drew_with(&draws, vec![(3, "a", both)]);
        draws.made(hover, true);
        assert_eq!(rows.pressed(&draws, 21, 3), None, "Close isn't shown yet");
        let acked = start + ARM * 2;
        draws.shown(hover, acked);
        assert_eq!(
            rows.pressed(&draws, 21, 3),
            Some((&"a", Button::Close, start)),
            "same row"
        );
        // Give moves; a press where it was finds nothing.
        let moved = draws.begin(true, acked);
        rows.drew_with(&draws, vec![(3, "a", vec![(Button::Give, 30, 36)])]);
        draws.made(moved, true);
        draws.shown(moved, acked);
        assert_eq!(rows.pressed(&draws, 12, 3), None);
        assert_eq!(
            rows.pressed(&draws, 31, 3).map(|(_, b, _)| b),
            Some(Button::Give)
        );
    }

    /// A shown draw the surface wasn't in took its rows off the window.
    #[test]
    fn a_shown_draw_without_the_surface_takes_its_rows_away() {
        let start = Instant::now();
        let mut draws = Draws::default();
        let mut rows: RowsShown<&str> = RowsShown::default();
        draws.begin(false, start);
        rows.drew(&draws, vec![(3, "a")]);
        assert!(rows.at(&draws, 3).is_some());
        draws.begin(false, start);
        assert_eq!(rows.at(&draws, 3), None);
        assert!(rows.rows(&draws).is_empty());
    }

    /// On a server's window too, while the surface's next draw is still on its way.
    #[test]
    fn a_shown_draw_without_the_surface_takes_its_rows_away_before_its_next() {
        let start = Instant::now();
        let mut draws = Draws::default();
        let mut rows: RowsShown<&str> = RowsShown::default();
        let one = draws.begin(true, start);
        rows.drew(&draws, vec![(3, "a")]);
        draws.shown(one, start);
        let without = draws.begin(true, start);
        let three = draws.begin(true, start);
        rows.drew(&draws, vec![(3, "a")]);
        draws.shown(without, start + ARM);
        assert_eq!(
            rows.at(&draws, 3),
            None,
            "the window shows the draw without it"
        );
        let back = start + ARM * 2;
        draws.shown(three, back);
        assert_eq!(
            rows.at(&draws, 3),
            Some((&"a", back)),
            "back, its time again"
        );
    }
}
