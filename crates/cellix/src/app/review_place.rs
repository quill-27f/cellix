//! Review's place in the main area, and the changes agents propose there and wait on (#267).
//!
//! Only this module sets what has the place. Set from twenty places, a change an agent waited
//! on was lost, answered unseen, or answered as another. So Review comes and goes by `show`,
//! `leave` and `bring_back`, a change comes by `propose`, and one is answered by its number
//! (`answer`), which is never given again, not even to a new version of it on the same tab.
//!
//! What it keeps to: a change that waits is in its place or aside, with what brings it back.
//! And each change is answered once, here: a sender dropped tells its agent it was rejected,
//! which nobody said (`Reply`).

use std::collections::VecDeque;
use std::sync::Weak;
use std::sync::mpsc::Sender;

use cellix_agent::ide::IdeCall;
use cellix_render::{Bounds, Grid, Rect, UNIT};
use serde_json::Value;

use crate::review::Review;

/// What brings a waiting change's Review back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Until {
    /// The page over it closes: Settings, Compass, Project setup, the Task page, a plan, or
    /// another Review.
    Page,
    /// The sidebar closes: Review and the sidebar's own pages have one place between them.
    Sidebar,
    /// The person asks for it: they closed it themselves.
    Asked,
}

/// What a change is made into when it's shown.
pub(super) type Make<'a> = &'a dyn Fn(&Value) -> Review;

/// An agent waiting for its answer. It's sent one before it's let go.
struct Reply(Option<Sender<Vec<String>>>);

impl Reply {
    fn send(mut self, answer: Vec<String>) {
        if let Some(sender) = self.0.take() {
            // Its agent may have gone meanwhile, and then nobody waits.
            let _ = sender.send(answer);
        }
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        debug_assert!(
            self.0.is_none() || std::thread::panicking(),
            "an agent was let go without an answer"
        );
    }
}

/// A change as a window shows it: which, and which text it would answer with, as a hunk
/// dropped in another window leaves the number as it was (codex-review on d57bb80d0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Version {
    pub(super) number: u64,
    pub(super) revision: u64,
}

/// Review as one draw had it, before what stands over it was drawn: its rows count as shown
/// only where nothing covers them once the draw is done (codex-review on 91b07d51c, 1).
#[derive(Debug)]
pub(super) struct ReviewDrawn {
    area: Rect,
    cells: Vec<cellix_render::Cell>,
    mark: usize,
}

impl ReviewDrawn {
    /// What `grid` has of it at `area`, drawn there just now.
    pub(super) fn of(grid: &mut Grid, area: Rect) -> Self {
        let (right, bottom) = (
            area.right().min(grid.width()),
            area.bottom().min(grid.height()),
        );
        let area = Rect::new(
            area.x,
            area.y,
            right.saturating_sub(area.x),
            bottom.saturating_sub(area.y),
        );
        let cells = (area.y..area.bottom())
            .flat_map(|y| (area.x..area.right()).map(move |x| (x, y)))
            .map(|(x, y)| grid.cell(x, y).clone())
            .collect();
        let mark = grid.mark_paint();
        Self { area, cells, mark }
    }

    /// Whether nothing in `grid`, the draw being done, lies over any part of `place`, a picture
    /// of it: no other word or ground in its cells, and no paint over it.
    pub(super) fn is_clear(&self, grid: &Grid, place: Bounds) -> bool {
        let (left, top) = (place.x, place.y);
        let (right, bottom) = (left + place.w, top + place.h);
        let inside = (left + 1, top + 1, right - 1, bottom - 1);
        if (grid.paint_since(self.mark).iter()).any(|paint| paint.inks_in(inside)) {
            return false;
        }
        let meets = |cell: u16, from: i32, to: i32| {
            let at = i32::from(cell) * UNIT;
            at < to && at + UNIT > from
        };
        let area = self.area;
        (area.y..area.bottom())
            .flat_map(|y| (area.x..area.right()).map(move |x| (x, y)))
            .zip(&self.cells)
            .filter(|((x, y), _)| meets(*x, left, right) && meets(*y, top, bottom))
            .all(|((x, y), was)| {
                let now = grid.cell(x, y);
                now.symbol == was.symbol && now.style.bg == was.style.bg
            })
    }

