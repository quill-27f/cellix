//! One worker for the visible set in a window. Only one request and one
//! set of replies can wait. A flurry of wheel events replaces the pending request.

use super::render::{self, Size};
use cellix_render::Bitmap;
use cellix_wire::preview::{self, Book, Head, Kind, Page, State};
use cellix_wire::state::{ObjectId, Watch};
use std::{
    collections::{BTreeMap, VecDeque},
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
    pub remote: bool,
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

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Pass {
    #[default]
    Words,
    Coarse,
    Sharp,
}

#[derive(Default)]
pub(super) struct Batch {
    pub pass: Pass,
    pub heads: BTreeMap<ObjectId, Head>,
    pub pages: BTreeMap<ObjectId, Vec<render::Decoded>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    file: (u64, u64, i64, i64),
}

pub(super) fn stamp(path: &Path) -> Option<Stamp> {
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
        detail: detail(error),
    }
}

pub(super) fn detail(error: String) -> String {
    if error.trim().is_empty() || error.contains(['/', '\\']) || error.chars().any(char::is_control)
    {
        "The file can't be read.".into()
    } else {
        error.chars().take(240).collect()
    }
}

const FIRST_WIDTH: u32 = 320;
const CACHE_BYTES: u64 = 256 << 20;
struct Opened {
    path: PathBuf,
    stamp: Option<Stamp>,
    head: Head,
    source: Option<render::Source>,
    keep: bool,
}

