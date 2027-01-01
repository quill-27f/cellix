//! Read-only views of files already opened by the App. The connection
//! checks watches against the shell it offered, then resolves the object
//! again against the host. A watch never opens a file by name.

#[cfg(test)]
mod figure_tests;
mod figures;
mod render;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod window_tests;
mod worker;

use cellix_render::Bitmap;
use cellix_wire::preview::{self, Fill, Head, Kind, Marks, State};
use cellix_wire::state::{Change, Object, ObjectId, Shell, Watch};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::SystemTime;

use crate::App;
use worker::{Batch, Pass, Request, Target, Worker};

/// What this window has been offered for a row still in view. A new
/// generation can explicitly ask for its words again if the fill crossed it.
struct Sent {
    generation: u32,
    charge: usize,
    bitmap: Option<u64>,
}

#[derive(Default)]
pub(super) struct Link {
    pub figures: figures::Pages,
    remote: bool,
    /// Most recently watched first, so closing the front document
    /// leaves the next most recent one in the parsed cache.
    recent: Vec<ObjectId>,
    watched: BTreeMap<ObjectId, Watch>,
    heads: BTreeMap<ObjectId, Head>,
    sent: BTreeMap<ObjectId, u64>,
    /// The file each PDF's marks were last read from, as it stood then (1.107).
    marked: BTreeMap<ObjectId, Option<(SystemTime, u64)>>,
    rows: BTreeMap<(ObjectId, u32), Sent>,
    worker: Option<Worker>,
    desired: Option<Arc<Request>>,
    waiting: Option<(Arc<Request>, Batch)>,
    visible: Vec<(ObjectId, u32, Bitmap)>,
    reset: u64,
    pub owed: bool,
}

impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Previews")
            .field("watched", &self.watched)
            .finish_non_exhaustive()
    }
}

fn offered(shell: &Shell, id: ObjectId) -> Option<Kind> {
    if let Some(side) = shell.preview.as_ref().filter(|s| s.id == id) {
        return Some(side.kind);
    }
    shell.tabs.iter().find(|t| t.id == id)?.preview
}

impl Link {
    pub fn new(display: cellix_wire::Link) -> Self {
        Self {
            remote: display == cellix_wire::Link::Remote,
            ..Self::default()
        }
    }

    pub fn watch(&mut self, shell: &Shell, watch: &Watch) -> bool {
        if offered(shell, watch.id).is_none() {
            return false;
        }
        let count = self.watched.values().filter(|w| w.id != watch.id);
        if !preview::valid_watch(watch)
            || self
                .watched
                .get(&watch.id)
                .is_some_and(|old| watch.generation <= old.generation)
            || count.clone().count() >= preview::MOST_VIEWS
            || count
                .chain(std::iter::once(watch))
                .flat_map(|w| &w.ranges)
                .map(|r| r.len() as usize)
                .sum::<usize>()
                > preview::MOST_VISIBLE
        {
            return true;
        }
        self.recent.retain(|id| *id != watch.id);
        if watch.ranges.is_empty() {
            self.watched.remove(&watch.id);
            self.sent.remove(&watch.id);
            self.rows.retain(|(id, _), _| *id != watch.id);
        } else {
            self.recent.insert(0, watch.id);
            self.watched.insert(watch.id, watch.clone());
        }
        true
    }

    pub fn poll(&self) -> bool {
        self.figures.ready()
            || self.waiting.is_some()
            || self.worker.as_ref().is_some_and(Worker::ready)
    }

    pub fn watching_pixels(&self) -> bool {
        self.watched.values().any(|w| w.resolution > 0)
    }

    pub fn file_bytes(&self) -> usize {
        self.visible
            .iter()
            .map(|(_, _, bitmap)| bitmap.pixels.len())
            .sum()
    }

    pub fn visible(&self) -> impl Iterator<Item = &Bitmap> {
        self.visible
            .iter()
            .map(|(_, _, b)| b)
            .chain(self.figures.visible())
    }