    /// The rows under something in `grid`, the draw being done: another word in their cells, or
    /// paint over them. Of a hunk's rows, from the first to the last in each of `hunks`, any
    /// part counts, blank ground too, as nobody can tell what was there before; of another,
    /// only its words.
    pub(super) fn covered(&self, grid: &Grid, hunks: &[(u16, u16)]) -> Vec<u16> {
        let later = grid.paint_since(self.mark);
        let inked = |x: u16, y: u16, w: u16| {
            let at = |cell: u16| cellix_render::units(f32::from(cell));
            let inside = (at(x) + 1, at(y) + 1, at(x + w) - 1, at(y + 1) - 1);
            later.iter().any(|paint| paint.inks_in(inside))
        };
        let width = usize::from(self.area.w).max(1);
        (self.area.y..)
            .zip(self.cells.chunks(width))
            .filter(|(y, row)| {
                let painted = inked(self.area.x, *y, self.area.w);
                let all = hunks.iter().any(|(from, to)| (*from..=*to).contains(y));
                if all && painted {
                    return true;
                }
                (self.area.x..).zip(*row).any(|(x, was)| {
                    let now = grid.cell(x, *y);
                    if was.symbol.trim().is_empty() {
                        return all && (now.symbol != was.symbol || now.style.bg != was.style.bg);
                    }
                    now.symbol != was.symbol || (painted && inked(x, *y, 1))
                })
            })
            .map(|(y, _)| y)
            .collect()
    }
}

/// A proposed change, by the number that names it alone.
struct Change {
    number: u64,
    /// The number of the first of the versions this is one of, each the same agent's straight
    /// replacement of the one before: one asking, whose words for a rejection go on.
    asking: u64,
    tab: String,
    from: Weak<()>,
    args: Value,
    reply: Reply,
}

impl Change {
    fn reject(self) {
        let tab = self.tab.clone();
        self.reply.send(vec!["DIFF_REJECTED".to_string(), tab]);
    }

    /// Whether it's `from`'s, on `tab`: two agents may each have a tab of one name.
    fn is_of(&self, tab: Option<&str>, from: &Weak<()>) -> bool {
        tab.is_none_or(|tab| tab == self.tab) && self.from.ptr_eq(from)
    }

    /// Whether the connection it came by has closed, so nobody waits for its answer.
    fn is_left(&self) -> bool {
        self.from.strong_count() == 0
    }
}

/// What came of a change an agent proposed.
#[derive(Debug, Default)]
pub(super) struct Proposed {
    /// Whether it has the place now.
    pub(super) placed: bool,
    /// The tab of the one it's a new version of.
    pub(super) replaced: Option<String>,
}

struct Waiting {
    change: Change,
    /// Its Review, while it hasn't its place.
    aside: Option<(Box<Review>, Until)>,
}

#[derive(Default)]
pub(super) struct ReviewPlace {
    review: Option<Review>,
    waiting: Option<Waiting>,
    /// Changes waiting their turn, because only one shows at a time.
    queue: VecDeque<Change>,
    last: u64,
}

impl ReviewPlace {
    pub(super) fn as_ref(&self) -> Option<&Review> {
        self.review.as_ref()
    }

    pub(super) fn as_mut(&mut self) -> Option<&mut Review> {
        self.review.as_mut()
    }

    pub(super) fn is_some(&self) -> bool {
        self.review.is_some()
    }

    pub(super) fn is_none(&self) -> bool {
        self.review.is_none()
    }