#[derive(Default)]
struct Books {
    /// Share pixels with the last reply for sheets still on screen.
    /// Keyed by revision (unique to the open file), page and raster width.
    pictures: BTreeMap<(u64, u32, u32), Bitmap>,
    by_id: BTreeMap<ObjectId, Opened>,
    #[cfg(test)]
    opens: usize,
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
        self.refresh_under(request, CACHE_BYTES)
    }

    fn refresh_under(&mut self, request: &Request, allowance: u64) -> bool {
        let mut changed = false;
        self.by_id
            .retain(|id, _| request.targets.iter().any(|t| t.watch.id == *id));
        let stamps: Vec<_> = request.targets.iter().map(|t| stamp(&t.path)).collect();
        let bytes: u64 = stamps
            .iter()
            .flatten()
            .filter(|s| s.len <= render::FILE_LIMIT)
            .map(|s| s.len)
            .sum();
        for (i, (target, file)) in request.targets.iter().zip(stamps).enumerate() {
            let id = target.watch.id;
            let keep = i == 0 || bytes <= allowance;
            if let Some(old) = self.by_id.get_mut(&id)
                && old.path == target.path
                && old.stamp == file
            {
                old.keep = keep;
                if !keep {
                    old.source = None;
                }
                continue;
            }
            self.by_id.remove(&id);
            let opened = self.open(target).and_then(|source| {
                let of = source.book()?;
                Ok((of, keep.then_some(source)))
            });
            let (of, source) = opened.unwrap_or_else(|e| (failure(e, file.is_none()), None));
            let head = Head {
                id,
                revision: next_revision(),
                rows: of.sizes.len() as u32,
                of,
            };
            self.by_id.insert(
                id,
                Opened {
                    path: target.path.clone(),
                    stamp: file,
                    head,
                    source,
                    keep,
                },
            );
            changed = true;
        }
        changed
    }

    fn open(&mut self, target: &Target) -> Result<render::Source, String> {
        #[cfg(test)]
        {
            self.opens += 1;
        }
        render::read(&target.path, target.kind)
    }

    /// The front document may be larger than the allowance on its own.
    /// Keep it through a scroll. Any other large document is used just
    /// for the duration of this read.
    fn pages(
        &mut self,
        target: &Target,
        pass: Pass,
        decode: &[(u32, Size)],
        room: &mut usize,
    ) -> Result<Vec<render::Decoded>, String> {
        if decode.is_empty() {
            return Ok(vec![]);
        }
        let id = target.watch.id;
        let need = if pass == Pass::Words {
            target.watch.need.as_slice()
        } else {
            &[]
        };
        if self.by_id[&id].source.is_none() {
            let opened = self.open(target)?;
            if self.by_id[&id].keep {
                self.by_id.get_mut(&id).unwrap().source = Some(opened);
            } else {
                return Ok(render::pages(&opened, decode, need, room));
            }
        }
        let source = self.by_id[&id].source.as_ref().unwrap();
        Ok(render::pages(source, decode, need, room))
    }

    fn draw(&mut self, request: &Request, pass: Pass) -> Batch {
        let mut batch = Batch {
            pass,
            ..Batch::default()
        };
        let previous = if pass == Pass::Sharp {
            std::mem::take(&mut self.pictures)
        } else {
            BTreeMap::new()
        };
        let mut sizes = Vec::new();
        let mut capacity = Vec::new();
        let mut wanted = Vec::new();
        for target in &request.targets {
            let watch = &target.watch;
            let head = &self.by_id[&watch.id].head;
            batch.heads.insert(watch.id, head.clone());
            if pass != Pass::Words {
                capacity.extend(reserve(target, head, request.viewport_height));
            }
            if watch.revision != head.revision {
                continue;
            }
            let (ranges, width) = match pass {
                Pass::Words => (&watch.need, 0),
                _ if watch.resolution == 0 => continue,
                _ => (&watch.ranges, watch.resolution),
            };
            for index in ranges.iter().flat_map(|r| r.start..r.end) {
                if let Some(&size) = head.of.sizes.get(index as usize) {
                    sizes.push(Size::capped(size, width.into(), target.kind));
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
            let mut pages: Vec<_> = wanted
                .iter()
                .zip(&sizes)
                .filter(|((file, _), _)| *file == id)
                .map(|((_, i), size)| (*i, size.scaled(scale)))
                .collect();
            if pass == Pass::Coarse {
                // A small first picture only helps a new sheet. Never
                // downsample an existing picture during resize or zoom.
                let rev = target.watch.revision;
                pages.retain(|(index, size)| {
                    target.kind == Kind::Pdf
                        && size.width > 2 * FIRST_WIDTH
                        && self
                            .pictures
                            .range((rev, *index, 0)..=(rev, *index, u32::MAX))
                            .next()
                            .is_none()
                });
                for (_, size) in &mut pages {
                    size.width = FIRST_WIDTH;
                }
            }
            if pages.is_empty() {
                continue;
            }
            let revision = target.watch.revision;
            let mut reuse = Vec::new();
            let mut decode = Vec::new();
            for &(index, size) in &pages {
                if let Some(bitmap) = previous.get(&(revision, index, size.width)) {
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
            match self.pages(target, pass, &decode, &mut room) {
                Ok(mut decoded) => {
                    decoded.extend(reuse);
                    decoded.sort_unstable_by_key(|(index, _, _)| *index);
                    for ((index, page, picture), (_, size)) in decoded.iter_mut().zip(pages) {
                        if pass == Pass::Sharp && size.width == 0 {
                            page.detail = "This page can't be drawn.".into();
                        }
                        if pass == Pass::Sharp
                            && let Some(bitmap) = picture
                        {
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
                    if let Some(opened) = self.by_id.get_mut(&id) {
                        opened.head = head.clone();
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
type Replies = Arc<Mutex<VecDeque<Reply>>>;
type Slot<T> = Arc<Mutex<Option<T>>>;

pub(super) struct Worker {
    pending: Slot<Arc<Request>>,
    ready: Replies,
    tell: SyncSender<()>,
}

impl Worker {
    pub fn spawn() -> std::io::Result<Self> {
        let (tell, asks) = mpsc::sync_channel(1);
        let pending: Slot<Arc<Request>> = Arc::default();
        let ready: Replies = Arc::default();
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
                    // Never wait for a raster before sending the text layer.
                    // A new watch or a rebuild supersedes the whole queue.
                    ready.lock().unwrap().clear();
                    for pass in [Pass::Words, Pass::Coarse, Pass::Sharp] {
                        if pass == Pass::Coarse && !current.remote {
                            continue;
                        }
                        if pending.lock().unwrap().is_some() {
                            break;
                        }
                        let batch = books.draw(current, pass);
                        if current
                            .targets
                            .iter()
                            .any(|t| stamp(&t.path) != books.by_id[&t.watch.id].stamp)
                        {
                            break;
                        }
                        if pass == Pass::Words || !batch.pages.is_empty() {
                            ready.lock().unwrap().push_back((current.clone(), batch));
                            crate::wake::poke();
                        }
                    }
                }
            })?;
        Ok(result)
    }

    pub fn ask(&self, request: Arc<Request>) {
        *self.pending.lock().unwrap() = Some(request);
        let _ = self.tell.try_send(());
    }

    pub fn ready(&self) -> bool {
        !self.ready.lock().unwrap().is_empty()
    }

    pub fn poll(&self, idle: bool) -> Option<Reply> {
        let mut ready = self.ready.lock().unwrap();
        if idle
            && ready.front().is_some_and(|(_, b)| b.pass == Pass::Coarse)
            && ready.get(1).is_some_and(|(_, b)| b.pass == Pass::Sharp)
        {
            ready.pop_front();
        }
        ready.pop_front()
    }
}

#[test]
fn scrolling_ten_pages_opens_the_pdf_and_its_text_layer_once() {
    use cellix_wire::state::Lines;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("manual.pdf");
    std::fs::write(
        &path,
        cellix_doc::pdf::text_pages(&vec![vec![(20., 35., 14., "Hello")]; 10]),
    )
    .unwrap();
    let mut books = Books::default();
    let mut request = Request {
        remote: false,
        bytes: 16 << 20,
        viewport_height: 900,
        targets: vec![Target {
            path: path.clone(),
            kind: Kind::Pdf,
            watch: Watch {
                id: 7,
                revision: 0,
                generation: 1,
                resolution: 160,
                ranges: vec![Lines::new(0, 1)],
                need: vec![],
            },
        }],
    };
    assert!(books.refresh(&request));
    request.targets[0].watch.revision = books.by_id[&7].head.revision;
    for i in 0..10 {
        let w = &mut request.targets[0].watch;
        w.generation += 1;
        w.ranges = vec![Lines::new(i, i + 1)];
        w.need.clone_from(&w.ranges);
        assert!(!books.refresh(&request));
        let words = books.draw(&request, Pass::Words);
        let (index, page, pixels) = &words.pages[&7][0];
        assert_eq!(*index, i);
        assert!(pixels.is_none() && page.words[0].text == "Hello");
        let reply = books.draw(&request, Pass::Sharp);
        let (index, page, pixels) = &reply.pages[&7][0];
        assert_eq!(*index, i);
        assert!(pixels.is_some() && page.words.is_empty());
    }
    assert_eq!(books.opens, 1);
    std::fs::write(&path, cellix_doc::pdf::scan_pages(1)).unwrap();
    assert!(books.refresh(&request));
    assert_eq!(books.opens, 2);
    request.targets.clear();
    books.refresh(&request);
    assert!(books.by_id.is_empty());
}

#[test]
fn past_the_preview_file_allowance_only_the_front_book_stays_parsed() {
    use cellix_wire::state::Lines;
    let dir = tempfile::tempdir().unwrap();
    let data = cellix_doc::pdf::scan_pages(1);
    let targets = [7, 8]
        .into_iter()
        .map(|id| {
            let path = dir.path().join(format!("{id}.pdf"));
            std::fs::write(&path, &data).unwrap();
            Target {
                path,
                kind: Kind::Pdf,
                watch: Watch {
                    id,
                    revision: 0,
                    generation: 1,
                    resolution: 160,
                    ranges: vec![Lines::new(0, 1)],
                    need: vec![],
                },
            }
        })
        .collect();
    let mut request = Request {
        remote: false,
        targets,
        bytes: 16 << 20,
        viewport_height: 900,
    };
    let mut books = Books::default();
    let limit = data.len() as u64 * 2;
    books.refresh_under(&request, limit);
    assert!(books.by_id.values().all(|b| b.source.is_some()));
    books.refresh_under(&request, limit - 1);
    assert!(books.by_id[&7].source.is_some());
    assert!(books.by_id[&8].source.is_none());
    request.targets.reverse();
    for target in &mut request.targets {
        target.watch.revision = books.by_id[&target.watch.id].head.revision;
    }
    books.refresh_under(&request, limit - 1);
    assert_eq!(books.draw(&request, Pass::Sharp).pages.len(), 2);
    assert!(books.by_id[&8].source.is_some());
    assert!(books.by_id[&7].source.is_none());
}

#[test]
fn an_idle_preview_link_skips_a_coarse_sheet_if_the_sharp_one_is_ready() {
    let worker = Worker::spawn().unwrap();
    let request = Arc::new(Request {
        remote: true,
        targets: vec![],
        bytes: 1,
        viewport_height: 1,
    });
    for idle in [false, true] {
        for pass in [Pass::Coarse, Pass::Sharp] {
            worker.ready.lock().unwrap().push_back((
                request.clone(),
                Batch {
                    pass,
                    ..Batch::default()
                },
            ));
        }
        if !idle {
            assert!(worker.poll(idle).unwrap().1.pass == Pass::Coarse);
        }
        assert!(worker.poll(idle).unwrap().1.pass == Pass::Sharp);
        assert!(!worker.ready());
    }
}
