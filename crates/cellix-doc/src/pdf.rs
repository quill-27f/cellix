//! A PDF's pages as pixels and words, from pure Rust, so a paper shows beside its source on
//! any host. The pixels come from hayro; the text layer, with where each word stands, from
//! pdf-extract, so a passage can be selected on a paper and a comment can say what it was
//! made on.
//!
//! Both libraries run inside `contained`: a PDF from another program can hold what a library
//! trips on, as a font's character table that ends early, and that page then shows as much
//! as can be read rather than stopping the reader.

use std::sync::{Arc, OnceLock};

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};
use pdf_extract::{MediaBox, OutputDev, OutputError, Transform};

use crate::contain::contained;

/// One page, as straight RGBA.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
}

/// One word of a page's text layer, and the box it stands in.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    /// Left, top, right and bottom in points from the page's top left.
    pub bounds: [f32; 4],
}

/// An open PDF. Its pages render on demand, and its words are read from the text layer.
pub struct Document {
    pdf: Pdf,
    /// The file's bytes, shared with the renderer, so the text layer can be read without
    /// reading the file again.
    data: Arc<Vec<u8>>,
}

impl Document {
    pub fn open(bytes: Vec<u8>) -> Result<Self, String> {
        let data = Arc::new(bytes);
        let pdf = contained(|| Pdf::new(data.clone()))
            .ok_or_else(|| "This PDF can't be read".to_string())?
            .map_err(|e| format!("{e:?}"))?;
        Ok(Self { pdf, data })
    }

    pub fn pages(&self) -> usize {
        self.pdf.pages().len()
    }

    /// A page as (width, height) in points.
    pub fn size(&self, page: usize) -> Option<(f32, f32)> {
        let (width, height) = self.pdf.pages().get(page)?.render_dimensions();
        Some((width, height))
    }

    /// Draws a page at `scale` pixels to the point, or smaller if that would pass `max_width`.
    pub fn render_at(&self, page: usize, scale: f32, max_width: u32) -> Option<Page> {
        let (width, _) = self.size(page)?;
        self.render(page, ((width * scale) as u32).clamp(1, max_width.max(1)))
    }

    /// Draws a page `width` pixels wide.
    pub fn render(&self, page: usize, width: u32) -> Option<Page> {
        let pages = self.pdf.pages();
        let page = pages.get(page)?;
        let (natural, _) = page.render_dimensions();
        let scale = width as f32 / natural.max(1.0);
        let pixmap = contained(|| {
            render(
                page,
                &RenderCache::new(),
                &InterpreterSettings::default(),
                &RenderSettings::default(),
                &PixmapSettings {
                    x_scale: scale,
                    y_scale: scale,
                    bg_color: WHITE,
                },
            )
        })?;
        let (width, height) = (pixmap.width() as u32, pixmap.height() as u32);
        // A white background leaves nothing see-through, so premultiplying changed nothing.
        let rgba = pixmap.data_as_u8_slice().to_vec();
        Some(Page {
            width,
            height,
            rgba: Arc::new(rgba),
        })
    }

    /// Each page's words, in reading order, with the boxes they stand in; a page with no
    /// text layer, as a scan is, has none. A document whose text can't be read has none
    /// either, and says so with the empty lists rather than failing the page's picture.
    pub fn text_layer(&self) -> Vec<Vec<Word>> {
        let Some(reader) = self.text_reader() else {
            return vec![Vec::new(); self.pages()];
        };
        (0..self.pages()).map(|page| reader.page(page)).collect()
    }
}

/// A document's text layer, opened once and read a page at a time: a long paper's words
/// are only parsed for the pages a reader reaches.
pub struct TextReader {
    document: pdf_extract::Document,
    /// The document with the character tables the reader trips on taken out, made the first
    /// time a page can't be read: None when there were none to take out.
    mended: OnceLock<Option<pdf_extract::Document>>,
    /// Encrypted text can't be read without its password, so every page comes back empty.
    encrypted: bool,
}

impl Document {
    /// Opens the text layer for reading page by page, once. None when the file's text
    /// can't be read at all.
    pub fn text_reader(&self) -> Option<TextReader> {
        let document = contained(|| pdf_extract::Document::load_mem(self.data.as_slice()))
            .and_then(Result::ok)?;
        let encrypted = document.is_encrypted();
        Some(TextReader {
            document,
            mended: OnceLock::new(),
            encrypted,
        })
    }
}