    /// Shows `review`, which no agent waits on. A change that waits goes aside for it.
    pub(super) fn show(&mut self, review: Review) {
        self.leave(Until::Page);
        self.review = Some(review);
    }

    /// Takes a Review no agent waits on from its place, for its taker to `show` again. A change
    /// that waits stays where it is.
    pub(super) fn take_unasked(&mut self) -> Option<Review> {
        self.review.take_if(|review| !review.is_proposal())
    }

    /// Takes Review from its place. A change that waits is put aside `until`, and says so.
    pub(super) fn leave(&mut self, until: Until) -> bool {
        let review = self.review.take();
        let Some(waiting) = &mut self.waiting else {
            return false;
        };
        match (&mut waiting.aside, review) {
            (aside @ None, Some(review)) => {
                *aside = Some((Box::new(review), until));
                true
            }
            // From page to page: the last over it is what it waits for.
            (Some((_, waits)), _) => {
                if *waits == Until::Page {
                    *waits = until;
                }
                false
            }
            (None, None) => false,
        }
    }

    /// Puts a change that waits aside back in its place.
    pub(super) fn bring_back(&mut self) -> bool {
        let Some((review, _)) = self.waiting.as_mut().and_then(|w| w.aside.take()) else {
            return false;
        };
        self.review = Some(*review);
        true
    }

    /// Has a change that's aside come back once the page over it closes.
    pub(super) fn wait_for_page(&mut self) {
        if let Some((_, until)) = self.waiting.as_mut().and_then(|w| w.aside.as_mut()) {
            *until = Until::Page;
        }
    }

    /// The tabs of the changes in the queue, in their turn.
    #[cfg(test)]
    pub(super) fn queued_tabs(&self) -> impl Iterator<Item = &str> {
        self.queue.iter().map(|change| &*change.tab)
    }

    /// What a change that's aside waits for.
    pub(super) fn aside_until(&self) -> Option<Until> {
        let (_, until) = self.waiting.as_ref()?.aside.as_ref()?;
        Some(*until)
    }

    /// The change that waits for its answer, in its place or aside.
    pub(super) fn waiting(&self) -> Option<u64> {
        Some(self.waiting.as_ref()?.change.number)
    }

    /// The asking of the change that waits for its answer.
    pub(super) fn asking(&self) -> Option<u64> {
        Some(self.waiting.as_ref()?.change.asking)
    }

    /// Whether a version of `asking` waits, or is in the queue.
    pub(super) fn still_asks(&self, asking: u64) -> bool {
        self.asking() == Some(asking) || self.queue.iter().any(|c| c.asking == asking)
    }

    /// The change that has the place now. Whether a window shows it is the window's to say.
    pub(super) fn placed(&self) -> Option<u64> {
        let waiting = self.waiting.as_ref()?;
        waiting.aside.is_none().then_some(waiting.change.number)
    }

    /// The change that has the place, as it is now.
    pub(super) fn version(&self) -> Option<Version> {
        let number = self.placed()?;
        let revision = self.review.as_ref()?.proposed_revision();
        Some(Version { number, revision })
    }

    /// Takes a change an agent proposes. Another that
    /// waits stays, and this one is next after those before it. The same agent's same tab
    /// again is a new version of the one before, waiting or in the queue: it takes that one's
    /// turn, the old is rejected, and the others stay as they are. Those whose agent has left
    /// are to be gone first (`drop_left`).
    pub(super) fn propose(&mut self, call: IdeCall, make: Make) -> Proposed {
        let tab = (call.args["tab_name"].as_str())
            .unwrap_or_default()
            .to_string();
        self.last += 1;
        let mut change = Change {
            number: self.last,
            asking: self.last,
            tab,
            from: call.from,
            args: call.args,
            reply: Reply(Some(call.reply)),
        };
        if change.is_left() {
            change.reject();
            return Proposed::default();
        }
        let older = |old: &Change| old.is_of(Some(&change.tab), &change.from);
        if let Some(old) = self.queue.iter_mut().find(|old| older(old)) {
            let replaced = Some(change.tab.clone());
            change.asking = old.asking;
            std::mem::replace(old, change).reject();
            return Proposed {
                placed: false,
                replaced,
            };
        }
        let mut replaced = None;
        match self.waiting.take() {
            Some(waiting) if !older(&waiting.change) => {
                self.waiting = Some(waiting);
                self.queue.push_back(change);
                return Proposed::default();
            }
            Some(old) => {
                change.asking = old.change.asking;
                old.change.reject();
                replaced = Some(change.tab.clone());
            }
            None => {}
        }
        self.place(change, make);
        Proposed {
            placed: true,
            replaced,
        }
    }

