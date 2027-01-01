//! The Preview: a PDF beside its source, or an image. Pages render on a thread, one at a
//! time, so a long paper shows its first page at once and the interface never waits.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

use cellix_doc::pdf::{Document, Page, Word};
use cellix_doc::synctex::Map;
#[cfg(test)]
use cellix_render::Rect;
use cellix_render::{Bitmap, Pixels};

#[cfg(test)]
pub use cellix_components::preview::PICK_RING;
use cellix_components::preview::Preview;
pub use cellix_components::preview::{CaretMove, Hit, Picked, SIDEWAYS};

enum Update {
    /// The size of each page, in points.
    Sizes(Vec<(f32, f32)>),
    Done(usize, Page),
    /// One page's words, with the boxes they stand in, from the text layer.
    Words(usize, Vec<Word>),
    Failed(String),
}

/// What the view asks the thread that reads the file for.
enum Demand {
    /// Draw a page.
    Draw(usize),
    /// Read a page's words from the text layer.
    Text(usize),
}

pub struct PdfView {
    pub path: PathBuf,
    /// Geometry, interaction and drawing belong to the same view as in a state window.
    view: Preview,
    /// Maps pages to source lines, where the engine wrote one.
    sync: Option<Map>,
    updates: Option<Receiver<Update>>,
    generation: u64,
    /// When the file last changed, as of the last load.
    seen: Option<std::time::SystemTime>,
    /// Where a page to draw or to read is asked for: a long paper reads and draws only
    /// what's reached.
    requests: Option<std::sync::mpsc::Sender<Demand>>,
    /// Which pages of this read have been asked for to draw, and to read.
    asked: Vec<bool>,
    text_asked: Vec<bool>,
    /// Whether the cell tier has read this file's pages and words already, so opening it or
    /// a resize doesn't read them again.
    text_loaded: bool,
}

impl std::ops::Deref for PdfView {
    type Target = Preview;

    fn deref(&self) -> &Preview {
        &self.view
    }
}

impl std::ops::DerefMut for PdfView {
    fn deref_mut(&mut self) -> &mut Preview {
        &mut self.view
    }
}

