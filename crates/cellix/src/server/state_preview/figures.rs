//! Visible figures in editable pages. The wire names a place in a watched
//! document, never a path. Copy only the requested notebook results and
//! resolve files, check stamps and decode on a worker for this window.

use super::{render, worker};
use crate::App;
use base64::Engine;
use cellix_render::Bitmap;
use cellix_wire::figures::{MAX_WIDTH, MOST, Note, Picture, Shown, Source, Want, Watch};
use cellix_wire::state::{Change, ObjectId};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

const FILE: u64 = 64 << 20;
const ENCODED: usize = 32 << 20;

#[derive(PartialEq, Eq)]
enum Input {
    /// The first of these that's there.
    File(Vec<PathBuf>),
    Printed(String),
    /// A piece of LaTeX, by where its picture is kept.
    Drawn(PathBuf, u64),
}

fn input(app: &App, want: Want, room: &mut usize) -> Option<Input> {
    let buffer = app.state_buffer(want.id)?;
    if buffer.revision() != want.revision || buffer.rope().len_bytes() > 256 << 10 {
        return None;
    }
    match want.slot.source {
        Source::Project { line, digest } => {
            let text = buffer.rope().get_line(line as usize)?.to_string();
            let image = cellix_doc::figure::image_line(&text)?;
            if image.path.len() > 4096 || cellix_wire::notebook::digest([image.path]) != digest {
                return None;
            }
            Some(Input::File(vec![buffer.path()?.parent()?.join(image.path)]))
        }
        Source::Graphic { line, digest } => {
            let text = buffer.rope().get_line(line as usize)?.to_string();
            let named = crate::rendered::graphic_named(&text)?;
            if named.len() > 4096 || cellix_wire::notebook::digest([named.as_str()]) != digest {
                return None;
            }
            // Where LaTeX looks: from the paper's root, then each `\\graphicspath` folder.
            let paper = app.state_paper(want.id)?;
            let folders = match paper.project.pictures.as_slice() {
                [] => vec![paper.path?.parent()?.to_path_buf()],
                folders => folders.to_vec(),
            };
            Some(Input::File(
                folders.iter().map(|f| f.join(&named)).collect(),
            ))
        }
        Source::Drawn {
            first,
            last,
            digest,
        } => {
            let (folder, key) = app.state_drawn(want.id, (first, last), digest)?;
            Some(Input::Drawn(folder, key))
        }
        Source::Printed {
            cell,
            output,
            stamp,
        } => {
            let book = app.state_notebook(want.id)?;
            if book.stamp != stamp {
                return None;
            }
            let data = book
                .book
                .encoded_picture(cell as usize, output as usize, *room)?;
            *room -= data.len();
            Some(Input::Printed(data))
        }
        Source::Unknown => None,
    }
}

/// Use the extension search of a page, then check the actual destination,
/// including a symlink or a name with '..', before opening anything.
fn project(root: &Path, named: &Path) -> Option<PathBuf> {
    let root = root.canonicalize().ok()?;
    let found = crate::rendered::picture_path(named)?;
    let path = found.canonicalize().ok()?;
    path.starts_with(root).then_some(path)
}

struct Request {
    generation: u64,
    root: PathBuf,
    cell: (u32, u32),
    across: u32,
    room: usize,
    inputs: Vec<(u32, Option<Input>)>,
}