    fn request(&mut self, app: &App, shell: &Shell, bytes: usize) {
        let cell = app
            .measure()
            .cell_pixels()
            .filter(|_| !app.measure().in_cells());
        let width = (u32::from(app.size().0) * cell.map_or(0, |p| p.0)).min(u16::MAX as u32) as u16;
        let mut targets = Vec::new();
        self.watched.retain(|&id, watch| {
            let Some(kind) = offered(shell, id) else {
                return false;
            };
            let Some(path) = app.state_preview_path(id) else {
                return false;
            };
            let mut watch = watch.clone();
            watch.resolution = watch.resolution.min(width);
            targets.push(Target {
                path: path.to_path_buf(),
                kind,
                watch,
            });
            true
        });
        self.recent.retain(|id| self.watched.contains_key(id));
        self.sent.retain(|id, _| self.watched.contains_key(id));
        self.marked.retain(|id, _| self.sent.contains_key(id));
        self.rows.retain(|(id, index), _| {
            self.watched.get(id).is_some_and(|w| {
                self.sent.get(id) == Some(&w.revision)
                    && w.ranges.iter().any(|r| r.contains(*index))
            })
        });
        self.visible.retain(|(id, index, _)| {
            self.watched
                .get(id)
                .is_some_and(|w| w.resolution > 0 && w.ranges.iter().any(|r| r.contains(*index)))
        });
        if targets.is_empty() {
            self.worker = None;
            self.desired = None;
            self.waiting = None;
            self.heads.clear();
            return;
        }
        if bytes == 0 && self.watching_pixels() {
            self.desired = None;
            self.waiting = None;
            return;
        }
        // When the total is too large to keep parsed, keep the file
        // this window has most recently asked about.
        targets.sort_by_key(|t| self.recent.iter().position(|id| *id == t.watch.id));
        let viewport_height = u32::from(app.size().1) * cell.map_or(0, |p| p.1);
        let request = Request {
            remote: self.remote,
            targets,
            bytes,
            viewport_height,
        };
        if self
            .desired
            .as_ref()
            .is_some_and(|previous| previous.same_view(&request))
        {
            return;
        }
        let request = Arc::new(request);
        if self.worker.is_none() {
            match Worker::spawn() {
                Ok(worker) => self.worker = Some(worker),
                Err(_) => {
                    self.waiting = Some((request.clone(), worker::unavailable(&request)));
                    self.desired = Some(request);
                    return;
                }
            }
        }
        if let Some(worker) = &self.worker {
            worker.ask(request.clone());
            self.desired = Some(request);
        }
    }

    /// The revision of `id` the window was last sent.
    pub fn showing(&self, id: ObjectId) -> Option<u64> {
        self.sent.get(&id).copied()
    }

    /// The comments' places on each PDF in view, whenever their file changed.
    fn tell_marks(&mut self, app: &App, budget: &mut usize, changes: &mut Vec<Change>) {
        for &id in self.sent.keys() {
            if self
                .heads
                .get(&id)
                .is_none_or(|h| h.of.state != State::Ready)
            {
                continue;
            }
            let Some((stamp, marks)) = app.state_marks(id, self.marked.get(&id)) else {
                continue;
            };
            let cost = (marks.iter())
                .map(|m| 64 + m.id.len() + m.quote.len() + m.comment.len())
                .sum::<usize>();
            if cost > *budget {
                self.owed = true;
                return;
            }
            *budget -= cost;
            // A document with none, never told of any, has nothing to take away.
            if !marks.is_empty() || self.marked.contains_key(&id) {
                changes.push(Change::PreviewMarks(Marks { id, marks }));
            }
            self.marked.insert(id, stamp);
        }
    }

    /// A snapshot replaces the page cache. The window asks for the
    /// visible rows again, just as on its first watch.
    pub fn snapshot(&mut self, seq: u64, budget: &mut usize) -> Vec<Object> {
        self.reset = seq;
        self.figures = Default::default();
        self.sent.clear();
        self.marked.clear();
        self.rows.clear();
        for watch in self.watched.values_mut() {
            watch.need.clone_from(&watch.ranges);
        }
        self.desired = None;
        self.waiting = None;
        self.owed = !self.watched.is_empty();
        let mut objects = Vec::new();
        for head in self.heads.values() {
            let cost = charge(head);
            if cost <= *budget && self.watched.contains_key(&head.id) {
                *budget -= cost;
                self.sent.insert(head.id, head.revision);
                objects.push(Object::Preview {
                    head: Box::new(head.clone()),
                    fills: Vec::new(),
                });
            }
        }
        objects
    }