impl TextReader {
    /// A page's words, counting from zero; empty for a page with no text layer, as a scan's,
    /// and for one whose text the reader trips on, whose picture still shows. A font whose
    /// character table can't be read is read as though it had none, from its encoding, so
    /// its words are still there to select and comment on.
    pub fn page(&self, page: usize) -> Vec<Word> {
        if self.encrypted {
            return Vec::new();
        }
        let number = u32::try_from(page.saturating_add(1)).unwrap_or(u32::MAX);
        let read = |document: &pdf_extract::Document| {
            contained(|| {
                let mut reader = PageWords::default();
                if pdf_extract::output_doc_page(document, &mut reader, number).is_err() {
                    reader.flush();
                }
                reader.page
            })
        };
        read(&self.document)
            .or_else(|| {
                let mended = self.mended.get_or_init(|| mend(&self.document));
                mended.as_ref().and_then(read)
            })
            .unwrap_or_default()
    }
}

/// The document with each font's character table that the reader would trip on taken out,
/// or None when every table reads. Without one, a font's letters come from its encoding, as
/// for a font that never had a table.
fn mend(document: &pdf_extract::Document) -> Option<pdf_extract::Document> {
    use pdf_extract::{Object, ObjectId};
    use std::collections::BTreeSet;
    // A table's stream is always an object of its own, so a font names it by reference.
    fn tables(object: &Object, found: &mut BTreeSet<ObjectId>) {
        match object {
            Object::Dictionary(dict) => {
                for (key, value) in dict.iter() {
                    if key == b"ToUnicode"
                        && let Object::Reference(id) = value
                    {
                        found.insert(*id);
                    }
                    tables(value, found);
                }
            }
            Object::Stream(stream) => tables(&Object::Dictionary(stream.dict.clone()), found),
            Object::Array(items) => items.iter().for_each(|item| tables(item, found)),
            _ => {}
        }
    }
    fn unreadable(document: &pdf_extract::Document, id: ObjectId) -> bool {
        match document.get_object(id) {
            Ok(Object::Stream(stream)) => {
                let contents = stream
                    .decompressed_content()
                    .unwrap_or_else(|_| stream.content.clone());
                !readable_table(&contents)
            }
            _ => true,
        }
    }
    fn take_out(object: &mut Object, broken: &BTreeSet<ObjectId>) -> bool {
        match object {
            Object::Dictionary(dict) => {
                let bad = match dict.get(b"ToUnicode") {
                    Ok(Object::Reference(id)) => broken.contains(id),
                    // Only Identity-H is read by name; another stops the reader.
                    Ok(Object::Name(name)) => name.as_slice() != b"Identity-H",
                    Ok(_) => true,
                    Err(_) => false,
                };
                if bad {
                    dict.remove(b"ToUnicode");
                }
                let mut changed = bad;
                for (_, value) in dict.iter_mut() {
                    changed |= take_out(value, broken);
                }
                changed
            }
            Object::Array(items) => items
                .iter_mut()
                .fold(false, |changed, item| take_out(item, broken) | changed),
            _ => false,
        }
    }
    let mut found = BTreeSet::new();
    for object in document.objects.values() {
        tables(object, &mut found);
    }
    let broken: BTreeSet<ObjectId> = found
        .into_iter()
        .filter(|id| unreadable(document, *id))
        .collect();
    let mut mended = document.clone();
    let mut changed = false;
    for object in mended.objects.values_mut() {
        changed |= take_out(object, &broken);
    }
    changed.then_some(mended)
}

/// Whether the text layer's reader can take a font's character table: it parses, and every
/// letter it gives is whole UTF-16, as the reader insists.
fn readable_table(contents: &[u8]) -> bool {
    contained(|| {
        let Ok(map) = adobe_cmap_parser::get_unicode_map(contents) else {
            return false;
        };
        map.values().all(|bytes| {
            if bytes.len() % 2 != 0 {
                return false;
            }
            let units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&pair| u16::from_be_bytes(pair))
                .collect();
            matches!(units.as_slice(), [0xd800..=0xdfff]) || String::from_utf16(&units).is_ok()
        })
    })
    .unwrap_or(false)
}

/// A page's words as the text layer gives them: one letter at a time, with the box each
/// stands in, gathered into words at spaces and at the ends of what was shown.
#[derive(Default)]
struct PageWords {
    page: Vec<Word>,
    word: Option<Word>,
    /// Takes the page's own coordinates to the top left, as a page's text stands.
    flip: Transform,
}

impl PageWords {
    /// Ends the word being gathered, if one is.
    fn flush(&mut self) {
        if let Some(word) = self.word.take()
            && !word.text.is_empty()
        {
            self.page.push(word);
        }
    }
}

