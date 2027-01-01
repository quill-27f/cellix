//! Page words and bitmap names for the previews a window watches. A new
//! revision clears every row, while a sharper picture at the same revision
//! can replace just one. Stage changes until the whole batch checks out.

use cellix_wire::preview::{self, Fill, Head, MOST_VIEWS, MOST_VISIBLE, Page};
use cellix_wire::state::{Lines, ObjectId, Watch};
use std::{collections::HashMap, rc::Rc, sync::Arc};

use super::{Problem, Replica};
use crate::page::{Rows, Took};

#[derive(Clone, Debug)]
pub struct Preview {
    pub head: Arc<Head>,
    pub rows: Rows<HeldPage>,
}

/// Keep the text allocation when a denser bitmap replaces the old one.
#[derive(Clone, Debug)]
pub struct HeldPage {
    pub words: Arc<[preview::Word]>,
    pub detail: String,
    pub bitmap: Option<u64>,
    charge: usize,
}

fn bad(id: ObjectId) -> Problem {
    Problem::Resync {
        ids: vec![id],
        why: "Invalid preview page".into(),
    }
}

impl Preview {
    fn new(head: Head, generation: u32) -> Result<Self, Problem> {
        if head.revision == 0 || !head.of.valid(head.rows) {
            return Err(bad(head.id));
        }
        Ok(Self {
            rows: Rows::started(head.revision, head.rows, generation),
            head: Arc::new(head),
        })
    }

    fn fill(&mut self, fill: Fill, reset: u64) -> Result<Took, Problem> {
        let id = self.head.id;
        if fill.id != id {
            return Err(bad(id));
        }
        if fill.reset != reset
            || fill.revision < self.head.revision
            || fill.generation < self.rows.generation()
        {
            return Ok(Took::Passed);
        }
        if fill.rows.is_empty()
            || fill.rows.len() > MOST_VISIBLE
            || fill.first.saturating_add(fill.rows.len() as u32) > self.head.rows
        {
            return Err(bad(id));
        }
        let mut rows = Vec::with_capacity(fill.rows.len());
        for (i, (key, page)) in fill.rows.into_iter().enumerate() {
            if key != preview::row_id(fill.revision, fill.first + i as u32) {
                return Err(bad(id));
            }
            let charge = page.cost().ok_or_else(|| bad(id))?;
            // A raster can fail after the words have already arrived.
            // A note on its own for this same row keeps that allocation.
            if page.bitmap.is_none()
                && page.words.is_empty()
                && !page.detail.is_empty()
                && let Some((held, old)) = self.rows.row(fill.first + i as u32)
                && key == *held
                && !old.words.is_empty()
            {
                let charge = old.charge - old.detail.len() + page.detail.len();
                if charge > preview::MOST_TEXT {
                    return Err(bad(id));
                }
                rows.push((
                    key,
                    HeldPage {
                        words: old.words.clone(),
                        detail: page.detail,
                        bitmap: None,
                        charge,
                    },
                ));
                continue;
            }
            let Page {
                words,
                detail,
                bitmap,
            } = page;
            rows.push((
                key,
                HeldPage {
                    words: words.into(),
                    detail,
                    bitmap,
                    charge,
                },
            ));
        }
        self.rows
            .fill(cellix_wire::page::Fill {
                id,
                generation: fill.generation,
                revision: fill.revision,
                reset,
                first: fill.first,
                rows,
            })
            .map_err(|_| bad(id))
    }
}

pub(super) type Held = HashMap<ObjectId, Preview>;

impl Replica {
    /// The comments' places on a PDF, none until they come.
    pub fn preview_marks(&self, id: ObjectId) -> Option<&Rc<[preview::Mark]>> {
        self.marks.get(&id)
    }

    pub fn preview(&self, id: ObjectId) -> Option<&Preview> {
        self.previews.get(&id)
    }

    pub fn watch_preview(&mut self, id: ObjectId, ranges: Vec<Lines>, resolution: u16) -> Watch {
        let generation = self.generations.entry(id).or_default();
        *generation += 1;
        if ranges.is_empty() {
            self.previews.remove(&id);
        }
        let (revision, need) = match self.previews.get_mut(&id) {
            Some(view) => (
                view.head.revision,
                view.rows.watch(*generation, ranges.clone()),
            ),
            None => (0, ranges.clone()),
        };
        Watch {
            id,
            generation: *generation,
            revision,
            ranges,
            need,
            resolution,
        }
    }