fn draw(
    input: &Input,
    path: Option<&Path>,
    width: u32,
    cell: (u32, u32),
    room: usize,
) -> Option<(Picture, Bitmap)> {
    let (bytes, format) = match input {
        Input::Printed(data) => {
            let text: String = data.split_whitespace().collect();
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(text)
                .ok()?;
            let format = image::guess_format(&bytes).ok()?;
            if !matches!(format, image::ImageFormat::Png | image::ImageFormat::Jpeg) {
                return None;
            }
            (bytes, format)
        }
        Input::Drawn(_, key) => {
            let bytes = crate::rendered::read_regular(path?, FILE).ok()?;
            let bitmap = crate::rendered::built_bitmap(bytes, *key, cell, width)?;
            let picture = Picture {
                bitmap: bitmap.id,
                width: bitmap.width,
                height: bitmap.height,
                ink: bitmap.kind == cellix_render::Pixels::Coverage,
            };
            return (bitmap.pixels.len() <= room).then_some((picture, bitmap));
        }
        Input::File(_) => {
            let path = path?;
            let bytes = crate::rendered::read_regular(path, FILE).ok()?;
            if path.extension().is_some_and(|s| s == "svg") {
                let svg = std::str::from_utf8(&bytes).ok()?;
                let raster = cellix_doc::diagram::project_svg(
                    svg,
                    crate::rendered::device_scale(cell),
                    width,
                )
                .ok()?;
                return sized(
                    image::RgbaImage::from_raw(raster.width, raster.height, raster.rgba)?,
                    room,
                );
            }
            if path.extension().is_some_and(|s| s == "pdf") {
                let pdf = cellix_doc::pdf::Document::open(bytes).ok()?;
                let (w, h) = render::sheet(&pdf, 0)?;
                if (width as f64).powi(2) * f64::from(h / w) > 16_000_000. {
                    return None;
                }
                let page = pdf.render(0, width)?;
                return sized(
                    image::RgbaImage::from_raw(
                        page.width,
                        page.height,
                        Arc::unwrap_or_clone(page.rgba),
                    )?,
                    room,
                );
            }
            (bytes, image::ImageFormat::from_path(path).ok()?)
        }
    };
    let (w, h) = image::ImageReader::with_format(std::io::Cursor::new(&bytes), format)
        .into_dimensions()
        .ok()?;
    if w == 0 || h == 0 || w.max(h) > 32768 || u64::from(w) * u64::from(h) > render::IMAGE_PIXELS {
        return None;
    }
    let natural = (w as f32, h as f32);
    let width = width.min(w);
    let height = (h * width / w).max(1);
    let size = render::Size::capped(natural, width, cellix_wire::preview::Kind::Image);
    let size = size.scaled(render::fit(&[size], room));
    let image = render::Source::Image(bytes, format, (w, h));
    let bitmap = render::picture(&image, 0, size).ok()??;
    (bitmap.pixels.len() <= room).then_some((
        Picture {
            bitmap: bitmap.id,
            width,
            height,
            ink: false,
        },
        bitmap,
    ))
}

fn sized(image: image::RgbaImage, room: usize) -> Option<(Picture, Bitmap)> {
    let (width, height) = image.dimensions();
    let size = render::Size::capped(
        (width as f32, height as f32),
        width,
        cellix_wire::preview::Kind::Image,
    );
    let scaled = size.scaled(render::fit(&[size], room));
    let image = if scaled.width < width {
        image::imageops::thumbnail(&image, scaled.width, (scaled.height() as u32).max(1))
    } else {
        image
    };
    let bitmap = render::bitmap(image.width(), image.height(), Arc::new(image.into_raw()));
    (bitmap.pixels.len() <= room).then_some((
        Picture {
            bitmap: bitmap.id,
            width,
            height,
            ink: false,
        },
        bitmap,
    ))
}

/// Why there's no picture for `input`, whose file is at `path` if it has one.
fn why(input: &Input, path: Option<&Path>) -> Option<Note> {
    use crate::snippets::State;
    match (input, path) {
        (Input::Drawn(folder, key), _) => Some(match crate::snippets::state(folder, *key) {
            State::Missing => Note::Drawing,
            State::Failed(said) | State::Stopped(said) => Note::Failed(said),
            State::Ready(_) => Note::Failed("its picture couldn't be read".into()),
        }),
        (Input::File(_), None) => Some(Note::Missing),
        _ => None,
    }
}

type Answer = Vec<Result<(Picture, Bitmap), Option<Note>>>;
type Slot<T> = Arc<Mutex<Option<T>>>;

struct Worker {
    pending: Slot<Arc<Request>>,
    ready: Slot<(Arc<Request>, Answer)>,
    wake: mpsc::SyncSender<()>,
}