    pub fn changes(
        &mut self,
        app: &App,
        shell: &Shell,
        bytes: usize,
        idle: bool,
        budget: &mut usize,
        changes: &mut Vec<Change>,
    ) {
        self.request(app, shell, bytes);
        self.owed = false;
        self.tell_marks(app, budget, changes);
        let Some((request, batch)) = self
            .waiting
            .take()
            .or_else(|| self.worker.as_ref()?.poll(idle))
        else {
            return;
        };
        if !self
            .desired
            .as_ref()
            .is_some_and(|now| Arc::ptr_eq(now, &request))
        {
            return;
        }
        // A long manual's page sizes need only cross once. Send heads
        // in separate batches if the rest of the window filled this one.
        for head in batch.heads.values() {
            if self.sent.get(&head.id) == Some(&head.revision) {
                continue;
            }
            let cost = charge(head);
            if cost > *budget {
                self.waiting = Some((request, batch));
                self.owed = true;
                return;
            }
            *budget -= cost;
            self.rows.retain(|(id, _), _| *id != head.id);
            self.visible.retain(|(id, _, _)| *id != head.id);
            self.sent.insert(head.id, head.revision);
            self.heads.insert(head.id, head.clone());
            changes.push(Change::PreviewHead(Box::new(head.clone())));
        }
        self.heads.retain(|id, _| batch.heads.contains_key(id));
        // Install the visible set together. The old pictures stay
        // named until their replacements are ready.
        let cost = batch
            .pages
            .values()
            .flatten()
            .map(|(_, page, _)| page.cost().expect("checked page"))
            .sum::<usize>();
        if cost > *budget {
            self.waiting = Some((request, batch));
            self.owed = true;
            return;
        }
        *budget -= cost;
        if batch.pass == Pass::Sharp {
            self.visible.clear();
        } else if batch.pass == Pass::Coarse {
            // Keep every visible picture, including any sharper old size.
            // If there isn't spare room, wait for the full replacement.
            let held = self.file_bytes();
            let extra: usize = batch
                .pages
                .values()
                .flatten()
                .filter_map(|(_, _, b)| b.as_ref())
                .map(|b| b.pixels.len())
                .sum();
            if held + extra > bytes {
                return;
            }
        }
        // Each row can start with an omission (256 bytes) and later
        // acquire a raster error (up to 1024 bytes), even when full.
        let mut room = preview::HELD_TEXT - preview::MOST_VISIBLE * (256 + 1024);
        for sent in self.rows.values() {
            room = room.saturating_sub(sent.charge.saturating_sub(256));
        }
        for (id, pages) in batch.pages {
            let watch = self.watched.get_mut(&id).expect("current watch");
            for (index, mut page, pixels) in pages {
                if batch.pass == Pass::Coarse
                    && (pixels.is_none()
                        || self
                            .visible
                            .iter()
                            .any(|(doc, i, _)| (*doc, *i) == (id, index)))
                {
                    continue;
                }
                if let Some(bitmap) = pixels {
                    self.visible.push((id, index, bitmap));
                }
                let revision = watch.revision;
                let generation = watch.generation;
                let reset = self.reset;
                if let Some(sent) = self.rows.get_mut(&(id, index)) {
                    // A watch may cross a bitmap-only update in flight.
                    // Name the picture again even if its pixels are held.
                    if batch.pass != Pass::Words {
                        if !page.detail.is_empty() {
                            // A failed raster updates the note only. Leave
                            // the already delivered word boxes in place.
                            changes.push(Change::PreviewRows(Fill {
                                id,
                                revision,
                                generation,
                                reset,
                                first: index,
                                rows: vec![(preview::row_id(revision, index), page)],
                            }));
                            sent.bitmap = None;
                            sent.generation = generation;
                            continue;
                        }
                        if let Some(bitmap) = page.bitmap
                            && (sent.generation != generation || sent.bitmap != Some(bitmap))
                        {
                            changes.push(Change::PreviewBitmap(preview::Bitmap {
                                id,
                                revision,
                                generation,
                                reset,
                                index,
                                bitmap,
                            }));
                        }
                        sent.generation = generation;
                        sent.bitmap = page.bitmap;
                        continue;
                    }
                    if sent.generation == generation
                        || !watch.need.iter().any(|r| r.contains(index))
                    {
                        continue;
                    }
                    room += sent.charge.saturating_sub(256);
                }
                if page.cost().is_none_or(|cost| {
                    cost.saturating_sub(256) > room || cost + 1024 > preview::MOST_TEXT
                }) {
                    render::omit_words(&mut page);
                }
                let charge = page.cost().expect("checked page");
                room -= charge.saturating_sub(256);
                self.rows.insert(
                    (id, index),
                    Sent {
                        generation,
                        charge,
                        bitmap: page.bitmap,
                    },
                );
                changes.push(Change::PreviewRows(Fill {
                    id,
                    revision,
                    generation,
                    reset,
                    first: index,
                    rows: vec![(preview::row_id(revision, index), page)],
                }));
            }
            // A change elsewhere in the window need not read this
            // page's text a second time. A later watch may ask anew.
            watch.need.clear();
        }
    }
}

fn charge(head: &Head) -> usize {
    192 + head.of.detail.len() + head.of.sizes.len() * 12
}