impl OutputDev for PageWords {
    fn begin_page(
        &mut self,
        _page_num: u32,
        media_box: &MediaBox,
        _art_box: Option<(f64, f64, f64, f64)>,
    ) -> Result<(), OutputError> {
        self.page.clear();
        self.word = None;
        self.flip = Transform::row_major(1., 0., 0., -1., 0., media_box.ury - media_box.lly);
        Ok(())
    }

    fn end_page(&mut self) -> Result<(), OutputError> {
        self.flush();
        Ok(())
    }

    fn output_character(
        &mut self,
        trm: &Transform,
        width: f64,
        _spacing: f64,
        font_size: f64,
        letter: &str,
    ) -> Result<(), OutputError> {
        if letter.is_empty() {
            return Ok(());
        }
        if letter == " " {
            self.flush();
            return Ok(());
        }
        let at = trm.post_transform(&self.flip);
        // The font's size on the page, as the text matrix scales it.
        let across = (font_size * trm.m11 + font_size * trm.m21).abs();
        let down = (font_size * trm.m12 + font_size * trm.m22).abs();
        let size = (across * down).sqrt();
        if !size.is_finite() || size <= 0.0 {
            return Ok(());
        }
        let left = at.m31 as f32;
        // The baseline, counted from the page's top.
        let baseline = at.m32 as f32;
        let height = size as f32;
        let step = (width * size) as f32;
        let box_of = |text: &str, from: f32| Word {
            text: text.to_string(),
            bounds: [
                from,
                baseline - height,
                from + step.max(height * 0.2),
                baseline,
            ],
        };
        match &mut self.word {
            Some(word) => {
                // The next letter stands where the one before ended, unless the text
                // matrix moved it somewhere else, as at the start of a column.
                let left_now = word.bounds[2];
                word.text.push_str(letter);
                word.bounds[2] = left_now + step.max(height * 0.2);
                word.bounds[1] = word.bounds[1].min(baseline - height);
                word.bounds[3] = word.bounds[3].max(baseline);
            }
            None => self.word = Some(box_of(letter, left)),
        }
        Ok(())
    }

    fn begin_word(&mut self) -> Result<(), OutputError> {
        self.flush();
        Ok(())
    }

    fn end_word(&mut self) -> Result<(), OutputError> {
        self.flush();
        Ok(())
    }

    fn end_line(&mut self) -> Result<(), OutputError> {
        self.flush();
        Ok(())
    }
}

/// A PDF whose pages say what's given, for tests: each page a list of (x, y, size, words)
/// from the page's top left, in points, set in Helvetica on a letter page. A page with no
/// words is a page with no text layer, as a scan's is.
#[cfg(any(test, feature = "fixtures"))]
pub fn text_pages(pages: &[Vec<(f32, f32, f32, &str)>]) -> Vec<u8> {
    assemble(&page_streams(pages))
}

/// A PDF of pages that are only a picture, as a scan is: a grey sheet with ruled lines and
/// no text layer at all.
#[cfg(any(test, feature = "fixtures"))]
pub fn scan_pages(count: usize) -> Vec<u8> {
    let sheet = "0.82 0.82 0.80 rg 24 24 564 744 re f\n\
                 0.55 0.55 0.53 rg 48 700 516 3 re f\n\
                 0.55 0.55 0.53 rg 48 120 516 3 re f\n";
    let streams = vec![sheet.as_bytes().to_vec(); count];
    assemble(&streams)
}

/// A PDF of letter pages whose contents are the streams given, one stream a page, with
/// Helvetica as `/F1` for those that set text.
#[cfg(any(test, feature = "fixtures"))]
fn assemble(streams: &[Vec<u8>]) -> Vec<u8> {
    assemble_with(streams, "", &[])
}

/// A PDF whose text is set in a font whose character table, which maps its codes to letters,
/// ends in the middle of a range, as some programs write it: the text layer's reader
/// indexes past the table's end on it. Each page says what's given, as `text_pages` does.
#[cfg(any(test, feature = "fixtures"))]
pub fn broken_font_pages(pages: &[Vec<(f32, f32, f32, &str)>]) -> Vec<u8> {
    let streams = page_streams(pages);
    let table = "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
                 1 begincodespacerange <00> <FF> endcodespacerange\n\
                 1 beginbfrange <41> <5A>";
    let table_object = 4 + 2 * streams.len();
    assemble_with(
        &streams,
        &format!(" /ToUnicode {table_object} 0 R"),
        &[format!(
            "<< /Length {} >>\nstream\n{table}\nendstream",
            table.len()
        )],
    )
}

