//! What this frame window has seen of the current Review. A draw can
//! be coalesced or dropped. Only a presentation of that draw earns credit.
use super::{App, Recording, Review, ReviewDrawn};
use cellix_components::review::{PageLine, RowsRead};
use cellix_render::Grid;
use cellix_wire::review::Row;
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;

struct Revision {
    instance: Rc<()>,
    path: Option<PathBuf>,
    generation: u64,
    proposal: u64,
}

impl Revision {
    fn matches(&self, review: &Review) -> bool {
        Rc::ptr_eq(&self.instance, &review.instance)
            && self.generation == review.keep_generation
            && self.proposal == review.proposed_revision()
            && self.path.as_deref() == review.current_path()
    }
}

struct Pending {
    number: u64,
    width: u16,
    lines: Vec<PageLine>,
    /// Only a muted heading that stays on screen can need another frame.
    muted: Vec<usize>,
}

#[derive(Default)]
pub(super) struct Read {
    revision: Option<Revision>,
    pending: VecDeque<Pending>,
    rows: RowsRead,
    // First row of each hunk and a sentinel just after the last.
    starts: Vec<usize>,
    ready: HashSet<usize>,
}

impl Read {
    pub(super) fn prepare(&mut self, review: &Review) {
        if !self.revision.as_ref().is_some_and(|r| r.matches(review)) {
            let mut starts: Vec<_> = review
                .diff
                .rows
                .iter()
                .enumerate()
                .filter_map(|(i, row)| matches!(row, Row::Header(_)).then_some(i))
                .collect();
            starts.push(review.diff.rows.len());
            *self = Self {
                revision: Some(Revision {
                    instance: review.instance.clone(),
                    path: review.current_path().map(PathBuf::from),
                    generation: review.keep_generation,
                    proposal: review.proposed_revision(),
                }),
                starts,
                ..Self::default()
            };
        }
        review.frame_ready.replace(Some(self.ready.clone()));
    }

    pub(super) fn missing(&self, review: &Review, hunk: usize) -> Option<&'static str> {
        if !self.revision.as_ref().is_some_and(|r| r.matches(review))
            || hunk + 1 >= self.starts.len()
        {
            return Some(super::HUNK_CHANGED);
        }
        Some(
            if self
                .rows
                .missing(self.starts[hunk], self.starts[hunk + 1])?
            {
                "Scroll to the hunk's end first"
            } else {
                "Scroll through the whole hunk first"
            },
        )
    }

    fn presented(&mut self, number: u64) -> bool {
        while self.pending.front().is_some_and(|p| p.number < number) {
            self.pending.pop_front();
        }
        if self.pending.front().is_none_or(|p| p.number != number) {
            return false;
        }
        let frame = self.pending.pop_front().unwrap();
        self.rows.presented(frame.width, &frame.lines);
        let mut redraw = false;
        // Recheck only hunks that got lines in this frame.
        let mut last = None;
        for line in frame.lines {
            let Some(hunk) = self
                .starts
                .partition_point(|start| *start <= line.row)
                .checked_sub(1)
            else {
                continue;
            };
            if last == Some(hunk) || hunk + 1 >= self.starts.len() {
                continue;
            }
            last = Some(hunk);
            if !self.ready.contains(&hunk)
                && self
                    .rows
                    .missing(self.starts[hunk], self.starts[hunk + 1])
                    .is_none()
            {
                redraw |= frame.muted.contains(&hunk);
                self.ready.insert(hunk);
            }
        }
        redraw
    }
}

impl App {
    pub(super) fn note_review_lines(
        &self,
        review: &Review,
        drawn: &ReviewDrawn,
        grid: &Grid,
        record: &Recording,
    ) {
        let lines = review.frame_lines.borrow();
        let (Some((first, _)), Some((last, _))) = (lines.first(), lines.last()) else {
            return;
        };
        let covered = drawn.covered(grid, &[(*first, *last)]);
        let (_, body) = review.layout(self.main_area());
        let mut read = self.view.review_read.borrow_mut();
        read.pending.push_back(Pending {
            number: record.draws().number(),
            width: body.w,
            muted: lines
                .iter()
                .filter_map(|(_, part)| {
                    let Row::Header(hunk) = review.diff.rows.get(part.row)? else {
                        return None;
                    };
                    (!review.frame_ready.borrow().as_ref()?.contains(hunk)).then_some(*hunk)
                })
                .collect(),
            lines: lines
                .iter()
                .filter_map(|(y, line)| (!covered.contains(y)).then_some(*line))
                .collect(),
        });
        // As with RowsShown, forgetting an outstanding frame is safe.
        while read.pending.len() > 64 {
            read.pending.pop_front();
        }
    }

    pub(super) fn note_review_shown(&self, number: u64) {
        if !self.view.draws.borrow().is_covered()
            && self.view.review_read.borrow_mut().presented(number)
        {
            self.view.wants_frame.set(true);
        }
    }
}