fn modified(path: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// How wide and tall the image at `path` is, in pixels.
pub(crate) fn image_size(path: &Path) -> Result<(u32, u32), String> {
    crate::rendered::image_at(path, u64::MAX)?
        .into_dimensions()
        .map_err(|e| e.to_string())
}

/// An image as a page, no wider than `width` pixels.
pub(crate) fn image_page(path: &Path, width: u32) -> Result<Page, String> {
    let image = crate::rendered::image_at(path, u64::MAX)?
        .decode()
        .map_err(|e| e.to_string())?;
    let image = image.to_rgba8();
    let image = if image.width() > width {
        let height = image.height() * width / image.width();
        image::imageops::thumbnail(&image, width, height.max(1))
    } else {
        image
    };
    let (width, height) = image.dimensions();
    Ok(Page {
        width,
        height,
        rgba: std::sync::Arc::new(image.into_raw()),
    })
}

impl PdfView {
    pub fn new(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            view: Preview::new(
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                !path.extension().is_some_and(|e| e == "pdf"),
            ),
            sync: None,
            updates: None,
            generation: 0,
            seen: None,
            requests: None,
            asked: Vec::new(),
            text_asked: Vec::new(),
            text_loaded: false,
        }
    }

    /// Makes the pages fit `width` cells, loading them when the fit changes. On cells, reads
    /// the pages' words once, as that tier draws them.
    pub fn fit_to(&mut self, width: u16, cell: Option<(u32, u32)>) {
        match cell {
            Some(cell) => {
                if self.viewport() != (width, cell) {
                    self.load(width, cell);
                }
            }
            None => {
                if !self.text_loaded {
                    self.load_text();
                }
            }
        }
    }

    /// Whether this shows an image rather than a PDF.
    pub fn is_image(&self) -> bool {
        self.view.is_image()
    }

    /// Reads the file again and draws its pages `width` cells wide. Old pages stay until
    /// new ones replace them, so a rebuild doesn't flash.
    pub fn load(&mut self, width: u16, cell: (u32, u32)) {
        let (sender, updates) = crate::wake::channel();
        let path = self.path.clone();
        self.view.set_viewport(width, self.view.rows(), cell);
        self.generation += 1;
        self.updates = Some(updates);
        self.error = None;
        let pixels = self.pixel_width();
        self.seen = modified(&self.path);
        self.sync = Map::beside(&self.path);
        // A PDF's pages are read and drawn only when they're asked for, as they come into
        // view; an image is one picture and is drawn at once.
        let (requests, wanted) = std::sync::mpsc::channel::<Demand>();
        let image = self.is_image();
        self.requests = (!image).then_some(requests);
        self.asked = Vec::new();
        self.text_asked = Vec::new();
        std::thread::spawn(move || {
            if image {
                let _ = match image_page(&path, pixels) {
                    Ok(page) => sender
                        .send(Update::Sizes(vec![(page.width as f32, page.height as f32)]))
                        .and_then(|()| sender.send(Update::Done(0, page))),
                    Err(e) => sender.send(Update::Failed(e)),
                };
                return;
            }
            let opened = crate::rendered::read_regular(&path, u64::MAX)
                .map_err(|e| e.to_string())
                .and_then(Document::open);
            let document = match opened {
                Ok(document) => document,
                Err(e) => {
                    let _ = sender.send(Update::Failed(e));
                    return;
                }
            };
            let sizes = (0..document.pages()).filter_map(|p| document.size(p));
            let _ = sender.send(Update::Sizes(sizes.collect()));
            // Only what the view asks for is read or drawn: a long paper's later pages wait
            // until they're reached. The text layer is opened once, on the first page whose
            // words are wanted.
            let mut text: Option<Option<cellix_doc::pdf::TextReader>> = None;
            while let Ok(demand) = wanted.recv() {
                match demand {
                    Demand::Draw(index) => {
                        let Some(page) = document.render(index, pixels) else {
                            continue;
                        };
                        if sender.send(Update::Done(index, page)).is_err() {
                            return;
                        }
                    }
                    Demand::Text(index) => {
                        let reader = text.get_or_insert_with(|| document.text_reader());
                        let words = reader
                            .as_ref()
                            .map_or_else(Vec::new, |reader| reader.page(index));
                        if sender.send(Update::Words(index, words)).is_err() {
                            return;
                        }
                    }
                }
            }
        });
    }

    /// Reads the file's pages and words for a tier that draws no pixels, as the cell tier
    /// does: the page sizes and each page's words, off the input thread, and no page is
    /// rasterised at all.
    pub fn load_text(&mut self) {
        self.text_loaded = true;
        let (sender, updates) = crate::wake::channel();
        let (requests, wanted) = std::sync::mpsc::channel::<Demand>();
        let path = self.path.clone();
        self.updates = Some(updates);
        self.requests = Some(requests);
        self.asked = Vec::new();
        self.text_asked = Vec::new();
        self.error = None;
        self.seen = modified(&self.path);
        self.sync = Map::beside(&self.path);
        // A console can report a picture's dimensions, but it has no
        // text layer. Opening it as a PDF replaced the filename with
        // "Invalid" as soon as the background reader ran.
        if self.is_image() {
            self.requests = None;
            std::thread::spawn(move || {
                let update = match image_size(&path) {
                    Ok((w, h)) => Update::Sizes(vec![(w as f32, h as f32)]),
                    Err(error) => Update::Failed(error),
                };
                let _ = sender.send(update);
            });
            return;
        }
        std::thread::spawn(move || {
            let opened = crate::rendered::read_regular(&path, u64::MAX)
                .map_err(|e| e.to_string())
                .and_then(Document::open);
            let document = match opened {
                Ok(document) => document,
                Err(e) => {
                    let _ = sender.send(Update::Failed(e));
                    return;
                }
            };
            let sizes = (0..document.pages()).filter_map(|p| document.size(p));
            let _ = sender.send(Update::Sizes(sizes.collect()));
            // The pages are read as the reader reaches them, a page at a time.
            let mut text: Option<Option<cellix_doc::pdf::TextReader>> = None;
            while let Ok(demand) = wanted.recv() {
                if let Demand::Text(index) = demand {
                    let reader = text.get_or_insert_with(|| document.text_reader());
                    let words = reader
                        .as_ref()
                        .map_or_else(Vec::new, |reader| reader.page(index));
                    if sender.send(Update::Words(index, words)).is_err() {
                        return;
                    }
                }
            }
        });
    }

    /// Reloads if the file has changed, as a plot does while a run writes it.
    pub fn refresh(&mut self) {
        let (width, cell) = self.viewport();
        if width > 0 && modified(&self.path) != self.seen {
            // The words of a file that changed are read again as they're reached.
            self.clear_words();
            self.load(width, cell);
        }
    }

    /// Reloads if the pane has changed size.
    pub fn fit(&mut self, (width, height): (u16, u16), cell: (u32, u32)) {
        let (old_width, old_cell) = self.viewport();
        self.view
            .set_viewport(old_width, height.saturating_sub(1), old_cell);
        if (width, cell) != self.viewport() {
            self.load(width, cell);
        }
    }

    /// Takes in finished pages. Returns true if there's something new to show.
    pub fn poll(&mut self) -> bool {
        let Some(channel) = &self.updates else {
            return false;
        };
        // Taken off the channel before any of them is used, so a page or a word can settle
        // the anchors, which is a borrow of the whole view.
        let mut received = Vec::new();
        while let Ok(update) = channel.try_recv() {
            received.push(update);
        }
        if received.is_empty() {
            // Scrolls and turns make no news but bring pages into view: ask for them anyway.
            self.ask_visible();
            return false;
        }
        let mut changed = false;
        for update in received {
            changed = true;
            match update {
                Update::Sizes(sizes) => {
                    self.asked.resize(sizes.len(), false);
                    self.text_asked.resize(sizes.len(), false);
                    self.set_sizes(sizes);
                }
                Update::Failed(e) => self.error = Some(e),
                Update::Words(index, words) => self.set_words(index, words),
                Update::Done(index, page) => {
                    let bitmap = Bitmap {
                        id: self.generation << 16 | index as u64,
                        width: page.width,
                        height: page.height,
                        kind: Pixels::Rgba,
                        pixels: page.rgba.clone(),
                    };
                    self.set_bitmap(index, bitmap);
                }
            }
        }
        if changed {
            self.pan(0.0, 0.0);
        }
        self.reveal();
        self.ask_visible();
        changed
    }

    /// Asks the thread that reads the file: first for the words of the page in front, then
    /// for the pages in view, and then to draw those and one either side of them.
    fn ask_visible(&mut self) {
        let Some(requests) = self.requests.clone() else {
            return;
        };
        // Where pages are words, the page in front is the one to read.
        if self.viewport().0 == 0 {
            self.want_text(self.page.min(self.page_count().saturating_sub(1)));
            return;
        }
        let mut texts = Vec::new();
        let mut draws = Vec::new();
        for (index, in_view) in self.nearby() {
            if in_view && !self.text_ready(index) && self.text_asked.get(index) == Some(&false) {
                texts.push(index);
            }
            if self.bitmap(index).is_none() && self.asked.get(index) == Some(&false) {
                draws.push(index);
            }
        }
        for index in texts {
            if let Some(slot) = self.text_asked.get_mut(index) {
                *slot = true;
            }
            let _ = requests.send(Demand::Text(index));
        }
        for index in draws {
            if let Some(slot) = self.asked.get_mut(index) {
                *slot = true;
            }
            let _ = requests.send(Demand::Draw(index));
        }
    }

    #[cfg(test)]
    pub fn pages_ready(&self) -> usize {
        (0..self.page_count())
            .filter(|&p| self.bitmap(p).is_some())
            .count()
    }

    /// Whether a page has been drawn yet.
    #[cfg(test)]
    pub fn ready_page_for_test(&self, page: usize) -> bool {
        self.bitmap(page).is_some()
    }

    /// How many pages' text has been read.
    #[cfg(test)]
    pub fn read_pages_for_test(&self) -> usize {
        (0..self.page_count())
            .filter(|&p| self.text_ready(p))
            .count()
    }

    /// A page's words as read, for tests that aim at one.
    #[cfg(test)]
    pub fn words_for_test(&self, page: usize) -> &[Word] {
        self.words(page)
    }

    /// The same, for tests outside this module.
    #[cfg(test)]
    pub fn page_rect_for_test(&self, page: usize, area: Rect) -> Option<(f32, f32, f32, f32)> {
        self.page_rect(page, area)
    }

    /// The rendered page's pixels inside `bounds` (fractions of the page), as a PNG: the
    /// picture of a region, for an agent that reads pictures. None when the page isn't drawn
    /// or the box is too small.
    pub fn crop_png(&self, page: usize, bounds: [f32; 4]) -> Option<Vec<u8>> {
        let bitmap = self.bitmap(page)?;
        if !matches!(bitmap.kind, Pixels::Rgba) {
            return None;
        }
        crop_png(bitmap.width, bitmap.height, &bitmap.pixels, bounds)
    }

    /// Asks for a page's words now, where they haven't been read yet and aren't on their way.
    pub fn want_text(&mut self, page: usize) {
        if self.text_ready(page) || self.text_asked.get(page) != Some(&false) {
            return;
        }
        let Some(requests) = self.requests.clone() else {
            return;
        };
        if let Some(slot) = self.text_asked.get_mut(page) {
            *slot = true;
        }
        let _ = requests.send(Demand::Text(page));
    }

    /// Changes the size, and draws the pages again at it.
    pub fn zoom(&mut self, hit: Hit) {
        self.view.zoom(hit);
        let (width, cell) = self.viewport();
        self.load(width, cell);
    }

    /// The source line under a place on a page.
    pub fn source_at(&self, page: usize, x: f32, y: f32) -> Option<(PathBuf, usize)> {
        self.sync.as_ref()?.to_source(page, x, y)
    }

    /// Scrolls to where a source line landed. Returns false if it's not known.
    pub fn show_source(&mut self, file: &Path, line: usize) -> bool {
        let Some((page, y)) = self.sync.as_ref().and_then(|map| map.to_pdf(file, line)) else {
            return false;
        };
        self.show_point(page, y);
        true
    }
}

/// The part of a drawn page inside `bounds`, fractions of it, as a PNG.
pub(crate) fn crop_png(
    width: u32,
    height: u32,
    pixels: &[u8],
    bounds: [f32; 4],
) -> Option<Vec<u8>> {
    let clamp = |fraction: f32, most: u32| (fraction.clamp(0.0, 1.0) * most as f32).round() as u32;
    let left = clamp(bounds[0], width).min(width.saturating_sub(1));
    let top = clamp(bounds[1], height).min(height.saturating_sub(1));
    let right = clamp(bounds[2], width).max(left + 1).min(width);
    let bottom = clamp(bounds[3], height).max(top + 1).min(height);
    let (wide, high) = (right - left, bottom - top);
    if wide < 2 || high < 2 {
        return None;
    }
    let mut cut = Vec::with_capacity((wide * high * 4) as usize);
    for y in top..bottom {
        let start = ((y * width + left) * 4) as usize;
        let end = start + (wide * 4) as usize;
        cut.extend_from_slice(pixels.get(start..end)?);
    }
    let image = image::RgbaImage::from_raw(wide, high, cut)?;
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}