impl Worker {
    fn start() -> std::io::Result<Self> {
        let pending: Slot<Arc<Request>> = Arc::default();
        let ready: Slot<(Arc<Request>, Answer)> = Arc::default();
        let (wake, rx) = mpsc::sync_channel(1);
        let worker = Worker {
            pending: pending.clone(),
            ready: ready.clone(),
            wake,
        };
        std::thread::Builder::new()
            .name("page-figures".into())
            .spawn(move || {
                let mut request = None;
                let mut previous = Vec::new();
                let mut last: Option<(Arc<Request>, Answer)> = None;
                loop {
                    if rx.recv_timeout(Duration::from_millis(500))
                        == Err(mpsc::RecvTimeoutError::Disconnected)
                    {
                        return;
                    }
                    let next = pending.lock().unwrap().take();
                    let changed = next.is_some();
                    request = next.or(request);
                    let Some(req) = &request else { continue };
                    let paths: Vec<_> = req
                        .inputs
                        .iter()
                        .map(|(_, source)| {
                            let path = match source.as_ref()? {
                                Input::File(named) => {
                                    named.iter().find_map(|named| project(&req.root, named))?
                                }
                                // Comes, or says why it can't, as LaTeX finishes.
                                Input::Drawn(folder, key) => crate::snippets::kept(folder, *key)?,
                                Input::Printed(_) => return None,
                            };
                            let stamp = worker::stamp(&path)?;
                            Some((path, stamp))
                        })
                        .collect();
                    if !changed && paths == previous {
                        continue;
                    }
                    // Typing elsewhere can advance the document revision without
                    // changing a single picture. Reuse this visible set only.
                    if paths == previous
                        && let Some((old, answer)) = &last
                        && (old.room, old.cell) == (req.room, req.cell)
                        && old.inputs == req.inputs
                    {
                        *ready.lock().unwrap() = Some((req.clone(), answer.clone()));
                        crate::wake::poke();
                        continue;
                    }
                    last = None;
                    previous = paths;
                    let share = req.room / req.inputs.len().max(1);
                    let mut answer = Vec::new();
                    for ((width, input), file) in req.inputs.iter().zip(&previous) {
                        if Arc::strong_count(&pending) == 1 {
                            return;
                        }
                        if pending.lock().unwrap().is_some() {
                            break;
                        }
                        let path = file.as_ref().map(|(p, _)| p.as_path());
                        let result = cellix_doc::contain::contained(|| {
                            draw(input.as_ref()?, path, *width, req.cell, share)
                        })
                        .flatten();
                        let why = || why(input.as_ref()?, path);
                        answer.push(result.ok_or_else(why));
                    }
                    if answer.len() == req.inputs.len() {
                        last = Some((req.clone(), answer.clone()));
                        *ready.lock().unwrap() = Some((req.clone(), answer));
                        crate::wake::poke();
                    }
                }
            })?;
        Ok(worker)
    }
}

#[derive(Default)]
pub struct Pages {
    watch: Option<Watch>,
    desired: Option<Arc<Request>>,
    worker: Option<Worker>,
    visible: Vec<Bitmap>,
    pub owed: bool,
}

impl Pages {
    pub fn watch(&mut self, watch: Watch) {
        if watch.visible.len() > MOST
            || self
                .watch
                .as_ref()
                .is_some_and(|w| w.generation >= watch.generation)
            || watch
                .visible
                .iter()
                .any(|w| !(1..=MAX_WIDTH).contains(&w.slot.width))
        {
            return;
        }
        self.visible.clear();
        self.desired = None;
        if watch.visible.is_empty() {
            self.worker = None;
        }
        self.watch = Some(watch);
    }

    pub fn watching(&self) -> bool {
        self.watch.as_ref().is_some_and(|w| !w.visible.is_empty())
    }

    pub fn ready(&self) -> bool {
        self.worker
            .as_ref()
            .is_some_and(|w| w.ready.lock().unwrap().is_some())
    }