    fn place(&mut self, change: Change, make: Make) {
        self.review = Some(make(&change.args));
        self.waiting = Some(Waiting {
            change,
            aside: None,
        });
    }

    /// Answers change `number`, and gives its place to the next in line. Nothing where it has
    /// gone: what's there now is another's.
    pub(super) fn answer(&mut self, number: u64, answer: Vec<String>, make: Make) -> bool {
        let Some(waiting) = self.waiting.take_if(|w| w.change.number == number) else {
            return false;
        };
        waiting.change.reply.send(answer);
        self.gone(waiting.aside.is_none(), make);
        true
    }

    /// Rejects change `number`, as `answer` does.
    pub(super) fn reject(&mut self, number: u64, make: Make) -> bool {
        let Some(tab) = (self.waiting.as_ref())
            .filter(|w| w.change.number == number)
            .map(|w| w.change.tab.clone())
        else {
            return false;
        };
        self.answer(number, vec!["DIFF_REJECTED".to_string(), tab], make)
    }

    /// The change that waited has its answer: its Review goes, where it had the place, and
    /// what's in front instead of it stays unless another change comes.
    fn gone(&mut self, placed: bool, make: Make) {
        if placed {
            self.review = None;
        }
        if let Some(next) = self.queue.pop_front() {
            self.place(next, make);
        }
    }

    /// Closes the changes of `from`'s `tab`, or all of `from`'s, which it no longer waits on.
    /// Says how many went, and whether the one that waited did.
    pub(super) fn withdraw(
        &mut self,
        tab: Option<&str>,
        from: &Weak<()>,
        make: Make,
    ) -> (usize, bool) {
        self.close(|change| change.is_of(tab, from), make)
    }

    /// Closes every change whose connection has closed, wherever it is, as nobody waits for
    /// its answer. Says whether the one that waited went.
    pub(super) fn drop_left(&mut self, make: Make) -> bool {
        self.close(Change::is_left, make).1
    }

    fn close(&mut self, wanted: impl Fn(&Change) -> bool, make: Make) -> (usize, bool) {
        let mut closed = 0;
        for change in std::mem::take(&mut self.queue) {
            if wanted(&change) {
                change.reject();
                closed += 1;
            } else {
                self.queue.push_back(change);
            }
        }
        let Some(waiting) = self.waiting.take_if(|w| wanted(&w.change)) else {
            return (closed, false);
        };
        let placed = waiting.aside.is_none();
        waiting.change.reject();
        self.gone(placed, make);
        (closed + 1, true)
    }
}

/// A connection that stays open for as long as the test runs.
#[cfg(test)]
pub(super) fn a_connection() -> Weak<()> {
    thread_local! {
        static OPEN: std::sync::Arc<()> = std::sync::Arc::new(());
    }
    OPEN.with(std::sync::Arc::downgrade)
}

/// Cellix goes with changes still waiting: nothing was approved, so each is rejected.
impl Drop for ReviewPlace {
    fn drop(&mut self) {
        if let Some(waiting) = self.waiting.take() {
            waiting.change.reject();
        }
        for change in self.queue.drain(..) {
            change.reject();
        }
    }
}
