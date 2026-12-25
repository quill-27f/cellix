//! What a window's rows showed the person, and since when, so that a press acts on the row
//! they saw: a list that changed between the frame they looked at and their press must not
//! hand the press to whatever row is there now (claude-state's finding for 0.39.2).
//!
//! Each draw of a window has a number (`Draws`), and no draw says it was shown: a server's window
//! shows one once its client acknowledges the frame made from it, and one this process draws
//! once it was written to the terminal (`App::presented`). A draw can go unwritten, as under a
//! scroll, and one that counted itself let a press on the old screen answer what had come since
//! (codex-review on d84ae682a). A surface notes the rows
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
//!
//! A window that can't be seen, covered by something of its own, behind another tab, hidden,
//! minimised or unfocused, gives no row its time (`Draws::cover`, #185): every row starts its
//! time again once the window is seen (`Draws::uncover`), so no button's time crosses a cover.
//! What a surface took as read before keeps that of its own (a card's rows read).

#![allow(
    dead_code,
    reason = "0.39.2's surfaces come in their own commits, each using a part: drop this once Clippy is clean without it"
)]

use std::cell::RefCell;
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
    /// The newest of `unframed` no longer kept: up to it, a draw not in `framed` made none.
    unframed_to: u64,
    /// The spells the window couldn't be seen, oldest first, as (from, until): until is None
    /// while it still can't (#185).
    covered: VecDeque<(Instant, Option<Instant>)>,
    /// The end of the newest spell no longer kept: no row's time starts before it.
    floor: Option<Instant>,
}

/// How far off a row's time stands while its window can't be seen: it never stands by then.
const UNSEEN: Duration = Duration::from_secs(10 * 365 * 24 * 60 * 60);

impl Draws {
    /// A draw starts: its number. The window shows it once that's said (`shown`).
    fn begin(&mut self) -> u64 {
        self.number += 1;
        self.number
    }

    /// The last draw, where the window doesn't show it yet.
    pub(crate) fn unshown(&self) -> Option<u64> {
        let shown = self.shown.back().map_or(0, |(number, _)| *number);
        (self.number > shown).then_some(self.number)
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
            let gone = list.pop_front();
            if !frame {
                self.unframed_to = gone.unwrap_or_default();
            }
        }
    }

    /// The draws since the last one shown that may be on the screen already, their
    /// acknowledgement held or on its way: all but those that made no frame.
    fn painted_since(&self) -> Vec<u64> {
        let last = self.shown.back().map_or(0, |(number, _)| *number);
        let framed = self.framed.iter().copied().filter(|n| *n > last);
        let unsaid = (last.max(self.unframed_to) + 1..=self.number)
            .filter(|n| !self.framed.contains(n) && !self.unframed.contains(n));
        framed.chain(unsaid).collect()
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

    /// Whether the window showed draw `number`, where the person could see it.
    pub(crate) fn seen(&self, number: u64) -> bool {
        self.shown_at(number).is_some() && !self.is_covered()
    }

    /// When draw `number` came on the window: with the first draw shown from it on.
    fn shown_at(&self, number: u64) -> Option<Instant> {
        self.shown
            .iter()
            .find(|(shown, _)| *shown >= number)
            .map(|(_, at)| *at)
    }

    /// The first draw shown by its own number from `number` on.
    fn first_shown_from(&self, number: u64) -> Option<u64> {
        (self.shown.iter().map(|(shown, _)| *shown)).find(|shown| *shown >= number)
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

    /// The window can't be seen from `now`, covered, behind, hidden or unfocused (#185): no
    /// row's time runs until it's seen again, and every row's starts again then. At once,
    /// with or without a frame after it.
    pub(crate) fn cover(&mut self, now: Instant) {
        if self.is_covered() {
            return;
        }
        self.covered.push_back((now, None));
        while self.covered.len() > KEPT {
            // Only the newest can still be open, so one forgotten has ended: nothing starts
            // before that end, as nothing shown before it could (codex-106).
            if let Some((_, Some(until))) = self.covered.pop_front() {
                self.floor = Some(self.floor.map_or(until, |floor| floor.max(until)));
            }
        }
    }

    /// The window is seen again from `now`: the times its cover stopped start now.
    pub(crate) fn uncover(&mut self, now: Instant) {
        if let Some((_, until @ None)) = self.covered.back_mut() {
            *until = Some(now);
        }
    }

    /// Whether the window can't be seen now.
    pub(crate) fn is_covered(&self) -> bool {
        self.covered
            .back()
            .is_some_and(|(_, until)| until.is_none())
    }

    /// Since when a row the window has shown from `since` has stood where the person could
    /// see it: from the end of the last cover after it was shown, and, while the window is
    /// covered, never (claude-1, codex-106: no button's time crosses a cover).
    pub(crate) fn seen_since(&self, since: Instant) -> Instant {
        let mut since = self.floor.map_or(since, |floor| since.max(floor));
        for (from, until) in &self.covered {
            if until.is_some_and(|until| until <= since) {
                continue;
            }
            since = until.unwrap_or(*from + UNSEEN);
        }
        since
    }

    fn unframed(&self, number: u64) -> bool {
        self.unframed.contains(&number)
    }
}

/// A draw that makes what a window shows, begun: only by one of these does a surface note what
/// it drew. A draw that only measures, as Find reading a page into a grid of its own, has none
/// to pass on, so nothing it draws can be taken for what the person saw: it was, and a change
/// nobody had seen was accepted (codex-review on 8ae5df6da).
pub(crate) struct Recording<'a>(&'a RefCell<Draws>);