    pub fn used(&self) -> usize {
        self.visible.iter().map(|b| b.pixels.len()).sum()
    }

    pub fn visible(&self) -> impl Iterator<Item = &Bitmap> {
        self.visible.iter()
    }

    pub fn changes(
        &mut self,
        app: &App,
        room: usize,
        watched: impl Fn(ObjectId) -> bool,
        budget: &mut usize,
        changes: &mut Vec<Change>,
    ) {
        self.owed = false;
        let Some(watch) = self.watch.as_ref().filter(|w| !w.visible.is_empty()) else {
            return;
        };
        let Some(cell) = app
            .measure()
            .cell_pixels()
            .filter(|_| !app.measure().in_cells())
        else {
            return;
        };
        if room == 0 {
            return;
        }
        let across = u32::from(app.size().0).saturating_mul(cell.0).max(1);
        if self
            .desired
            .as_ref()
            .is_none_or(|r| (r.room, r.across, r.cell) != (room, across, cell))
        {
            let mut left = ENCODED;
            let inputs = watch
                .visible
                .iter()
                .map(|&want| {
                    let width = u32::from(want.slot.width).min(across);
                    let source = if watched(want.id) {
                        input(app, want, &mut left)
                    } else {
                        None
                    };
                    (width, source)
                })
                .collect();
            let request = Arc::new(Request {
                generation: watch.generation,
                root: app.workspace.root().to_path_buf(),
                cell,
                across,
                room,
                inputs,
            });
            if self.worker.is_none() {
                self.worker = Worker::start().ok();
            }
            let Some(worker) = &self.worker else { return };
            *worker.pending.lock().unwrap() = Some(request.clone());
            let _ = worker.wake.try_send(());
            self.desired = Some(request);
        }
        let Some(worker) = &self.worker else { return };
        let mut ready = worker.ready.lock().unwrap();
        let Some((request, answer)) = ready.as_ref() else {
            return;
        };
        if !self
            .desired
            .as_ref()
            .is_some_and(|r| Arc::ptr_eq(r, request))
        {
            ready.take();
            return;
        }
        let said = |entry: &Result<_, Option<Note>>| match entry {
            Err(Some(Note::Failed(why))) => why.len(),
            _ => 0,
        };
        let cost = 64 + answer.len() * 64 + answer.iter().map(said).sum::<usize>();
        if *budget < cost {
            self.owed = true;
            return;
        }
        *budget -= cost;
        let (request, answer) = ready.take().unwrap();
        self.visible.clear();
        let mut notes = Vec::new();
        let pictures = (0..)
            .zip(answer)
            .map(|(at, entry)| match entry {
                Ok((picture, bitmap)) => {
                    self.visible.push(bitmap);
                    Some(picture)
                }
                Err(note) => {
                    notes.extend(note.map(|note| (at, note)));
                    None
                }
            })
            .collect();
        changes.push(Change::Figures(Shown {
            generation: request.generation,
            pictures,
            notes,
        }));
    }
}

#[test]
fn figure_watches_bound_work_and_reduction_keeps_the_shape_the_page_asked_for() {
    let want = Want {
        id: 8,
        revision: 1,
        slot: cellix_wire::figures::Slot {
            source: Source::Project { line: 2, digest: 1 },
            width: 500,
        },
    };
    let mut pages = Pages::default();
    pages.watch(Watch {
        generation: 1,
        visible: vec![want; MOST + 1],
    });
    assert!(!pages.watching());
    pages.watch(Watch {
        generation: 2,
        visible: vec![want; MOST],
    });
    pages.watch(Watch {
        generation: 1,
        visible: vec![],
    });
    assert!(pages.watching());
    let (shape, pixels) = sized(image::RgbaImage::new(900, 600), 64 << 10).unwrap();
    assert_eq!((shape.width, shape.height), (900, 600));
    assert!(pixels.width < 900 && pixels.pixels.len() <= 64 << 10);
    pages.watch(Watch {
        generation: 3,
        visible: vec![],
    });
    assert!(!pages.watching());
}