/// Each page's content stream, for `text_pages`'s lists.
#[cfg(any(test, feature = "fixtures"))]
fn page_streams(pages: &[Vec<(f32, f32, f32, &str)>]) -> Vec<Vec<u8>> {
    pages
        .iter()
        .map(|page| {
            page.iter()
                .fold(String::new(), |mut out, (x, y, size, words)| {
                    let escaped = words
                        .replace('\\', "\\\\")
                        .replace('(', "\\(")
                        .replace(')', "\\)");
                    out.push_str(&format!(
                        "BT /F1 {size} Tf {x} {} Td ({escaped}) Tj ET\n",
                        792.0 - y
                    ));
                    out
                })
                .into_bytes()
        })
        .collect()
}

/// `assemble`, with more of the font's dictionary and objects written after the pages.
#[cfg(any(test, feature = "fixtures"))]
fn assemble_with(streams: &[Vec<u8>], font: &str, extra: &[String]) -> Vec<u8> {
    const WIDTH: f32 = 612.0;
    const HEIGHT: f32 = 792.0;
    let mut kids = String::new();
    for index in 0..streams.len() {
        kids.push_str(&format!("{} 0 R ", 4 + 2 * index));
    }
    // Written in object order, so the table's `n`th entry is object `n`.
    let mut bodies: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", streams.len()),
        format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding{font} >>"
        ),
    ];
    for (index, stream) in streams.iter().enumerate() {
        bodies.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {WIDTH} {HEIGHT}] \
             /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>",
            5 + 2 * index
        ));
        bodies.push(format!(
            "<< /Length {} >>\nstream\n{}\nendstream",
            stream.len(),
            std::str::from_utf8(stream).unwrap_or_default()
        ));
    }
    bodies.extend(extra.iter().cloned());
    let mut pdf = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (index, body) in bodies.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.push_str(&format!("{} 0 obj\n{body}\nendobj\n", index + 1));
    }
    let table = pdf.len();
    let count = offsets.len() + 1;
    pdf.push_str(&format!("xref\n0 {count}\n0000000000 65535 f \n"));
    for offset in &offsets {
        pdf.push_str(&format!("{offset:010} 00000 n \n"));
    }
    pdf.push_str(&format!(
        "trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n"
    ));
    pdf.into_bytes()
}

