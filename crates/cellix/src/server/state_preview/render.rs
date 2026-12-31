//! Only the worker opens files and decodes them. A path is taken from the
//! host's open file, never from a watch. Like an explicit Open on frames,
//! this follows symlinks and permits an absolute path outside the project.

use cellix_doc::pdf::Document;
use cellix_render::{Bitmap, Pixels};
use cellix_wire::preview::{self, Book, Kind, Page, State, Word};
use std::{path::Path, sync::Arc};

const FILE_LIMIT: u64 = 64 << 20;
const IMAGE_PIXELS: u64 = 32_000_000;
const LONG_SIDE: u32 = 8192;

/// Page dimensions in points, or an image's original pixel dimensions.
#[derive(Clone, Copy, Debug)]
pub(super) struct Size {
    pub natural: (f32, f32),
    pub width: u32,
}

impl Size {
    pub(super) fn height(self) -> f64 {
        f64::from(self.width) * f64::from(self.natural.1) / f64::from(self.natural.0)
    }

    pub fn capped(natural: (f32, f32), width: u32, kind: Kind) -> Self {
        let max_width = if kind == Kind::Image {
            natural.0 as u32
        } else {
            LONG_SIDE
        };
        let mut size = Self {
            natural,
            width: width.min(max_width).min(LONG_SIDE),
        };
        if size.height() > f64::from(LONG_SIDE) {
            size.width =
                (f64::from(size.width) * f64::from(LONG_SIDE) / size.height()).floor() as u32;
        }
        size
    }

    pub fn charge(self) -> usize {
        if self.width == 0 {
            return 0;
        }
        // RGBA in ledger::Sent, before deflation. Allow a pixel of
        // rounding on either dimension when the renderer applies scale.
        4 * (self.width as usize + 1) * (self.height().ceil() as usize + 1)
    }

    pub(super) fn scaled(self, scale: f64) -> Self {
        if self.width == 0 {
            return self;
        }
        Self {
            width: ((f64::from(self.width) * scale) as u32).max(1),
            ..self
        }
    }
}

/// One common scale across panes, including split panes. Charging the
/// rounded sizes keeps even a tall, skinny page within the same budget.
pub(super) fn fit(sizes: &[Size], budget: usize) -> f64 {
    let fits = |scale| {
        sizes
            .iter()
            .map(|s| s.scaled(scale).charge())
            .sum::<usize>()
            <= budget
    };
    if fits(1.) {
        return 1.;
    }
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..20 {
        let middle = (lo + hi) / 2.;
        if fits(middle) {
            lo = middle;
        } else {
            hi = middle;
        }
    }
    lo
}

enum Source {
    Pdf(Document),
    Image(Vec<u8>, image::ImageFormat, (u32, u32)),
}

fn read(path: &Path, kind: Kind) -> Result<Source, String> {
    let bytes =
        crate::rendered::read_regular(path, FILE_LIMIT).map_err(|error| error.to_string())?;
    match kind {
        Kind::Pdf => {
            let doc = Document::open(bytes)?;
            if doc.pages() == 0 {
                return Err("This PDF can't be read".into());
            }
            if doc.pages() > preview::MOST_PAGES {
                return Err("This PDF has more than 16,384 pages.".into());
            }
            Ok(Source::Pdf(doc))
        }
        Kind::Image => {
            let format = image::ImageFormat::from_path(path).map_err(|e| e.to_string())?;
            let dimensions = image::ImageReader::with_format(std::io::Cursor::new(&bytes), format)
                .into_dimensions()
                .map_err(|e| e.to_string())?;
            let (w, h) = dimensions;
            if w == 0 || h == 0 || w.max(h) > 32768 || u64::from(w) * u64::from(h) > IMAGE_PIXELS {
                return Err("This image is too large".into());
            }
            Ok(Source::Image(bytes, format, dimensions))
        }
        Kind::Unknown => Err("This preview can't be shown".into()),
    }
}

pub(super) fn book(path: &Path, kind: Kind) -> Result<Book, String> {
    let sizes = match read(path, kind)? {
        Source::Pdf(doc) => (0..doc.pages())
            .map(|i| doc.size(i))
            .collect::<Option<Vec<_>>>()
            .ok_or("This PDF can't be read")?,
        Source::Image(_, _, (w, h)) => vec![(w as f32, h as f32)],
    };
    checked_book(sizes)
}