    pub(super) fn preview_head(
        &self,
        work: &mut Held,
        head: Head,
        snapshot: bool,
    ) -> Result<(), Problem> {
        let id = head.id;
        if snapshot && work.contains_key(&id) {
            return Err(bad(id));
        }
        if !snapshot && let Some(view) = work.get(&id).or_else(|| self.previews.get(&id)) {
            if head.revision < view.head.revision || head == *view.head {
                return Ok(());
            }
            if head.revision == view.head.revision {
                return Err(bad(id));
            }
        }
        work.insert(
            id,
            Preview::new(head, self.generations.get(&id).copied().unwrap_or_default())?,
        );
        if work.len() > MOST_VIEWS {
            return Err(bad(id));
        }
        Ok(())
    }

    pub(super) fn preview_rows(
        &self,
        work: &mut Held,
        fill: Fill,
        reset: u64,
    ) -> Result<(), Problem> {
        if let Some(view) = super::staged(work, &self.previews, fill.id) {
            view.fill(fill, reset)?;
        }
        Ok(())
    }

    pub(super) fn preview_bitmap(
        &self,
        work: &mut Held,
        update: preview::Bitmap,
    ) -> Result<(), Problem> {
        let preview::Bitmap {
            id,
            revision,
            generation,
            reset,
            index,
            bitmap,
        } = update;
        let Some(view) = super::staged(work, &self.previews, id) else {
            return Ok(());
        };
        if reset != self.reset
            || revision < view.head.revision
            || generation < view.rows.generation()
        {
            return Ok(());
        }
        let Some((key, mut page)) = view.rows.row(index).cloned() else {
            return Err(bad(id));
        };
        if !page.words.is_empty() {
            page.charge -= page.detail.len();
            page.detail.clear();
        }
        page.bitmap = Some(bitmap);
        view.rows
            .fill(cellix_wire::page::Fill {
                id,
                generation,
                revision,
                reset,
                first: index,
                rows: vec![(key, page)],
            })
            .map_err(|_| bad(id))?;
        Ok(())
    }