/// The smallest PDF that shows something, for tests.
#[cfg(any(test, feature = "fixtures"))]
pub fn sample() -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Contents 4 0 R >>",
    ];
    let stream = "0 0 1 rg 20 20 100 100 re f";
    let mut pdf = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.push_str(&format!("{} 0 obj\n{object}\nendobj\n", index + 1));
    }
    offsets.push(pdf.len());
    pdf.push_str(&format!(
        "4 0 obj\n<< /Length {} >>\nstream\n{stream}\nendstream\nendobj\n",
        stream.len()
    ));
    let table = pdf.len();
    pdf.push_str("xref\n0 5\n0000000000 65535 f \n");
    for offset in &offsets {
        pdf.push_str(&format!("{offset:010} 00000 n \n"));
    }
    pdf.push_str(&format!(
        "trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n"
    ));
    pdf.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_comes_out_as_pixels() {
        let document = Document::open(sample()).unwrap();
        assert_eq!(document.pages(), 1);
        assert_eq!(document.size(0), Some((200.0, 300.0)));
        let page = document.render(0, 400).unwrap();
        assert_eq!((page.width, page.height), (400, 600));
        assert_eq!(page.rgba.len(), 400 * 600 * 4);
        let at = |x: usize, y: usize| {
            let i = (y * 400 + x) * 4;
            (page.rgba[i], page.rgba[i + 1], page.rgba[i + 2])
        };
        assert_eq!(at(10, 10), (255, 255, 255), "paper");
        assert_eq!(
            at(100, 500),
            (0, 0, 255),
            "and the square on it, at the bottom"
        );
    }

    #[test]
    fn nonsense_is_an_error() {
        assert!(Document::open(b"not a pdf".to_vec()).is_err());
    }

    /// A page's text layer comes back as words with the boxes they stand in, from the page's
    /// top left, and a page that is only a picture has none.
    #[test]
    fn the_text_layer_gives_words_with_their_boxes_and_a_scan_has_none() {
        let bytes = text_pages(&[
            vec![
                (40.0, 72.0, 12.0, "The study sampled 24 plots."),
                (320.0, 72.0, 12.0, "Samples were frozen."),
                (40.0, 96.0, 12.0, "A second line."),
            ],
            vec![],
        ]);
        let document = Document::open(bytes).unwrap();
        let pages = document.text_layer();
        assert_eq!(pages.len(), 2);
        let words: Vec<&str> = pages[0].iter().map(|word| word.text.as_str()).collect();
        assert_eq!(
            words,
            [
                "The", "study", "sampled", "24", "plots.", "Samples", "were", "frozen.", "A",
                "second", "line."
            ]
        );
        let word = |text: &str| {
            pages[0]
                .iter()
                .find(|word| word.text == text)
                .unwrap_or_else(|| panic!("{text}"))
        };
        // On its line, above the baseline the top left counts to, and in its column.
        let study = word("study");
        assert!((study.bounds[1] - 60.0).abs() < 2.0, "{study:?}");
        assert!((study.bounds[3] - 72.0).abs() < 2.0, "{study:?}");
        assert!(
            study.bounds[0] > 40.0 && study.bounds[2] < 300.0,
            "{study:?}"
        );
        let frozen = word("frozen.");
        assert!(frozen.bounds[0] > 320.0, "the second column: {frozen:?}");
        let second = word("second");
        assert!((second.bounds[1] - 84.0).abs() < 2.0, "{second:?}");
        // A page that is only a picture has no text to place, as a scan has none.
        assert!(pages[1].is_empty());
    }

    /// The text layer can be read a page at a time, as a long paper needs: the page asked
    /// for comes back, and a scan's page is empty while its neighbour's words are there.
    #[test]
    fn the_text_layer_reads_one_page_at_a_time() {
        let bytes = text_pages(&[
            vec![(40.0, 72.0, 12.0, "The first page.")],
            vec![],
            vec![(40.0, 72.0, 12.0, "The third page.")],
        ]);
        // A scan's page in the middle, to tell an empty page from an unread one.
        let document = Document::open(bytes).unwrap();
        let reader = document.text_reader().expect("the text layer opens");
        let first: Vec<String> = reader.page(0).into_iter().map(|word| word.text).collect();
        assert_eq!(first, ["The", "first", "page."]);
        assert!(reader.page(1).is_empty(), "a page that is only a picture");
        let third: Vec<String> = reader.page(2).into_iter().map(|word| word.text).collect();
        assert_eq!(third, ["The", "third", "page."]);
        assert_eq!(document.text_layer().len(), 3);
    }

    /// A font whose character table ends early panicked the text layer's reader, on the
    /// worker that also draws the pages: the page stayed blank and the library's message was
    /// printed over the screen. Contained, the page drew but had no words, so nothing on it
    /// could be selected, commented on or asked about. Now the table is set aside and the
    /// words read from the font's encoding, and the page still draws.
    #[test]
    fn a_font_table_the_reader_trips_on_still_gives_the_pages_words() {
        let bytes = broken_font_pages(&[vec![(40.0, 72.0, 12.0, "ABC methods")]]);
        // The library itself still trips on it, so this test proves the guard, not a fix
        // upstream that took the panic away.
        let raw = std::panic::catch_unwind(|| {
            let document = pdf_extract::Document::load_mem(&bytes).unwrap();
            let mut reader = PageWords::default();
            let _ = pdf_extract::output_doc_page(&document, &mut reader, 1);
        });
        assert!(raw.is_err(), "the fixture no longer trips the reader");
        let document = Document::open(bytes).unwrap();
        let reader = document.text_reader().expect("the file itself opens");
        let words = |page: Vec<Word>| page.into_iter().map(|w| w.text).collect::<Vec<_>>();
        assert_eq!(words(reader.page(0)), ["ABC", "methods"]);
        assert_eq!(words(document.text_layer().remove(0)), ["ABC", "methods"]);
        assert!(document.render(0, 200).is_some(), "the page is still drawn");
        // A table that reads is kept: nothing is set aside on a sound paper.
        let sound = text_pages(&[vec![(40.0, 72.0, 12.0, "ABC methods")]]);
        let sound = Document::open(sound).unwrap().text_reader().unwrap();
        assert!(mend(&sound.document).is_none());
    }

    /// A scan is drawn as a picture and says nothing: no words at all, on any page.
    #[test]
    fn a_scanned_page_is_a_picture_with_no_words() {
        let document = Document::open(scan_pages(2)).unwrap();
        assert_eq!(document.pages(), 2);
        let pages = document.text_layer();
        assert_eq!(pages.len(), 2);
        assert!(pages.iter().all(Vec::is_empty), "{pages:?}");
        assert!(document.render(0, 200).is_some());
    }
}