pub(super) fn checked_book(sizes: Vec<(f32, f32)>) -> Result<Book, String> {
    let book = Book {
        state: State::Ready,
        sizes,
        detail: String::new(),
    };
    if !book.valid(book.sizes.len() as u32)
        || book
            .sizes
            .iter()
            .any(|&(w, h)| w / h > 2048. || h / w > 2048.)
    {
        return Err("This page is too large".into());
    }
    Ok(book)
}

fn bitmap(width: u32, height: u32, pixels: Arc<Vec<u8>>) -> Bitmap {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    ("preview", width, height, &pixels).hash(&mut hash);
    Bitmap {
        id: hash.finish(),
        width,
        height,
        pixels,
        kind: Pixels::Rgba,
    }
}

pub(super) type Decoded = (u32, Page, Option<Bitmap>);

/// Decode all requested pages of one file from the same read. A changed
/// file is discarded by the caller before any of these results are used.
pub(super) fn pages(
    path: &Path,
    kind: Kind,
    requested: &[(u32, Size)],
    need: &[cellix_wire::state::Lines],
    text_room: &mut usize,
) -> Result<Vec<Decoded>, String> {
    if requested.is_empty() {
        return Ok(Vec::new());
    }
    let source = read(path, kind)?;
    let reader = match &source {
        Source::Pdf(doc) if !need.is_empty() => doc.text_reader(),
        _ => None,
    };
    let mut result = Vec::new();
    for &(index, size) in requested {
        let i = index as usize;
        let picture = match &source {
            _ if size.width == 0 => None,
            Source::Pdf(doc) => {
                if doc.size(i) != Some(size.natural) {
                    return Err("The PDF changed".into());
                }
                let draw = doc.render(i, size.width).ok_or("This PDF can't be read")?;
                Some(bitmap(draw.width, draw.height, draw.rgba))
            }
            Source::Image(bytes, format, (w, h)) => {
                let mut reader =
                    image::ImageReader::with_format(std::io::Cursor::new(bytes), *format);
                let mut limits = image::Limits::default();
                limits.max_image_width = Some(*w);
                limits.max_image_height = Some(*h);
                limits.max_alloc = Some(IMAGE_PIXELS * 8);
                reader.limits(limits);
                let image = reader.decode().map_err(|e| e.to_string())?.to_rgba8();
                let image = if size.width < *w {
                    image::imageops::thumbnail(&image, size.width, (*h * size.width / *w).max(1))
                } else {
                    image
                };
                Some(bitmap(
                    image.width(),
                    image.height(),
                    Arc::new(image.into_raw()),
                ))
            }
        };
        if picture
            .as_ref()
            .is_some_and(|p| p.pixels.len() > size.charge())
        {
            return Err("This page is too large".into());
        }
        let words = reader
            .as_ref()
            .filter(|_| need.iter().any(|r| r.contains(index)))
            .map_or_else(Vec::new, |reader| reader.page(i));
        let mut page = Page {
            bitmap: picture.as_ref().map(|p| p.id),
            words: checked_words(words),
            detail: String::new(),
        };
        if let Some(cost) = page.cost().filter(|cost| *cost <= *text_room) {
            *text_room -= cost;
        } else {
            omit_words(&mut page);
        }
        result.push((index, page, picture));
    }
    Ok(result)
}

pub(super) fn omit_words(page: &mut Page) {
    page.words = Vec::new();
    page.detail = "Too much text to show on this page".into();
}

pub(super) fn checked_words(words: Vec<cellix_doc::pdf::Word>) -> Vec<Word> {
    words
        .into_iter()
        .filter(|word| {
            let [l, t, r, b] = word.bounds;
            l <= r
                && t <= b
                && word
                    .bounds
                    .iter()
                    .all(|v| v.is_finite() && v.abs() <= 1_000_000.)
        })
        .take(preview::MOST_WORDS + 1)
        .map(|word| Word {
            text: word.text,
            bounds: word.bounds,
        })
        .collect()
}