/// What a draw is given to note its rows by: none in one that measures.
pub(crate) type Record<'a> = Option<&'a Recording<'a>>;

impl<'a> Recording<'a> {
    /// A window's draw starts (`Draws::begin`).
    pub(crate) fn begin(draws: &'a RefCell<Draws>) -> Self {
        draws.borrow_mut().begin();
        Self(draws)
    }

    pub(crate) fn draws(&self) -> std::cell::Ref<'a, Draws> {
        self.0.borrow()
    }
}

/// A row as drawn: its `y`, its identity, and its buttons, each as (which, first column, the
/// column after its last).
pub(crate) type Row<K, B> = (u16, K, Vec<(B, u16, u16)>);

/// A surface in one draw: the draw's number and its rows, or None with something over them.
type Drawn<K, B> = (u64, Option<Vec<Row<K, B>>>);

/// One surface's rows as its window showed them: each row by its `y`, with the identity drawn
/// there (a key, an id, a path, a hunk's text), the buttons it had, and since when the row has
/// shown that identity. `B` names a row's buttons, where it has any.
#[derive(Debug)]
pub(crate) struct RowsShown<K, B = ()> {
    /// Drawn and not yet shown, oldest first, as (the draw's number, its rows).
    /// None for rows is a draw that had something over them: the window goes on having shown
    /// what it had before (`note_kept`).
    drawn: Vec<Drawn<K, B>>,
    /// What the window shows: each row, and since when it has shown its identity.
    shown: Vec<(Row<K, B>, Instant)>,
    /// The draw `shown` is from.
    shown_draw: u64,
    /// For each row shown, the identities it showed before its own, newest first, each with
    /// since when, for as long as the row stayed on the window: what a press may still count a
    /// button's time from, where only another part of its row changed (claude-1).
    earlier: Vec<(u16, Vec<(K, Instant)>)>,
}

/// How many identities a row remembers having shown before its own.
const EARLIER_KEPT: usize = 8;

impl<K, B> Default for RowsShown<K, B> {
    fn default() -> Self {
        Self {
            drawn: Vec::new(),
            shown: Vec::new(),
            shown_draw: 0,
            earlier: Vec::new(),
        }
    }
}

