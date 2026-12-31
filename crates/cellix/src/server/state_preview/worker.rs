//! One worker for the visible set in a window. Only one request and one
//! reply can wait. A flurry of wheel events replaces the pending request.

use super::render::{self, Size};
use cellix_render::Bitmap;
use cellix_wire::preview::{self, Book, Head, Kind, Page, State};
use cellix_wire::state::{ObjectId, Watch};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, SyncSender},
    },
    time::{Duration, SystemTime},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Target {
    pub path: PathBuf,
    pub kind: Kind,
    pub watch: Watch,
}

#[derive(Debug)]
pub(super) struct Request {
    pub targets: Vec<Target>,
    pub bytes: usize,
    pub viewport_height: u32,
}

impl Request {
    /// A generation fixes the ranges. Finishing its words doesn't
    /// start another round of work. A resize or a chart can do so.
    pub fn same_view(&self, other: &Self) -> bool {
        self.bytes == other.bytes
            && self.viewport_height == other.viewport_height
            && self.targets.len() == other.targets.len()
            && self.targets.iter().zip(&other.targets).all(|(a, b)| {
                a.path == b.path
                    && a.kind == b.kind
                    && a.watch.id == b.watch.id
                    && a.watch.generation == b.watch.generation
                    && a.watch.resolution == b.watch.resolution
                    && a.watch.revision == b.watch.revision
            })
    }
}

#[derive(Default)]
pub(super) struct Batch {
    pub heads: BTreeMap<ObjectId, Head>,
    pub pages: BTreeMap<ObjectId, Vec<render::Decoded>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    file: (u64, u64, i64, i64),
}

fn stamp(path: &Path) -> Option<Stamp> {
    let m = path.metadata().ok()?;
    Some(Stamp {
        len: m.len(),
        modified: m.modified().ok(),
        #[cfg(unix)]
        file: {
            use std::os::unix::fs::MetadataExt;
            (m.dev(), m.ino(), m.ctime(), m.ctime_nsec())
        },
    })
}

pub(super) fn failure(error: String, missing: bool) -> Book {
    Book {
        sizes: Vec::new(),
        state: if missing {
            State::Missing
        } else {
            State::Failed
        },
        detail: if error.trim().is_empty()
            || error.contains(['/', '\\'])
            || error.chars().any(char::is_control)
        {
            "The file can't be read.".into()
        } else {
            error.chars().take(240).collect()
        },
    }
}

#[derive(Default)]
struct Books {
    /// Share pixels with the last reply for sheets still on screen.
    /// Keyed by revision (unique to the open file), page and raster width.
    pictures: BTreeMap<(u64, u32, u32), Bitmap>,
    by_id: BTreeMap<ObjectId, (PathBuf, Option<Stamp>, Head)>,
}

/// Keep a page's resolution steady when another sheet edges into view.
/// The first and last pages need only touch the viewport. The intervening
/// pages must fit in it. Ignoring gaps and using the whole window height
/// is conservative even when the editor shares its space with a panel.
/// Charge the tallest possible set of that many sheets, render only the
/// pages actually watched. A book with just one page needs only one slot.
fn reserve(target: &Target, head: &Head, height: u32) -> Vec<Size> {
    let width = u32::from(target.watch.resolution);
    if width == 0 {
        return vec![];
    }
    let mut sizes = Vec::with_capacity(head.of.sizes.len());
    let mut first = 0;
    let mut count = 0;
    let mut between = 0.;
    let page_height = |i: usize| {
        let (w, h) = head.of.sizes[i];
        f64::from(width) * f64::from(h) / f64::from(w)
    };
    for (index, &natural) in head.of.sizes.iter().enumerate() {
        sizes.push(Size::capped(natural, width, target.kind));
        if index >= 2 {
            between += page_height(index - 1);
        }
        while first + 1 < index && between > f64::from(height) {
            first += 1;
            between -= page_height(first);
        }
        count = count.max(index + 1 - first);
    }
    sizes.sort_unstable_by_key(|s| std::cmp::Reverse(s.charge()));
    sizes.truncate(count.min(preview::MOST_VISIBLE));
    sizes
}

impl Books {
    /// File checks and all raster work run on this thread. When a PDF is
    /// rebuilt, first send its sizes. The client can then ask for the same
    /// point in the new layout, even if preceding pages changed size.
    fn refresh(&mut self, request: &Request) -> bool {
        let mut changed = false;
        self.by_id
            .retain(|id, _| request.targets.iter().any(|t| t.watch.id == *id));
        for target in &request.targets {
            let id = target.watch.id;
            let file = stamp(&target.path);
            if self
                .by_id
                .get(&id)
                .is_some_and(|(path, was, _)| *path == target.path && *was == file)
            {
                continue;
            }
            let of = cellix_doc::contain::contained(|| render::book(&target.path, target.kind))
                .unwrap_or_else(|| Err("This file can't be read.".into()))
                .unwrap_or_else(|e| failure(e, file.is_none()));
            let head = Head {
                id,
                revision: next_revision(),
                rows: of.sizes.len() as u32,
                of,
            };
            self.by_id.insert(id, (target.path.clone(), file, head));
            changed = true;
        }
        changed
    }