    pub(super) fn check_previews(&self, work: &Held, replace: bool) -> Result<(), Problem> {
        if work.is_empty() {
            return Ok(());
        }
        let mut bytes = 0;
        let mut visible = 0;
        let old = self
            .previews
            .iter()
            .filter(|(id, _)| !replace && !work.contains_key(id));
        for (index, (&id, view)) in work.iter().chain(old).enumerate() {
            if index >= MOST_VIEWS {
                return Err(bad(id));
            }
            for row in view.rows.held() {
                let (_, page) = view.rows.row(row).ok_or_else(|| bad(id))?;
                bytes += page.charge;
                visible += 1;
                if visible > MOST_VISIBLE || bytes > preview::HELD_TEXT {
                    return Err(bad(id));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_wire::preview::{Book, State};
    use cellix_wire::state::{Change, Delta, Object, Snapshot};

    fn head(revision: u64) -> Head {
        Head {
            id: 20,
            revision,
            rows: 1,
            of: Book {
                state: State::Ready,
                sizes: vec![(120., 150.)],
                detail: String::new(),
            },
        }
    }

    fn fill(revision: u64, generation: u32) -> Fill {
        Fill {
            id: 20,
            revision,
            first: 0,
            reset: 1,
            generation,
            rows: vec![(
                preview::row_id(revision, 0),
                Page {
                    bitmap: Some(51),
                    words: vec![],
                    detail: String::new(),
                },
            )],
        }
    }

    fn snapshot(head: Head) -> Snapshot {
        Snapshot {
            epoch: 0,
            seq: 1,
            through: 0,
            objects: vec![Object::Preview {
                head: Box::new(head),
                fills: vec![],
            }],
        }
    }

    fn batch(seq: u64, changes: Vec<Change>) -> Delta {
        Delta {
            epoch: 0,
            seq,
            base: seq - 1,
            through: 0,
            changes,
        }
    }

    #[test]
    fn preview_late_fills_cannot_mix_pages_after_a_rebuild_resize_or_snapshot() {
        let mut r = Replica::default();
        r.snapshot(snapshot(head(1))).unwrap();
        let watch = r.watch_preview(20, vec![Lines::new(0, 1)], 640);
        r.delta(batch(
            2,
            vec![Change::PreviewRows(fill(1, watch.generation))],
        ))
        .unwrap();
        assert_eq!(
            r.preview(20).unwrap().rows.row(0).unwrap().1.bitmap,
            Some(51)
        );
        r.delta(batch(3, vec![Change::PreviewHead(Box::new(head(2)))]))
            .unwrap();
        let first = r.watch_preview(20, vec![Lines::new(0, 1)], 640);
        let last = r.watch_preview(20, vec![Lines::new(0, 1)], 1280);
        let mut old = fill(2, last.generation);
        old.reset = 0;
        r.delta(batch(
            4,
            vec![
                Change::PreviewRows(fill(1, watch.generation)),
                Change::PreviewRows(fill(2, first.generation)),
                Change::PreviewRows(old),
            ],
        ))
        .unwrap();
        assert!(r.preview(20).unwrap().rows.row(0).is_none());
        r.delta(batch(
            5,
            vec![Change::PreviewRows(fill(2, last.generation))],
        ))
        .unwrap();
        assert!(r.preview(20).unwrap().rows.row(0).is_some());
        r.watch_preview(20, vec![], 0);
        assert!(r.preview(20).is_none());
    }

    #[test]
    fn preview_resize_changes_only_the_bitmap_and_keeps_the_words() {
        let mut r = Replica::default();
        r.snapshot(snapshot(head(1))).unwrap();
        let watch = r.watch_preview(20, vec![Lines::new(0, 1)], 640);
        let mut first = fill(1, watch.generation);
        first.rows[0].1.words.push(preview::Word {
            text: "Results".into(),
            bounds: [1., 1., 44., 11.],
        });
        r.delta(batch(2, vec![Change::PreviewRows(first)])).unwrap();
        let words = r.preview(20).unwrap().rows.row(0).unwrap().1.words.clone();
        let next = r.watch_preview(20, vec![Lines::new(0, 1)], 1280);
        assert!(next.need.is_empty());
        let update = |generation| {
            Change::PreviewBitmap(preview::Bitmap {
                id: 20,
                revision: 1,
                generation,
                reset: 1,
                index: 0,
                bitmap: 72,
            })
        };
        r.delta(batch(3, vec![update(watch.generation)])).unwrap();
        assert_eq!(
            r.preview(20).unwrap().rows.row(0).unwrap().1.bitmap,
            Some(51)
        );
        r.delta(batch(4, vec![update(next.generation)])).unwrap();
        let held = r.preview(20).unwrap();
        let page = &held.rows.row(0).unwrap().1;
        assert_eq!(held.rows.revision(), 1);
        assert!(Arc::ptr_eq(&words, &page.words));
        assert_eq!(page.bitmap, Some(72));
    }

    #[test]
    fn preview_page_limits_apply_to_all_the_files_in_a_snapshot_together() {
        let mut r = Replica::default();
        let mut batch = snapshot(head(1));
        batch.objects.clear();
        // Both views fit by themselves.
        for id in [21, 22] {
            let count = MOST_VISIBLE as u32 / 2 + 1;
            let mut about = head(1);
            about.id = id;
            about.rows = count;
            about.of.sizes.resize(count as usize, (120., 150.));
            let mut rows = fill(1, 0);
            rows.id = id;
            let (_, page) = rows.rows.pop().unwrap();
            rows.rows = (0..count)
                .map(|i| (preview::row_id(1, i), page.clone()))
                .collect();
            batch.objects.push(Object::Preview {
                head: Box::new(about),
                fills: vec![rows],
            });
        }
        assert!(r.snapshot(batch.clone()).is_err());
        assert_eq!(r.seq, 0);
        assert!(r.preview(21).is_none());
        batch.objects.pop();
        r.snapshot(batch).unwrap();
        assert_eq!(
            r.preview(21).unwrap().rows.held().count(),
            MOST_VISIBLE / 2 + 1
        );
    }

    #[test]
    fn preview_bad_page_sizes_and_overflowing_fills_refuse_the_whole_batch() {
        let mut r = Replica::default();
        let mut broken = head(1);
        broken.of.sizes[0].0 = f32::NAN;
        assert!(r.snapshot(snapshot(broken)).is_err());
        assert_eq!(r.seq, 0);
        r.snapshot(snapshot(head(1))).unwrap();
        let mut bad = fill(2, 0);
        bad.first = u32::MAX;
        assert!(
            r.delta(batch(
                2,
                vec![
                    Change::PreviewHead(Box::new(head(2))),
                    Change::PreviewRows(bad),
                ]
            ))
            .is_err()
        );
        assert_eq!(r.seq, 1);
        assert_eq!(r.preview(20).unwrap().head.revision, 1);
    }
}