impl<K: PartialEq + Clone, B: Copy> RowsShown<K, B> {
    /// Notes `rows` as this surface drew them in the draw `record` is of, with no buttons.
    pub(crate) fn note(&mut self, record: &Recording, rows: Vec<(u16, K)>) {
        self.drew(&record.draws(), rows);
    }

    /// The same, with each row's buttons (`drew_with`).
    pub(crate) fn note_with(&mut self, record: &Recording, rows: Vec<Row<K, B>>) {
        self.drew_with(&record.draws(), rows);
    }

    /// This surface is in the draw `record` is of, with something over it: what the window
    /// showed of it before stands, whatever is under there now.
    pub(crate) fn note_kept(&mut self, record: &Recording) {
        self.drew_rows(&record.draws(), None);
    }

    /// This surface drew `rows` in the draw going on (`Draws::begin`), with no buttons. A draw
    /// it isn't in drew none of its rows, so they're gone from the window once that draw is
    /// shown.
    fn drew(&mut self, draws: &Draws, rows: Vec<(u16, K)>) {
        let rows = rows.into_iter().map(|(y, key)| (y, key, Vec::new()));
        self.drew_with(draws, rows.collect());
    }

    /// The same, with each row's buttons as drawn in this draw: only those really drawn, so a
    /// button shown on hover is listed only in a draw with the hover.
    fn drew_with(&mut self, draws: &Draws, rows: Vec<Row<K, B>>) {
        self.drew_rows(draws, Some(rows));
    }