    fn draw(&mut self, request: &Request) -> Batch {
        let mut batch = Batch::default();
        let previous = std::mem::take(&mut self.pictures);
        let mut sizes = Vec::new();
        let mut capacity = Vec::new();
        let mut wanted = Vec::new();
        for target in &request.targets {
            let watch = &target.watch;
            let (_, _, head) = &self.by_id[&watch.id];
            batch.heads.insert(watch.id, head.clone());
            capacity.extend(reserve(target, head, request.viewport_height));
            if watch.revision != head.revision {
                continue;
            }
            for index in watch.ranges.iter().flat_map(|r| r.start..r.end) {
                if let Some(&size) = head.of.sizes.get(index as usize) {
                    sizes.push(Size::capped(size, watch.resolution.into(), target.kind));
                    wanted.push((watch.id, index));
                }
            }
        }
        // Also check the actual set for a disjoint watch from a split
        // or a client reporting more pages than can fit its display.
        let scale = render::fit(&capacity, request.bytes).min(render::fit(&sizes, request.bytes));
        let mut room = preview::HELD_TEXT
            .min(super::super::state::BATCH_TEXT_MOST / 2)
            .saturating_sub(preview::MOST_VISIBLE * 512);
        for target in &request.targets {
            let id = target.watch.id;
            let pages: Vec<_> = wanted
                .iter()
                .zip(&sizes)
                .filter(|((file, _), _)| *file == id)
                .map(|((_, i), size)| (*i, size.scaled(scale)))
                .collect();
            if pages.is_empty() {
                continue;
            }
            let revision = target.watch.revision;
            let mut reuse = Vec::new();
            let mut decode = Vec::new();
            for &(index, size) in &pages {
                if !target.watch.need.iter().any(|r| r.contains(index))
                    && let Some(bitmap) = previous.get(&(revision, index, size.width))
                {
                    reuse.push((
                        index,
                        Page {
                            bitmap: Some(bitmap.id),
                            words: Vec::new(),
                            detail: String::new(),
                        },
                        Some(bitmap.clone()),
                    ));
                } else {
                    decode.push((index, size));
                }
            }
            let result = cellix_doc::contain::contained(|| {
                render::pages(
                    &target.path,
                    target.kind,
                    &decode,
                    &target.watch.need,
                    &mut room,
                )
            })
            .unwrap_or_else(|| Err("This page can't be read.".into()));
            match result {
                Ok(mut decoded) => {
                    decoded.extend(reuse);
                    decoded.sort_unstable_by_key(|(index, _, _)| *index);
                    for ((index, _, picture), (_, size)) in decoded.iter().zip(pages) {
                        if let Some(bitmap) = picture {
                            self.pictures
                                .insert((revision, *index, size.width), bitmap.clone());
                        }
                    }
                    batch.pages.insert(id, decoded);
                }
                Err(e) => {
                    let head = Head {
                        id,
                        revision: next_revision(),
                        rows: 0,
                        of: failure(e, false),
                    };
                    if let Some((_, _, held)) = self.by_id.get_mut(&id) {
                        *held = head.clone();
                    }
                    batch.heads.insert(id, head);
                }
            }
        }
        batch
    }
}

pub(super) fn unavailable(request: &Request) -> Batch {
    let mut batch = Batch::default();
    for target in &request.targets {
        let id = target.watch.id;
        batch.heads.insert(
            id,
            Head {
                id,
                revision: next_revision(),
                rows: 0,
                of: failure("The preview couldn't start.".into(), false),
            },
        );
    }
    batch
}

fn next_revision() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

type Reply = (Arc<Request>, Batch);
type Slot<T> = Arc<Mutex<Option<T>>>;

pub(super) struct Worker {
    pending: Slot<Arc<Request>>,
    ready: Slot<Reply>,
    tell: SyncSender<()>,
}

impl Worker {
    pub fn spawn() -> std::io::Result<Self> {
        let (tell, asks) = mpsc::sync_channel(1);
        let pending: Slot<Arc<Request>> = Arc::default();
        let ready: Slot<Reply> = Arc::default();
        let result = Self {
            pending: pending.clone(),
            ready: ready.clone(),
            tell,
        };
        std::thread::Builder::new()
            .name("file-previews".into())
            .spawn(move || {
                let mut books = Books::default();
                let mut request = None;
                loop {
                    use mpsc::RecvTimeoutError;
                    let signal = asks.recv_timeout(Duration::from_millis(500));
                    if signal == Err(RecvTimeoutError::Disconnected) {
                        return;
                    }
                    let next = pending.lock().unwrap().take();
                    let changed = next.is_some();
                    request = next.or(request);
                    let Some(current) = &request else {
                        continue;
                    };
                    if !books.refresh(current) && !changed {
                        continue;
                    }
                    let batch = books.draw(current);
                    // A build or atomic replacement during the read invalidates
                    // the entire answer, including every page's words.
                    if current.targets.iter().any(|target| {
                        let (_, seen, _) = &books.by_id[&target.watch.id];
                        stamp(&target.path) != *seen
                    }) {
                        continue;
                    }
                    *ready.lock().unwrap() = Some((current.clone(), batch));
                    crate::wake::poke();
                }
            })?;
        Ok(result)
    }

    pub fn ask(&self, request: Arc<Request>) {
        *self.pending.lock().unwrap() = Some(request);
        let _ = self.tell.try_send(());
    }

    pub fn poll(&self) -> Option<Reply> {
        self.ready.lock().unwrap().take()
    }
}