    fn drew_rows(&mut self, draws: &Draws, rows: Option<Vec<Row<K, B>>>) {
        let number = draws.number();
        // This surface is in the draw going on, shown or not.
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
            // One the window never had by itself, shown only with a later one that had
            // something over it, was seen by nobody.
            let seen_with = draws.first_shown_from(number);
            let covered = seen_with != Some(number)
                && (self.drawn.iter()).any(|(n, rows)| Some(*n) == seen_with && rows.is_none());
            let Some(rows) = rows.filter(|_| !covered) else {
                if draws.shown_between(self.shown_draw, number) {
                    self.shown.clear();
                    self.earlier.clear();
                }
                self.shown_draw = number;
                continue;
            };
            // A frame shown between without this surface took its rows away, whether or not
            // anything looked in the meantime.
            let (shown, earlier) = if draws.shown_between(self.shown_draw, number) {
                (Vec::new(), Vec::new())
            } else {
                (
                    std::mem::take(&mut self.shown),
                    std::mem::take(&mut self.earlier),
                )
            };
            let before = |y: u16| {
                (earlier.iter())
                    .find(|(was_y, _)| *was_y == y)
                    .map_or_else(Vec::new, |(_, list)| list.clone())
            };
            let mut kept = Vec::new();
            self.shown = rows
                .into_iter()
                .map(|(y, key, buttons)| {
                    let same =
                        (shown.iter()).find(|((was_y, was, _), _)| *was_y == y && *was == key);
                    let other =
                        (shown.iter()).find(|((was_y, was, _), _)| *was_y == y && *was != key);
                    let (since, list) = match (same, other) {
                        (Some((_, since)), _) => (*since, before(y)),
                        (None, Some(((_, was, _), since))) => {
                            let mut list = vec![(was.clone(), *since)];
                            list.extend(before(y));
                            list.truncate(EARLIER_KEPT);
                            (at, list)
                        }
                        (None, None) => (at, Vec::new()),
                    };
                    kept.push((y, list));
                    ((y, key, buttons), since)
                })
                .collect();
            self.earlier = kept;
            self.shown_draw = number;
        }
        // A draw shown since without this surface in it took its rows away: every draw still
        // waiting comes after it.
        let last = draws.last_shown_before(drawing);
        if last > self.shown_draw {
            self.shown.clear();
            self.earlier.clear();
            self.shown_draw = last;
        }
    }

    /// What row `y` shows on the window: its identity and since when it has shown it.
    pub(crate) fn at(&mut self, draws: &Draws, y: u16) -> Option<(&K, Instant)> {
        self.settle(draws, u64::MAX);
        self.shown
            .iter()
            .find(|((row, ..), _)| *row == y)
            .map(|((_, key, _), since)| (key, draws.seen_since(*since)))
    }

    /// The button the window showed under column `x` of row `y`: which, the row's identity,
    /// and since when the row has shown it. None where it showed no button there.
    pub(crate) fn pressed(&mut self, draws: &Draws, x: u16, y: u16) -> Option<(&K, B, Instant)> {
        self.settle(draws, u64::MAX);
        let ((_, key, buttons), since) = self.shown.iter().find(|((row, ..), _)| *row == y)?;
        let (button, ..) = buttons
            .iter()
            .find(|(_, from, to)| (*from..*to).contains(&x))?;
        Some((key, *button, draws.seen_since(*since)))
    }

    /// Whether what a press at `x` of row `y` lands on may have changed on the screen since the
    /// frame it goes by: `pressed` in any draw painted since isn't the same button of the same
    /// identity. The person may have pressed either, so such a press does nothing.
    pub(crate) fn moved(&mut self, draws: &Draws, x: u16, y: u16) -> bool {
        self.settle(draws, u64::MAX);
        fn on<K: Clone, B: Copy>(row: &Row<K, B>, (x, y): (u16, u16)) -> Option<(K, B)> {
            let hit = (row.2.iter()).find(|(_, from, to)| (*from..*to).contains(&x))?;
            (row.0 == y).then(|| (row.1.clone(), hit.0))
        }
        let was = self.shown.iter().find_map(|(row, _)| on(row, (x, y)));
        self.painted(draws).into_iter().any(|rows| {
            let now = rows.and_then(|rows| rows.iter().find_map(|row| on(row, (x, y))));
            match (&was, &now) {
                (None, None) => false,
                (Some((k, b)), Some((key, button))) => {
                    k != key || std::mem::discriminant(b) != std::mem::discriminant(button)
                }
                _ => true,
            }
        })
    }

    /// This surface's rows in each draw that may be on the screen since the one shown: None in
    /// one it wasn't in, or that had something over it.
    pub(crate) fn painted(&self, draws: &Draws) -> Vec<Option<&Vec<Row<K, B>>>> {
        (draws.painted_since().into_iter())
            .map(|number| {
                (self.drawn.iter())
                    .find(|(n, _)| *n == number)
                    .and_then(|(_, rows)| rows.as_ref())
            })
            .collect()
    }

    /// The identities row `y` showed before the one it shows, newest first, each with since
    /// when, for as long as it stayed on the window.
    pub(crate) fn before(&mut self, draws: &Draws, y: u16) -> Vec<(&K, Instant)> {
        self.settle(draws, u64::MAX);
        (self.earlier.iter())
            .find(|(row, _)| *row == y)
            .map_or_else(Vec::new, |(_, list)| {
                list.iter()
                    .map(|(k, t)| (k, draws.seen_since(*t)))
                    .collect()
            })
    }

    /// Every row the window shows, as (y, identity, since when).
    pub(crate) fn rows(&mut self, draws: &Draws) -> Vec<(u16, &K, Instant)> {
        self.rows_before(draws, u64::MAX)
    }

    /// The same, asked while draw `drawing` is being drawn: it took no rows away, as its own
    /// aren't in yet (#185's reading, which asks mid-draw).
    pub(crate) fn rows_before(&mut self, draws: &Draws, drawing: u64) -> Vec<(u16, &K, Instant)> {
        self.settle(draws, drawing);
        let rows = self.shown.iter();
        rows.map(|((y, key, _), since)| (*y, key, draws.seen_since(*since)))
            .collect()
    }
}

/// A row shown `since` has stood long enough by `now` for a press that loses or starts
/// something: `arm` is `DIALOG_ARM`, or nothing in a unit test that doesn't ask for it. One
/// in a window that can't be seen now never has, however short `arm` is (`Draws::seen_since`).
pub(crate) fn stood(since: Instant, now: Instant, arm: Duration) -> bool {
    now.checked_duration_since(since)
        .is_some_and(|stood| stood >= arm)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARM: Duration = Duration::from_millis(300);

    impl Draws {
        /// A draw written to the terminal as it's made.
        fn begin_shown(&mut self, now: Instant) {
            let number = self.begin();
            self.shown(number, now);
        }
    }

    /// A row seen 100 ms, then covered 10 s: shown again it hasn't stood, and starts its time
    /// then, as does one that had stood before the cover, and one that came while covered;
    /// while covered, none stands (#185, codex-106).
    #[test]
    fn a_cover_restarts_every_row_s_time() {
        let start = Instant::now();
        let mut draws = Draws::default();
        let mut rows: RowsShown<&str> = RowsShown::default();
        draws.begin_shown(start);
        rows.drew(&draws, vec![(3, "stood")]);
        let seen = start + ARM;
        draws.begin_shown(seen);
        rows.drew(&draws, vec![(3, "stood"), (5, "glanced")]);
        let covered = seen + Duration::from_millis(100);
        assert!(stood(start, covered, ARM), "it had stood");
        draws.cover(covered);
        let late = covered + Duration::from_secs(10);
        draws.begin_shown(late);
        rows.drew(&draws, vec![(3, "stood"), (5, "glanced"), (7, "came")]);
        for y in [3, 5, 7] {
            let (_, since) = rows.at(&draws, y).unwrap();
            assert!(
                !stood(since, late + ARM * 100, ARM),
                "row {y} while covered"
            );
        }
        let back = late + Duration::from_secs(1);
        draws.uncover(back);
        for y in [3, 5, 7] {
            assert_eq!(rows.at(&draws, y).map(|(_, s)| s), Some(back), "row {y}");
        }
        assert!(!stood(back, back, ARM) && stood(back, back + ARM, ARM));
        assert!(!draws.is_covered());
    }

    /// A row first shown under a long cover, then 70 short ones with a glimpse under its time
    /// between each: more than the covers kept, and still it has stood only from the last
    /// (codex-106).
    #[test]
    fn a_row_never_gets_a_start_from_before_a_forgotten_cover() {
        let start = Instant::now();
        let mut draws = Draws::default();
        let mut rows: RowsShown<&str> = RowsShown::default();
        draws.cover(start);
        draws.begin_shown(start);
        rows.drew(&draws, vec![(3, "row")]);
        let mut at = start + Duration::from_secs(10);
        draws.uncover(at);
        for _ in 0..70 {
            at += ARM / 2;
            draws.cover(at);
            at += Duration::from_millis(10);
            draws.uncover(at);
            draws.begin_shown(at);
            rows.drew(&draws, vec![(3, "row")]);
        }
        assert_eq!(rows.at(&draws, 3).map(|(_, s)| s), Some(at));
        assert!(!stood(at, at + ARM / 2, ARM));
    }

    /// A draw with something over the surface leaves what the window showed as it was, and its
    /// time. One without, that the window had only together with it, was seen by nobody.
    #[test]
    fn a_covered_draw_keeps_what_was_shown_and_not_what_was_skipped() {
        let start = Instant::now();
        let later = start + ARM;
        let mut draws = Draws::default();
        let mut rows: RowsShown<&str> = RowsShown::default();
        draws.begin_shown(start);
        rows.drew(&draws, vec![(0, "old")]);
        for skipped in ["new", "newer"] {
            let number = draws.begin();
            draws.made(number, true);
            rows.drew(&draws, vec![(0, skipped)]);
        }
        let number = draws.begin();
        draws.made(number, true);
        rows.drew_rows(&draws, None);
        assert_eq!(rows.at(&draws, 0), Some((&"old", start)));
        draws.shown(number, later);
        assert_eq!(rows.at(&draws, 0), Some((&"old", start)));
        // A draw without the surface takes it away, and one covered brings nothing back.
        draws.begin_shown(later);
        draws.begin_shown(later);
        rows.drew_rows(&draws, None);
        assert_eq!(rows.at(&draws, 0), None);
        draws.begin_shown(later);
        rows.drew(&draws, vec![(0, "newer")]);
        assert_eq!(rows.at(&draws, 0), Some((&"newer", later)));
    }

    /// A window this process draws shows each draw at once; a row keeps its time while its
    /// identity stays, and starts again when another moves under it.
    #[test]
    fn a_row_shown_at_once_keeps_its_time_until_another_moves_under_it() {
        let start = Instant::now();
        let mut draws = Draws::default();
        let mut rows: RowsShown<&str> = RowsShown::default();
        draws.begin_shown(start);
        rows.drew(&draws, vec![(3, "a"), (5, "b")]);
        assert_eq!(rows.at(&draws, 3), Some((&"a", start)));
        assert_eq!(rows.at(&draws, 4), None);
        let later = start + Duration::from_millis(200);
        draws.begin_shown(later);
        // A row above went: b moved up to 3.
        rows.drew(&draws, vec![(3, "b")]);
        let (key, since) = rows.at(&draws, 3).unwrap();
        assert_eq!((*key, since), ("b", later));
        assert!(!stood(since, later + Duration::from_millis(100), ARM));
        assert!(stood(since, later + ARM, ARM));
        draws.begin_shown(later + ARM);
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
        let first = draws.begin();
        rows.drew(&draws, vec![(3, "a")]);
        assert_eq!(rows.at(&draws, 3), None, "nothing shown before the ack");
        let acked = start + Duration::from_millis(50);
        draws.shown(first, acked);
        assert_eq!(rows.at(&draws, 3), Some((&"a", acked)));
        let second = draws.begin();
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
        let one = draws.begin();
        rows.drew(&draws, vec![(3, "a")]);
        let two = draws.begin();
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
        let shown = draws.begin();
        rows.drew(&draws, vec![(3, "a")]);
        draws.made(shown, true);
        draws.shown(shown, start);
        for _ in 0..100 {
            let n = draws.begin();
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
        let sent = draws.begin();
        rows.drew(&draws, vec![(3, "a")]);
        draws.made(sent, true);
        for _ in 0..100 {
            let n = draws.begin();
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
        let one = draws.begin();
        rows.drew(&draws, vec![(3, "a")]);
        draws.made(one, true);
        draws.shown(one, start);
        // b looks as a did: no frame.
        let same_look = draws.begin();
        rows.drew(&draws, vec![(3, "b")]);
        draws.made(same_look, false);
        assert_eq!(
            rows.at(&draws, 3).map(|(k, _)| *k),
            Some("a"),
            "the press is refused"
        );
        // The refusal is said on the status row: that's a frame, with b.
        let said = draws.begin();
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
        let one = draws.begin();
        rows.drew(&draws, vec![(3, "a")]);
        draws.made(one, true);
        draws.shown(one, start);
        // Three frames out, as many as a server sends unacknowledged, and nothing more drawn.
        let mut last = one;
        for _ in 0..3 {
            last = draws.begin();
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
                let n = draws.begin();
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
            draws.begin_shown(start + ARM * i as u32);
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
        let one = draws.begin();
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
        let hover = draws.begin();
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
        let moved = draws.begin();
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
        draws.begin_shown(start);
        rows.drew(&draws, vec![(3, "a")]);
        assert!(rows.at(&draws, 3).is_some());
        draws.begin_shown(start);
        assert_eq!(rows.at(&draws, 3), None);
        assert!(rows.rows(&draws).is_empty());
    }

    /// On a server's window too, while the surface's next draw is still on its way.
    #[test]
    fn a_shown_draw_without_the_surface_takes_its_rows_away_before_its_next() {
        let start = Instant::now();
        let mut draws = Draws::default();
        let mut rows: RowsShown<&str> = RowsShown::default();
        let one = draws.begin();
        rows.drew(&draws, vec![(3, "a")]);
        draws.shown(one, start);
        let without = draws.begin();
        let three = draws.begin();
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
