use std::collections::HashMap;
use std::rc::Rc;

use compact_str::CompactString;
use cosmic_text::{
    Attrs, Buffer, Color, Fallback, Family, FontSystem, Metrics, PlatformFallback, Shaping,
    Style as FontStyle, SwashCache, Weight, fontdb,
};
use unicode_script::Script;
use unicode_width::UnicodeWidthStr;

use crate::grid::{Grid, Rgb};
use crate::icon::{Icon, Piece, inked};
use crate::measure::{Font, attrs, emoji_letter, runs};
use crate::paint::{
    BOTTOM_LEFT, BOTTOM_RIGHT, Bitmap, Bounds, Paint, Pixels, TOP_LEFT, TOP_RIGHT, UNIT,
};

/// A tightly packed RGB image, matching the Kitty protocol's `f=24`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
}

/// Turns one row of a grid into an image.
pub trait Rasterizer {
    fn row(&mut self, grid: &Grid, y: u16) -> Image;
}

#[derive(Clone, Hash, PartialEq, Eq)]
struct GlyphKey {
    symbol: CompactString,
    bold: bool,
    italic: bool,
}

/// Coverage of one glyph: pixel offsets from the cell's corner, with alpha.
type Mask = Rc<Vec<(u16, u16, u8)>>;
/// A colour glyph: pixel offsets, colours and alpha.
type Painted = Rc<Vec<(u16, u16, Rgb, u8)>>;

#[derive(Clone, Hash, PartialEq, Eq)]
struct TextKey {
    text: String,
    font: Font,
    padding: usize,
}

/// A line of interface text, drawn once and blended wherever it's used.
struct TextMask {
    padding: usize,
    width: usize,
    height: usize,
    alpha: Vec<u8>,
    /// The colour of each pixel that has one of its own, as an emoji's do, where the line
    /// holds any. The rest take the text's.
    own: Option<Vec<Option<Rgb>>>,
    /// The first and last of its rows with ink in them, a capital's or a tall letter's top to
    /// a tail's foot, or the baseline where it has none. None for a line with no ink at all.
    ink: Option<(usize, usize)>,
}

/// How much of a pixel a letter covers before the pixel counts as its ink: a third. The faint
/// edge of a curve doesn't move where words stand by a whole pixel.
const INK: u8 = 85;

/// What a button's words are stood by in its middle, whatever letters they have: a capital's
/// height in their font, its top to the baseline, so tails hang under it as in any interface.
/// Each by its own ink, a row of buttons had as many baselines and "Dismiss" stood 4 px under
/// its button's top and 10 over its foot; by a capital's top to a tail's foot, every label
/// without tails stood 2 to 3 px high (the release review of next, 2026-11-20).
const SPAN: &str = "H";

/// The font size relative to a program icon's full square, before the interface size is applied.
const MONOGRAM_SIZE: i32 = 80;

/// The first and last rows of a `width`-wide picture whose `alpha` reaches `INK` anywhere.
fn ink_rows(alpha: &[u8], width: usize) -> Option<(usize, usize)> {
    let mut rows = alpha
        .chunks(width.max(1))
        .enumerate()
        .filter(|(_, row)| row.iter().any(|a| *a >= INK))
        .map(|(y, _)| y);
    let first = rows.next()?;
    Some((first, rows.next_back().unwrap_or(first)))
}

/// The left and right edges of the ink in the already measured rows of a glyph.
fn ink_columns(mask: &TextMask, first: usize, last: usize) -> (usize, usize) {
    let (mut left, mut right) = (mask.width, 0);
    for row in mask.alpha[first * mask.width..(last + 1) * mask.width].chunks_exact(mask.width) {
        if let Some(first) = row.iter().position(|a| *a >= INK) {
            left = left.min(first);
            right = right.max(row.iter().rposition(|a| *a >= INK).unwrap_or(first));
        }
    }
    (left, right)
}

/// Fonts that hold Chinese and Japanese. The usual choices can be on-demand downloads a
/// machine doesn't have, and a missing one leaves the text blank.
const CJK_FONTS: [&str; 9] = [
    "PingFang SC",
    "Hiragino Sans",
    "Hiragino Sans GB",
    "Songti SC",
    "Heiti SC",
    "Arial Unicode MS",
    "Noto Sans CJK SC",
    "Noto Sans CJK JP",
    "WenQuanYi Micro Hei",
];

/// The platform's fallback, with a longer list for the scripts it runs out of.
struct WiderFallback(PlatformFallback);

impl Fallback for WiderFallback {
    fn common_fallback(&self) -> &[&'static str] {
        self.0.common_fallback()
    }

    fn forbidden_fallback(&self) -> &[&'static str] {
        self.0.forbidden_fallback()
    }

    fn script_fallback(&self, script: Script, locale: &str) -> &[&'static str] {
        match script {
            Script::Han | Script::Hiragana | Script::Katakana => &CJK_FONTS,
            other => self.0.script_fallback(other, locale),
        }
    }
}

/// Keep the bundled faces ahead of other fallbacks, including for private-use
/// icons. The same chosen family is used when measuring on the server.
fn drawing_fonts(family: &str) -> FontSystem {
    let mut db = crate::typeface::bundled().clone();
    for face in crate::typeface::installed().faces() {
        db.push_face_info(face.clone());
    }
    db.load_font_source(fontdb::Source::Binary(std::sync::Arc::new(EMOJI)));
    db.set_monospace_family(crate::typeface::resolve(family));
    let mut fonts = FontSystem::new_with_locale_and_db_and_fallback(
        "en-US".to_string(),
        db,
        WiderFallback(PlatformFallback),
    );
    if EMOJI_FONT.get().is_none() {
        let found = find_emoji_font(&mut fonts);
        EMOJI_FONT.get_or_init(|| found);
    }
    fonts
}

/// The font emoji are drawn in, as its family and where it's read from. Found once: finding
/// it means looking at every font there is, which the rasterizer does as it starts.
static EMOJI_FONT: std::sync::OnceLock<Option<(String, fontdb::Source)>> =
    std::sync::OnceLock::new();

/// The machine's own emoji fonts, in the order they're reached for, so emoji look here as
/// they do in its other programs.
const SYSTEM_EMOJI: [&str; 3] = ["Apple Color Emoji", "Noto Color Emoji", "Segoe UI Emoji"];
/// What the emoji font in the binary calls itself: Twemoji, as Mozilla builds it.
const BUILT_IN_EMOJI: &str = "Twemoji Mozilla";

/// A line of emoji set in one family, when every one of them came from it and not from a
/// font the search fell back to.
fn set_in(fonts: &mut FontSystem, family: &str, emoji: &str) -> Option<Buffer> {
    let mut buffer = Buffer::new(fonts, Metrics::new(32.0, 40.0));
    buffer.set_size(None, Some(40.0));
    let attrs = Attrs::new().family(Family::Name(family));
    let rich = std::iter::once((emoji, attrs.clone()));
    buffer.set_rich_text(rich, &attrs, Shaping::Advanced, None);
    buffer.shape_until_scroll(fonts, false);
    let from_it = |glyph: &cosmic_text::LayoutGlyph| {
        let face = fonts.db().face(glyph.font_id);
        glyph.glyph_id != 0
            && face.is_some_and(|face| face.families.iter().any(|(name, _)| name == family))
    };
    let glyphs: Vec<&cosmic_text::LayoutGlyph> = buffer
        .layout_runs()
        .flat_map(|run| run.glyphs.iter())
        .collect();
    let whole = !glyphs.is_empty() && glyphs.into_iter().all(from_it);
    whole.then_some(buffer)
}

/// Whether the emoji font in the binary holds an emoji, whole: one it only has the parts of
/// would be drawn as those, side by side. This is what a machine with no emoji font of its
/// own can show, so it's what's worth offering.
pub fn built_in_emoji_holds(emoji: &str) -> bool {
    thread_local! {
        static FONTS: std::cell::RefCell<FontSystem> = std::cell::RefCell::new({
            let mut db = fontdb::Database::new();
            db.load_font_data(EMOJI.to_vec());
            FontSystem::new_with_locale_and_db("en-US".to_string(), db)
        });
    }
    FONTS.with(|fonts| {
        let set = set_in(&mut fonts.borrow_mut(), BUILT_IN_EMOJI, emoji);
        set.is_some_and(|buffer| {
            let glyphs = buffer.layout_runs().flat_map(|run| run.glyphs.iter());
            glyphs.filter(|glyph| glyph.w > 0.0).count() == 1
        })
    })
}

/// Whether a family's emoji come out in colour here. A font in a format the rasterizer
/// can't read, as a newer Noto Color Emoji is, draws nothing or a plain shape.
fn draws_colour(fonts: &mut FontSystem, family: &str) -> bool {
    let Some(mut buffer) = set_in(fonts, family, "👍") else {
        return false;
    };
    let mut coloured = false;
    let mut swash = SwashCache::new();
    let white = Color::rgb(255, 255, 255);
    buffer.draw(fonts, &mut swash, white, |_, _, _, _, color| {
        coloured |= color.a() > 0 && (color.r(), color.g(), color.b()) != (255, 255, 255);
    });
    coloured
}

/// The machine's own emoji font where it has one this can draw, and the one in the binary
/// where it doesn't: a server reached over SSH rarely has any.
fn find_emoji_font(fonts: &mut FontSystem) -> Option<(String, fontdb::Source)> {
    // `CELLIX_EMOJI=built-in` keeps to the one in the binary, for the same emoji on every
    // machine.
    let built_in_only = std::env::var("CELLIX_EMOJI").is_ok_and(|choice| choice == "built-in");
    let own = SYSTEM_EMOJI.iter().copied().filter(|_| !built_in_only);
    for family in own.chain([BUILT_IN_EMOJI]) {
        let source = fonts
            .db()
            .faces()
            .find(|face| face.families.iter().any(|(name, _)| name == family))
            .map(|face| face.source.clone());
        if let Some(source) = source
            && draws_colour(fonts, family)
        {
            return Some((family.to_string(), source));
        }
    }
    None
}

/// The font emoji are drawn in. Whatever measures text sets its emoji in the same one, or a
/// caret after an emoji stands in the wrong place.
pub(crate) fn emoji_font() -> Option<&'static (String, fontdb::Source)> {
    if EMOJI_FONT.get().is_none() {
        drop(drawing_fonts(crate::typeface::DEFAULT_FAMILY));
    }
    EMOJI_FONT.get().and_then(Option::as_ref)
}

/// How dark a floating panel's shadow is at its edge, out of 255.
const DARK_SHADOW: f32 = 110.0;
const LIGHT_SHADOW: f32 = 38.0;
/// A 13 pt Inter body on an 18.5 pt reference line. The same ratio governs
/// text shaping, painting and the size cap for JetBrains Mono in PTYs and files.
/// A taller row adds vertical padding without enlarging its type.
pub const INTERFACE_SIZE: f32 = 0.70;
/// Cached text lines before the cache is dropped, so a long session can't grow it forever.
const MAX_TEXT_MASKS: usize = 4096;

pub(crate) const INTER: &[u8] = include_bytes!("../fonts/InterVariable.ttf");
pub(crate) const INTER_ITALIC: &[u8] = include_bytes!("../fonts/InterVariable-Italic.ttf");
/// Twemoji, for emoji on a machine with no emoji font of its own.
pub(crate) const EMOJI: &[u8] = include_bytes!("../fonts/TwemojiMozilla.ttf");

/// The pixel size painted text is drawn at, for a row height and font.
pub(crate) fn text_pixels(row_height: usize, font: Font) -> f32 {
    row_height as f32 * INTERFACE_SIZE * font.size as f32 / 100.0
}

/// Where something `h` paint units tall at `y` stands in rows `row` pixels tall whose words
/// are set for a line of `line` pixels, as a top and a height in pixels. Anything shorter
/// than a row keeps the height it has on that line, in the middle of where it stood: a
/// mark, a badge, a rule. What all but fills its row on that line is a control with a row to
/// itself, a button, a text box, the band behind a picked row, a tip. On a taller row
/// those are one height, `CONTROL` of the row, about 20 pt where a row is 26: the air goes
/// round them and inside them both. A chip, which holds words and is a little shorter than
/// a control, is `CHIP` of a taller row, so its words stand in its middle with room under
/// their tails: on the line it's too short for that, and its words are raised in it.
pub fn stood(y: i32, h: i32, row: f32, line: f32) -> (f32, f32) {
    let (top, tall) = (y as f32 * row / UNIT as f32, h as f32 * row / UNIT as f32);
    if h < UNIT && line < row {
        let kept = h as f32 * line / UNIT as f32;
        let share = h as f32 / UNIT as f32;
        let own = if share >= FILLS {
            kept.max(row * CONTROL).min(tall)
        } else if share >= HOLDS {
            kept.max(row * CHIP).min(tall)
        } else {
            kept
        };
        (top + (tall - own) / 2.0, own)
    } else {
        (top, tall)
    }
}

/// Where a button on a row's wash stands, as a top and a height in pixels: at the height it
/// has on the terminal's line, in the middle of where it stood. `stood` grows a button to a
/// control's height on a taller row, which is the height of the wash behind a pointed row,
/// so a button on one was exactly as tall as the wash. Kept at the line's height, a button
/// of 32 px on a wash of 39 has the wash 4 px over it and under it.
pub fn inset(y: i32, h: i32, row: f32, line: f32) -> (f32, f32) {
    let (top, tall) = (y as f32 * row / UNIT as f32, h as f32 * row / UNIT as f32);
    let kept = (h as f32 * line / UNIT as f32).min(tall);
    (top + (tall - kept) / 2.0, kept)
}

/// How much of the terminal's line something takes before it counts as a control with the
/// row to itself, and how much of a taller row such a control is.
const FILLS: f32 = 0.8;
const CONTROL: f32 = 0.78;
/// The same for a chip that holds words: the design's 20 px in a row of 28.
const HOLDS: f32 = 0.7;
const CHIP: f32 = 0.714;

/// CPU rendering. Glyphs are rasterized once and blended into their cells, so text stays
/// locked to the grid and a row costs little more than a copy.
pub struct SoftwareRasterizer {
    fonts: FontSystem,
    /// The font emoji are drawn in, where the machine has one.
    emoji: Option<String>,
    swash: SwashCache,
    metrics: Metrics,
    cell: (usize, usize),
    /// The row height that words, icons and controls take their size from. It's the row's
    /// own, unless Cellix lays out rows taller than the terminal's line: then it's that line.
    type_row: usize,
    masks: HashMap<GlyphKey, Mask>,
    icons: IconMasks,
    /// Glyphs with colours of their own, such as emoji, as pixels with those colours.
    painted: HashMap<GlyphKey, Painted>,
    text: HashMap<TextKey, Rc<TextMask>>,
}

impl SoftwareRasterizer {
    /// The fonts ship in the binary, because pixels are drawn on the remote host over SSH
    /// and servers rarely have any. Returns None only when the cell size is unknown.
    pub fn new(cell_width: usize, cell_height: usize) -> Option<Self> {
        Self::for_family(cell_width, cell_height, crate::typeface::DEFAULT_FAMILY)
    }

    pub fn for_family(cell_width: usize, cell_height: usize, family: &str) -> Option<Self> {
        if cell_width == 0 || cell_height == 0 {
            return None;
        }
        let mut fonts = drawing_fonts(family);
        let metrics = fit_font(&mut fonts, cell_width, cell_height)?;
        let emoji = emoji_font().map(|(family, _)| family.clone());
        Some(Self {
            fonts,
            emoji,
            swash: SwashCache::new(),
            metrics,
            cell: (cell_width, cell_height),
            type_row: cell_height,
            masks: HashMap::new(),
            icons: IconMasks::default(),
            painted: HashMap::new(),
            text: HashMap::new(),
        })
    }

    /// Takes the size of words, icons and controls from a row of `rows` pixels instead of
    /// this one's own height. Where Cellix lays out rows taller than the terminal's line,
    /// what stands in a row stays the size it is and the row gives it air.
    pub fn with_type_row(mut self, rows: usize) -> Self {
        self.type_row = rows.clamp(1, self.cell.1);
        self
    }

    /// Where something `h` tall at `y` stands, as a top and a height in pixels. Anything
    /// shorter than a row is a control or a mark: it keeps the height it has on the
    /// terminal's own line, in the middle of where it stood.
    fn stand(&self, y: i32, h: i32) -> (f32, f32) {
        stood(y, h, self.cell.1 as f32, self.type_row as f32)
    }

    fn mask(&mut self, key: &GlyphKey) -> Mask {
        if let Some(mask) = self.masks.get(key) {
            return mask.clone();
        }
        let (width, height) = (self.cell.0 * 2, self.cell.1);
        // Code and PTY text share the UI's em, limited by column width. Box
        // drawing needs its full advance so adjacent edges still meet.
        let mut metrics = self.metrics;
        if !boxes(&key.symbol) {
            metrics.font_size = metrics
                .font_size
                .min(text_pixels(self.type_row, Font::default()));
        }
        let mut buffer = Buffer::new(&mut self.fonts, metrics);
        buffer.set_size(Some(width as f32 * 2.0), Some(height as f32));
        // Asked for a monospaced Han glyph, the search stops at a font that only has blanks.
        // A wide glyph fills its two cells whatever font it's from.
        // And an emoji is drawn in the emoji font: a text font may hold a plain form of it.
        let emoji = self.emoji.clone().filter(|_| emoji_letter(&key.symbol));
        let family = if let Some(emoji) = &emoji {
            Family::Name(emoji)
        } else if UnicodeWidthStr::width(key.symbol.as_str()) > 1 {
            Family::SansSerif
        } else {
            Family::Monospace
        };
        let mut attrs = Attrs::new().family(family);
        if key.bold {
            attrs = attrs.weight(Weight::BOLD);
        }
        if key.italic {
            attrs = attrs.style(FontStyle::Italic);
        }
        let rich = std::iter::once((key.symbol.as_str(), attrs.clone()));
        buffer.set_rich_text(rich, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.fonts, false);
        let mut pixels = Vec::new();
        let mut coloured = Vec::new();
        let white = Color::rgb(255, 255, 255);
        buffer.draw(
            &mut self.fonts,
            &mut self.swash,
            white,
            |x, y, w, h, color| {
                if color.a() == 0 {
                    return;
                }
                for py in y..y + h as i32 {
                    for px in x..x + w as i32 {
                        if px >= 0 && py >= 0 && (px as usize) < width && (py as usize) < height {
                            pixels.push((px as u16, py as u16, color.a()));
                            let rgb = Rgb(color.r(), color.g(), color.b());
                            coloured.push((px as u16, py as u16, rgb, color.a()));
                        }
                    }
                }
            },
        );
        // A terminal's box-drawing is made to meet the next line's. On a taller row it's
        // drawn to the row's whole height, or the sides of a box would stop short of each other.
        if self.type_row < height && boxes(&key.symbol) {
            pixels = stretched(&pixels, self.type_row, height);
            coloured.clear();
        }
        // Text comes out white, ready to take any colour. Anything else is the glyph's own.
        if coloured
            .iter()
            .any(|(_, _, rgb, _)| *rgb != Rgb(255, 255, 255))
        {
            self.painted.insert(key.clone(), Rc::new(coloured));
        }
        let mask = Rc::new(pixels);
        self.masks.insert(key.clone(), mask.clone());
        mask
    }

    /// A line of painted text, tall enough for its size.
    fn text_mask(&mut self, text: &str, font: Font) -> Rc<TextMask> {
        // A patched terminal icon can have ink on either side of its
        // advance. Keep that ink without moving the next column or row.
        let private = |c: char| matches!(c, '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..='\u{ffffd}' | '\u{100000}'..='\u{10fffd}');
        let extra = font.mono && (text.starts_with(private) || text.ends_with(private));
        self.text_mask_with_padding(text, font, if extra { self.cell.0 } else { 0 })
    }

    /// Let an initial's overhang extend beyond the font's advance so its full ink can be measured.
    fn text_mask_with_padding(&mut self, text: &str, font: Font, padding: usize) -> Rc<TextMask> {
        let key = TextKey {
            text: text.to_string(),
            font,
            padding,
        };
        if let Some(mask) = self.text.get(&key) {
            return mask.clone();
        }
        if self.text.len() >= MAX_TEXT_MASKS {
            self.text.clear();
        }
        let px = text_pixels(self.type_row, font);
        let height = self.cell.1.max((px * 1.45).ceil() as usize);
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(px, height as f32));
        buffer.set_size(None, Some(height as f32));
        let emoji = self.emoji.clone();
        let rich = runs(text, font, emoji.as_deref());
        buffer.set_rich_text(rich, &attrs(font), Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.fonts, false);
        let width = buffer
            .layout_runs()
            .next()
            .map_or(0.0, |run| run.line_w)
            .ceil() as usize
            + 2
            + 2 * padding;
        let mut alpha = vec![0; width * height];
        // Text comes out in the colour it's asked for, and an emoji in its own. Drawn in
        // white, anything that isn't white is an emoji's.
        let white = Rgb(255, 255, 255);
        let mut drawn = vec![white; width * height];
        let mut tinted = false;
        buffer.draw(
            &mut self.fonts,
            &mut self.swash,
            Color::rgb(255, 255, 255),
            |x, y, w, h, color| {
                let rgb = Rgb(color.r(), color.g(), color.b());
                tinted |= color.a() > 0 && rgb != white;
                for at in spots((width, height), (x + padding as i32, y), (w, h)) {
                    if color.a() >= alpha[at] {
                        drawn[at] = rgb;
                    }
                    alpha[at] = alpha[at].max(color.a());
                }
            },
        );
        // An emoji has white of its own too, which drawn in white can't be told from text.
        // Drawn again in black, what turned black is text and what stayed is the emoji's.
        let own = tinted.then(|| {
            let black = Rgb(0, 0, 0);
            let mut own = vec![None; width * height];
            buffer.draw(
                &mut self.fonts,
                &mut self.swash,
                Color::rgb(0, 0, 0),
                |x, y, w, h, color| {
                    let rgb = Rgb(color.r(), color.g(), color.b());
                    for at in spots((width, height), (x + padding as i32, y), (w, h)) {
                        if color.a() > 0 && (rgb != black || drawn[at] != white) {
                            own[at] = Some(drawn[at]);
                        }
                    }
                },
            );
            own
        });
        let ink = ink_rows(&alpha, width);
        let mask = Rc::new(TextMask {
            padding,
            width,
            height,
            alpha,
            own,
            ink,
        });
        self.text.insert(key, mask.clone());
        mask
    }

    fn draw_paint(&mut self, target: &mut Target, paint: &Paint) {
        let (cw, ch) = (self.cell.0 as f32, self.cell.1 as f32);
        // What sizes are taken from: the row's own height, or the terminal's line under a
        // taller row.
        let th = self.type_row as f32;
        let scale = |v: i32, cell: f32| v as f32 * cell / UNIT as f32;
        let square = |bounds: &Bounds| {
            let side = scale(bounds.h, th);
            let left = scale(bounds.x, cw);
            let top = scale(bounds.y, ch) + (scale(bounds.h, ch) - side) / 2.0;
            (left, top, side)
        };
        match paint {
            Paint::Panel {
                bounds,
                radius,
                fill,
                border,
                shadow,
                dashed,
                inset: on_a_wash,
            } => {
                let (y, h) = match (*on_a_wash, *shadow) {
                    // A floating panel held to its bounds (`Grid::exact_popup`).
                    (true, true) => (scale(bounds.y, ch), scale(bounds.h, ch)),
                    (true, false) => inset(bounds.y, bounds.h, ch, th),
                    _ => self.stand(bounds.y, bounds.h),
                };
                let mut shape = Shape {
                    x: scale(bounds.x, cw),
                    y,
                    w: scale(bounds.w, cw),
                    h,
                    radius: *radius as f32 * th / 100.0,
                };
                // A panel with a line round it stands on whole pixels, so the line is one
                // pixel of its own colour on every side. Between pixels it was two rows at
                // half strength on one side and one at full on the other.
                if border.is_some() {
                    let right = (shape.x + shape.w).round();
                    let bottom = (shape.y + shape.h).round();
                    shape.x = shape.x.round();
                    shape.y = shape.y.round();
                    shape.w = right - shape.x;
                    shape.h = bottom - shape.y;
                }
                target.panel(shape, (*fill, *border), *shadow, *dashed, th);
            }
            Paint::Wash {
                bounds,
                radius,
                color,
                alpha,
                border,
            } => {
                let (y, h) = self.stand(bounds.y, bounds.h);
                let shape = Shape {
                    x: scale(bounds.x, cw),
                    y,
                    w: scale(bounds.w, cw),
                    h,
                    radius: *radius as f32 * th / 100.0,
                };
                target.wash(shape, (*color, *alpha), *border, th);
            }
            Paint::Hairline { bounds, color } => {
                let thickness = (th / 24.0).ceil().max(1.0);
                // Across its length on whole pixels: between two, a menu's rule a fraction of a
                // row down was a pale band three pixels tall.
                let (x, y) = (scale(bounds.x, cw), scale(bounds.y, ch));
                let shape = Shape {
                    x: if bounds.w == 0 { x.round() } else { x },
                    y: if bounds.h == 0 { y.round() } else { y },
                    w: scale(bounds.w, cw).max(thickness),
                    h: scale(bounds.h, ch).max(thickness),
                    radius: 0.0,
                };
                target.panel(shape, (Some(*color), None), false, false, th);
            }
            Paint::Text {
                x,
                y,
                max_width,
                text,
                color,
                font,
                align_right,
                centred,
                underline,
                span_centred,
            } => {
                let mask = self.text_mask(text, *font);
                let mut left = scale(*x, cw).round() as i32;
                let advance = mask.width - 2 * mask.padding;
                if *align_right {
                    left -= advance as i32;
                } else if *centred {
                    left -= advance as i32 / 2;
                }
                // Tall text stays centred on its row, and a button's words with their font's
                // span in its middle (`SPAN`): the span's last row is a whole pixel, so it
                // reaches to the row after it.
                let lift = (mask.height as i32 - ch as i32) / 2;
                let span = span_centred.then(|| self.text_mask(SPAN, *font).ink);
                let top = match span.flatten() {
                    Some((first, last)) => {
                        let middle = scale(*y, ch) + ch / 2.0;
                        (middle - (first + last + 1) as f32 / 2.0).round() as i32
                    }
                    None => scale(*y, ch).round() as i32 - lift,
                };
                let limit = scale(*max_width, cw).max(0.0) as usize;
                target.blit(
                    &mask,
                    left - mask.padding as i32,
                    top,
                    limit + mask.padding,
                    *color,
                );
                if *underline {
                    let thickness = (th / 24.0).ceil().max(1.0);
                    let shape = Shape {
                        x: left as f32,
                        // Under the words, which stand in the middle of the row.
                        y: scale(*y, ch) + (ch - th) / 2.0 + th * 0.78,
                        w: advance.saturating_sub(2).min(limit) as f32,
                        h: thickness,
                        radius: 0.0,
                    };
                    target.panel(shape, (Some(*color), None), false, false, th);
                }
            }
            Paint::Icon {
                bounds,
                icon,
                color,
            } => {
                // An icon is the size it is on the terminal's own line, in the middle of
                // where a taller row puts it.
                let (left, top, side) = square(bounds);
                target.icon(&mut self.icons, *icon, left, top, side, *color);
            }
            Paint::Monogram {
                bounds,
                color,
                letter,
                ground,
            } => {
                let (left, top, side) = square(bounds);
                target.icon(&mut self.icons, Icon::Program, left, top, side, *color);
                let font = Font {
                    bold: true,
                    size: (bounds.h * MONOGRAM_SIZE / UNIT) as u8,
                    ..Font::default()
                };
                let mask = self.text_mask_with_padding(
                    letter.encode_utf8(&mut [0; 4]),
                    font,
                    self.type_row / 2,
                );
                if let Some((first, last)) = mask.ink {
                    let (start, end) = ink_columns(&mask, first, last);
                    let x = left + side / 2.0 - (start + end + 1) as f32 / 2.0;
                    let y = top + side / 2.0 - (first + last + 1) as f32 / 2.0;
                    target.blit(
                        &mask,
                        x.round() as i32,
                        y.round() as i32,
                        mask.width,
                        *ground,
                    );
                }
            }
            Paint::Spinner {
                bounds,
                color,
                step,
            } => {
                let (left, top, side) = square(bounds);
                target.spinner(*step, left, top, side, *color);
            }
            Paint::Corners {
                bounds,
                radius,
                color,
                which,
            } => {
                let shape = Shape {
                    x: scale(bounds.x, cw),
                    y: scale(bounds.y, ch),
                    w: scale(bounds.w, cw),
                    h: scale(bounds.h, ch),
                    radius: *radius as f32 * th / 100.0,
                };
                target.corners(&shape, *color, *which);
            }
            Paint::Image {
                bounds,
                clip,
                bitmap,
                color,
            } => {
                let shape = Shape {
                    x: scale(bounds.x, cw),
                    y: scale(bounds.y, ch),
                    w: scale(bounds.w, cw),
                    h: scale(bounds.h, ch),
                    radius: 0.0,
                };
                let across = (
                    scale(clip.x, cw) as i32,
                    scale(clip.x + clip.w, cw).ceil() as i32,
                );
                let down = (
                    scale(clip.y, ch) as i32,
                    scale(clip.y + clip.h, ch).ceil() as i32,
                );
                target.image(&shape, (across, down), bitmap, *color);
            }
            Paint::Strips { bounds, strips } => {
                let (left, top) = (scale(bounds.x, cw), scale(bounds.y, ch));
                let (width, height) = (scale(bounds.w, cw), scale(bounds.h, ch));
                let thickness = (th / 24.0).ceil().max(1.0);
                for strip in strips {
                    let shape = Shape {
                        x: left + strip.x as f32 * width / 256.0,
                        y: top + strip.y as f32 * height / 256.0,
                        w: (strip.w as f32 * width / 256.0).max(1.0),
                        h: thickness,
                        radius: 0.0,
                    };
                    target.panel(shape, (Some(strip.color), None), false, false, ch);
                }
            }
        }
    }
}

/// The places in a `size` image that a box at `at`, `by` across and down, covers.
fn spots(
    (width, height): (usize, usize),
    (x, y): (i32, i32),
    (w, h): (u32, u32),
) -> impl Iterator<Item = usize> {
    let across = x.max(0) as usize..((x + w as i32).max(0) as usize).min(width);
    let down = y.max(0) as usize..((y + h as i32).max(0) as usize).min(height);
    down.flat_map(move |py| across.clone().map(move |px| py * width + px))
}

/// Where the caret goes: its exact place, or the cell the cursor is in.
fn caret_bounds(grid: &Grid) -> Option<Bounds> {
    grid.caret.or_else(|| {
        let (x, y) = grid.cursor?;
        Some(Bounds::cells(x as f32, y as f32 + 0.08, 0.0, 0.84))
    })
}

fn caret_color(grid: &Grid) -> Rgb {
    let Some((x, y)) = grid.cursor else {
        return Rgb(255, 255, 255);
    };
    grid.cell(x.min(grid.width().saturating_sub(1)), y).style.fg
}

#[derive(Clone, Copy)]
struct Shape {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
}

/// Distance from a point to a rounded box's edge, negative inside.
fn rounded_distance(shape: &Shape, x: f32, y: f32) -> f32 {
    let (cx, cy) = (shape.x + shape.w / 2.0, shape.y + shape.h / 2.0);
    let qx = (x - cx).abs() - shape.w / 2.0 + shape.radius;
    let qy = (y - cy).abs() - shape.h / 2.0 + shape.radius;
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - shape.radius
}

/// The part of the screen one row's tile covers, in screen pixels.
struct Target<'a> {
    rgb: &'a mut [u8],
    alpha: Option<&'a mut [u8]>,
    width: usize,
    height: usize,
    top: i32,
}

impl Target<'_> {
    fn corners(&mut self, s: &Shape, color: Rgb, which: u8) {
        let r = s.radius;
        let spots = [
            (TOP_LEFT, s.x, s.y, s.x + r, s.y + r),
            (TOP_RIGHT, s.x + s.w - r, s.y, s.x + s.w - r, s.y + r),
            (
                BOTTOM_RIGHT,
                s.x + s.w - r,
                s.y + s.h - r,
                s.x + s.w - r,
                s.y + s.h - r,
            ),
            (BOTTOM_LEFT, s.x, s.y + s.h - r, s.x + r, s.y + s.h - r),
        ];
        for (flag, left, top, cx, cy) in spots {
            if which & flag == 0 {
                continue;
            }
            for y in top.floor() as i32..(top + r).ceil() as i32 {
                for x in left.floor() as i32..(left + r).ceil() as i32 {
                    let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
                    let outside = (d - r + 0.5).clamp(0.0, 1.0);
                    self.blend(x, y, color, (outside * 255.0) as u8);
                }
            }
        }
    }

    fn blend(&mut self, x: i32, y: i32, color: Rgb, alpha: u8) {
        let row = y - self.top;
        if alpha == 0 || x < 0 || row < 0 || x as usize >= self.width || row as usize >= self.height
        {
            return;
        }
        let at = (row as usize * self.width + x as usize) * 3;
        if let Some(coverage) = &mut self.alpha {
            coverage[at / 3] = blend(255, coverage[at / 3], alpha);
        }
        self.rgb[at] = blend(color.0, self.rgb[at], alpha);
        self.rgb[at + 1] = blend(color.1, self.rgb[at + 1], alpha);
        self.rgb[at + 2] = blend(color.2, self.rgb[at + 2], alpha);
    }

    fn panel(
        &mut self,
        s: Shape,
        (fill, border): (Option<Rgb>, Option<Rgb>),
        shadow: bool,
        dashed: bool,
        row: f32,
    ) {
        // Dashes a quarter of a row long, with gaps as long, measured along the edge so every
        // row of a tall panel continues the same pattern.
        let dash = (row / 4.0).max(2.0);
        let on_dash = |x: f32, y: f32| {
            let along_top = x > s.x + s.radius && x < s.x + s.w - s.radius;
            let run = if along_top { x - s.x } else { y - s.y };
            (run / dash).floor() as i64 % 2 == 0
        };
        // A shadow falls down and to the sides, never up onto what opened the panel.
        let reach = if shadow { row * 0.35 } else { 1.0 };
        let (x0, x1) = (
            (s.x - reach).floor() as i32,
            (s.x + s.w + reach).ceil() as i32,
        );
        let above = if shadow { 1.0 } else { reach };
        let y0 = ((s.y - above).floor() as i32).max(self.top);
        let y1 = ((s.y + s.h + reach).ceil() as i32).min(self.top + self.height as i32);
        let stroke = (row / 30.0).max(1.0);
        // A wide panel has many pixels well inside every edge. Across
        // this span neither a stroke nor a rounded corner can reach, so
        // the fill is opaque. Keep the distance test on all four edges.
        let margin = stroke + 1.0;
        let inset = s.radius.max(margin);
        let x0 = x0.max(0);
        let x1 = x1.min(self.width as i32);
        let inner = (s.x + inset).ceil() as i32;
        let end = (s.x + s.w - inset).floor() as i32;
        for y in y0..y1 {
            let from = inner.max(x0);
            let to = end.min(x1);
            let middle =
                from < to && y as f32 >= s.y + margin && y as f32 + 1.0 <= s.y + s.h - margin;
            let (left, right) = if middle {
                if let Some(Rgb(r, g, b)) = fill {
                    let row = (y - self.top) as usize * self.width;
                    let span = row + from as usize..row + to as usize;
                    self.rgb[span.start * 3..span.end * 3]
                        .as_chunks_mut::<3>()
                        .0
                        .fill([r, g, b]);
                    if let Some(coverage) = &mut self.alpha {
                        coverage[span].fill(255);
                    }
                }
                (from, to)
            } else {
                (x1, x1)
            };
            for x in (x0..left).chain(right..x1) {
                let d = rounded_distance(&s, x as f32 + 0.5, y as f32 + 0.5);
                if shadow && d > 0.0 && y as f32 + 0.5 > s.y + s.radius {
                    let fade = (1.0 - d / reach).clamp(0.0, 1.0);
                    // A shadow heavy enough for dark surfaces is a grey halo on light ones.
                    let light = fill.is_some_and(|f| f.0 > 180);
                    let depth = if light { LIGHT_SHADOW } else { DARK_SHADOW };
                    self.blend(x, y, Rgb(0, 0, 0), (fade * fade * depth) as u8);
                }
                let inside = ((0.5 - d) * 255.0).clamp(0.0, 255.0) as u8;
                if let Some(color) = fill {
                    self.blend(x, y, color, inside);
                }
                if let Some(color) = border
                    && (!dashed || on_dash(x as f32 + 0.5, y as f32 + 0.5))
                {
                    let edge = ((0.5 - (d + stroke / 2.0).abs() + stroke / 2.0) * 255.0)
                        .clamp(0.0, 255.0) as u8;
                    self.blend(x, y, color, edge);
                }
            }
        }
    }

    /// A see-through fill with round corners, and a border twice a panel's weight.
    fn wash(&mut self, s: Shape, (color, alpha): (Rgb, u8), border: Option<Rgb>, row: f32) {
        let (x0, x1) = (s.x.floor() as i32 - 1, (s.x + s.w).ceil() as i32 + 1);
        let y0 = (s.y.floor() as i32 - 1).max(self.top);
        let y1 = ((s.y + s.h).ceil() as i32 + 1).min(self.top + self.height as i32);
        let stroke = (row / 15.0).max(2.0);
        for y in y0..y1 {
            for x in x0..x1 {
                let d = rounded_distance(&s, x as f32 + 0.5, y as f32 + 0.5);
                let inside = (0.5 - d).clamp(0.0, 1.0);
                self.blend(x, y, color, (inside * alpha as f32) as u8);
                if let Some(edge_color) = border {
                    // The border runs just inside the edge.
                    let along = (0.5 - (d + stroke / 2.0).abs() + stroke / 2.0).clamp(0.0, 1.0);
                    self.blend(x, y, edge_color, (along * 255.0) as u8);
                }
            }
        }
    }

    fn blit(&mut self, mask: &TextMask, left: i32, top: i32, limit: usize, color: Rgb) {
        let from = (self.top - top).max(0) as usize;
        let to = ((self.top + self.height as i32 - top).max(0) as usize).min(mask.height);
        for y in from..to {
            for x in 0..mask.width.min(limit) {
                let at = y * mask.width + x;
                let ink = mask.own.as_ref().and_then(|own| own[at]).unwrap_or(color);
                self.blend(left + x as i32, top + y as i32, ink, mask.alpha[at]);
            }
        }
    }

    /// Scales a bitmap into `s`, sampling between its pixels so nothing shimmers.
    fn image(&mut self, s: &Shape, clip: ((i32, i32), (i32, i32)), bitmap: &Bitmap, color: Rgb) {
        let (width, height) = (bitmap.width as usize, bitmap.height as usize);
        if width == 0 || height == 0 || s.w <= 0.0 || s.h <= 0.0 {
            return;
        }
        let channels = match bitmap.kind {
            Pixels::Coverage => 1,
            Pixels::Rgba => 4,
        };
        let at = |x: usize, y: usize, c: usize| -> f32 {
            let index = (y.min(height - 1) * width + x.min(width - 1)) * channels + c;
            bitmap.pixels.get(index).copied().unwrap_or(0) as f32
        };
        let sample = |u: f32, v: f32, c: usize| -> f32 {
            let (fx, fy) = (u.max(0.0), v.max(0.0));
            let (x, y) = (fx as usize, fy as usize);
            let (dx, dy) = (fx - x as f32, fy - y as f32);
            let top = at(x, y, c) * (1.0 - dx) + at(x + 1, y, c) * dx;
            let bottom = at(x, y + 1, c) * (1.0 - dx) + at(x + 1, y + 1, c) * dx;
            top * (1.0 - dy) + bottom * dy
        };
        let ((left, right), (top, bottom)) = clip;
        let y0 = (s.y.floor() as i32).max(self.top).max(top);
        let y1 = ((s.y + s.h).ceil() as i32)
            .min(self.top + self.height as i32)
            .min(bottom);
        let x0 = (s.x.floor() as i32).max(0).max(left);
        let x1 = ((s.x + s.w).ceil() as i32)
            .min(self.width as i32)
            .min(right);
        let (ax, ay) = (width as f32 / s.w, height as f32 / s.h);
        // A frame made for exactly this size is a copy, which keeps a live page cheap.
        if bitmap.kind == Pixels::Rgba && (ax - 1.0).abs() < 0.002 && (ay - 1.0).abs() < 0.002 {
            let (left, top) = (s.x.round() as i32, s.y.round() as i32);
            for y in y0..y1 {
                for x in x0..x1 {
                    let (u, v) = (x - left, y - top);
                    if u < 0 || v < 0 || u as usize >= width || v as usize >= height {
                        continue;
                    }
                    let at = (v as usize * width + u as usize) * 4;
                    if let Some(p) = bitmap.pixels.get(at..at + 4) {
                        self.blend(x, y, Rgb(p[0], p[1], p[2]), p[3]);
                    }
                }
            }
            return;
        }
        for y in y0..y1 {
            for x in x0..x1 {
                let u = (x as f32 + 0.5 - s.x) * ax - 0.5;
                let v = (y as f32 + 0.5 - s.y) * ay - 0.5;
                match bitmap.kind {
                    Pixels::Coverage => self.blend(x, y, color, sample(u, v, 0) as u8),
                    Pixels::Rgba => {
                        let ink = Rgb(
                            sample(u, v, 0) as u8,
                            sample(u, v, 1) as u8,
                            sample(u, v, 2) as u8,
                        );
                        self.blend(x, y, ink, sample(u, v, 3) as u8);
                    }
                }
            }
        }
    }

    /// A spinner in a square box: its ring at a quarter of the colour's strength and its arc
    /// over that at full, or with no step a still dot.
    fn spinner(&mut self, step: Option<u8>, left: f32, top: f32, side: f32, color: Rgb) {
        const SAMPLES: usize = 5;
        let y0 = (top.floor() as i32).max(self.top);
        let y1 = ((top + side).ceil() as i32).min(self.top + self.height as i32);
        for y in y0..y1 {
            for x in left.floor() as i32..(left + side).ceil() as i32 {
                let (mut ring, mut arc) = (0, 0);
                for sy in 0..SAMPLES {
                    for sx in 0..SAMPLES {
                        let u = (x as f32 + (sx as f32 + 0.5) / SAMPLES as f32 - left) / side;
                        let v = (y as f32 + (sy as f32 + 0.5) / SAMPLES as f32 - top) / side;
                        if (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v) {
                            let (r, a) = crate::spinner::inked(step, u, v);
                            ring += usize::from(r);
                            arc += usize::from(a);
                        }
                    }
                }
                let all = SAMPLES * SAMPLES;
                self.blend(x, y, color, (ring * 64 / all) as u8);
                self.blend(x, y, color, (arc * 255 / all) as u8);
            }
        }
    }

    fn icon(
        &mut self,
        masks: &mut IconMasks,
        icon: Icon,
        left: f32,
        top: f32,
        side: f32,
        color: Rgb,
    ) {
        let x0 = (left.floor() as i32).max(0);
        let x1 = ((left + side).ceil() as i32).min(self.width as i32);
        let y0 = (top.floor() as i32).max(self.top);
        let y1 = ((top + side).ceil() as i32).min(self.top + self.height as i32);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let bounds = (x0, y0, x1, y1);
        let key = IconKey::Paint(icon, left.to_bits(), top.to_bits(), side.to_bits(), bounds);
        masks.draw(
            key,
            ((x1 - x0) as usize, (y1 - y0) as usize),
            |x, y| {
                coverage::<5>(
                    icon,
                    x0 as f32 + x as f32,
                    y0 as f32 + y as f32,
                    left,
                    top,
                    side,
                )
            },
            |x, y, alpha| self.blend(x0 + x as i32, y0 + y as i32, color, alpha),
        );
    }
}

/// A terminal printing beside an icon makes a new row tile, but the
/// icon's coverage is unchanged. Keep only the coverage so the colours,
/// background and Desktop's transparent layers can change independently.
#[derive(Clone, Copy, Hash, Eq, PartialEq)]
enum IconKey {
    Paint(Icon, u32, u32, u32, (i32, i32, i32, i32)),
    Piece(char, usize),
}

#[derive(Default)]
struct IconMasks(HashMap<IconKey, Box<[u8]>>);

impl IconMasks {
    fn draw(
        &mut self,
        key: IconKey,
        (width, height): (usize, usize),
        sample: impl Fn(usize, usize) -> u8,
        mut draw: impl FnMut(usize, usize, u8),
    ) {
        // At most 2 MiB of coverage. Large or unusual sizes can draw directly.
        if width.saturating_mul(height) > 4096 {
            for y in 0..height {
                for x in 0..width {
                    draw(x, y, sample(x, y));
                }
            }
            return;
        }
        if self.0.len() >= 512 && !self.0.contains_key(&key) {
            self.0.clear();
        }
        let mask = self.0.entry(key).or_insert_with(|| {
            let mut mask = vec![0; width * height];
            for (y, row) in mask.chunks_exact_mut(width).enumerate() {
                for (x, alpha) in row.iter_mut().enumerate() {
                    *alpha = sample(x, y);
                }
            }
            mask.into_boxed_slice()
        });
        for (y, row) in mask.chunks_exact(width).enumerate() {
            for (x, &alpha) in row.iter().enumerate() {
                if alpha != 0 {
                    draw(x, y, alpha);
                }
            }
        }
    }
}

fn coverage<const N: usize>(icon: Icon, x: f32, y: f32, left: f32, top: f32, side: f32) -> u8 {
    let mut hits = 0;
    for sy in 0..N {
        for sx in 0..N {
            let u = (x + (sx as f32 + 0.5) / N as f32 - left) / side;
            let v = (y + (sy as f32 + 0.5) / N as f32 - top) / side;
            if (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v) && inked(icon, u, v) {
                hits += 1;
            }
        }
    }
    (hits * 255 / (N * N)) as u8
}

/// Whether a cell holds box-drawing or a block element, which join across rows.
fn boxes(symbol: &str) -> bool {
    let mut chars = symbol.chars();
    matches!(
        (chars.next(), chars.next()),
        (Some('\u{2500}'..='\u{259f}'), None)
    )
}

/// A glyph drawn in the middle `from` rows of `to`, pulled out to fill all of them.
fn stretched(pixels: &[(u16, u16, u8)], from: usize, to: usize) -> Vec<(u16, u16, u8)> {
    let first = (to - from) / 2;
    let mut out = Vec::with_capacity(pixels.len() * to / from.max(1) + 1);
    for &(x, y, alpha) in pixels {
        let line = (y as usize).checked_sub(first).filter(|line| *line < from);
        let Some(line) = line else { continue };
        for row in line * to / from..(line + 1) * to / from {
            out.push((x, row as u16, alpha));
        }
    }
    out
}

/// Picks the largest font whose advance fits the cell and whose height fits the row.
fn fit_font(fonts: &mut FontSystem, cell_width: usize, cell_height: usize) -> Option<Metrics> {
    const PROBE: f32 = 100.0;
    let mut buffer = Buffer::new(fonts, Metrics::new(PROBE, PROBE * 1.2));
    buffer.set_size(Some(PROBE * 4.0), Some(PROBE * 2.0));
    let attrs = Attrs::new().family(Family::Monospace);
    buffer.set_rich_text(
        std::iter::once(("M", attrs.clone())),
        &attrs,
        Shaping::Advanced,
        None,
    );
    buffer.shape_until_scroll(fonts, false);
    let advance = buffer.layout_runs().next()?.line_w;
    if advance <= 0.0 {
        return None;
    }
    let by_width = cell_width as f32 * PROBE / advance;
    let by_height = cell_height as f32 * 0.8;
    Some(Metrics::new(by_width.min(by_height), cell_height as f32))
}

/// Inks this cell's share of an icon, supersampled so curves stay smooth.
fn draw_icon(
    rgb: &mut [u8],
    stride: usize,
    left: usize,
    (cell, line): ((usize, usize), usize),
    masks: &mut IconMasks,
    piece: Piece,
    fg: Rgb,
) {
    let (cw, ch) = cell;
    let (full_w, full_h) = (cw * piece.width as usize, ch * piece.height as usize);
    // As for Paint::Icon, size from the scaled line and centre in the row.
    let side = full_w.min(line * piece.height as usize) as f32 * 0.94;
    let (off_x, off_y) = ((full_w as f32 - side) / 2.0, (full_h as f32 - side) / 2.0);
    masks.draw(
        IconKey::Piece(piece.symbol(), line),
        cell,
        |x, y| {
            let px = (piece.column as usize * cw + x) as f32;
            let py = (piece.row as usize * ch + y) as f32;
            coverage::<4>(piece.icon, px, py, off_x, off_y, side)
        },
        |x, y, alpha| {
            let at = (y * stride + left + x) * 3;
            rgb[at] = blend(fg.0, rgb[at], alpha);
            rgb[at + 1] = blend(fg.1, rgb[at + 1], alpha);
            rgb[at + 2] = blend(fg.2, rgb[at + 2], alpha);
        },
    );
}

fn blend(fg: u8, bg: u8, alpha: u8) -> u8 {
    let a = alpha as u32;
    ((fg as u32 * a + bg as u32 * (255 - a)) / 255) as u8
}

fn fill(rgb: &mut [u8], stride: usize, x: usize, y: usize, w: usize, h: usize, color: Rgb) {
    for row in y..y + h {
        for px in x..x + w {
            let i = (row * stride + px) * 3;
            if i + 2 < rgb.len() {
                rgb[i..i + 3].copy_from_slice(&[color.0, color.1, color.2]);
            }
        }
    }
}

impl Rasterizer for SoftwareRasterizer {
    fn row(&mut self, grid: &Grid, y: u16) -> Image {
        self.row_before(grid, y, None)
    }
}

impl SoftwareRasterizer {
    /// Cells and the paint before the first native control on the row, or
    /// the complete row including the caret where there is no control.
    pub fn row_before(&mut self, grid: &Grid, y: u16, cut: Option<usize>) -> Image {
        let cells = grid.row(y);
        let (cw, ch) = self.cell;
        let width = cw * cells.len();
        let mut rgb = vec![0; width * ch * 3];
        // Backgrounds first: a wide glyph runs into the next cell, whose colour would cut it.
        // Every scanline begins with the same backgrounds. Build one and
        // copy it down before adding glyphs and paint.
        if width > 0 && ch > 0 {
            let (line, below) = rgb.split_at_mut(width * 3);
            for (part, cell) in line.chunks_exact_mut(cw * 3).zip(cells) {
                let Rgb(r, g, b) = cell.style.bg;
                part.as_chunks_mut::<3>().0.fill([r, g, b]);
            }
            for row in below.chunks_exact_mut(width * 3) {
                row.copy_from_slice(line);
            }
        }
        for (i, cell) in cells.iter().enumerate() {
            let fg = cell.style.fg;
            if cell.symbol.is_empty() || cell.symbol == " " || cell.style.painted {
                continue;
            }
            // Drawn rather than taken from a font, so stacked rows join with no gap.
            if cell.symbol == "▌" {
                fill(&mut rgb, width, i * cw, 0, cw.div_ceil(5), ch, fg);
                continue;
            }
            if let Some(piece) = Piece::decode(&cell.symbol) {
                draw_icon(
                    &mut rgb,
                    width,
                    i * cw,
                    ((cw, ch), self.type_row),
                    &mut self.icons,
                    piece,
                    fg,
                );
                continue;
            }
            let key = GlyphKey {
                symbol: cell.symbol.clone(),
                bold: cell.style.bold,
                italic: cell.style.italic,
            };
            let mask = self.mask(&key);
            if let Some(painted) = self.painted.get(&key) {
                for &(x, y, color, alpha) in painted.iter() {
                    let at = (y as usize * width + i * cw + x as usize) * 3;
                    if at + 2 < rgb.len() && (i * cw + x as usize) < width {
                        rgb[at] = blend(color.0, rgb[at], alpha);
                        rgb[at + 1] = blend(color.1, rgb[at + 1], alpha);
                        rgb[at + 2] = blend(color.2, rgb[at + 2], alpha);
                    }
                }
                continue;
            }
            for &(x, y, alpha) in mask.iter() {
                let at = (y as usize * width + i * cw + x as usize) * 3;
                if at + 2 < rgb.len() && (i * cw + x as usize) < width {
                    rgb[at] = blend(fg.0, rgb[at], alpha);
                    rgb[at + 1] = blend(fg.1, rgb[at + 1], alpha);
                    rgb[at + 2] = blend(fg.2, rgb[at + 2], alpha);
                }
            }
        }
        for (i, cell) in cells.iter().enumerate() {
            // Painted text underlines itself, at its true width.
            if cell.style.underline && !cell.style.painted {
                fill(&mut rgb, width, i * cw, ch - 2, cw, 1, cell.style.fg);
            }
        }
        let mut target = Target {
            rgb: &mut rgb,
            alpha: None,
            width,
            height: ch,
            top: y as i32 * ch as i32,
        };
        for (index, item) in grid.indexed_paint_on_row(y) {
            if cut.is_some_and(|end| index >= end) {
                break;
            }
            self.draw_paint(&mut target, item);
        }
        if cut.is_none() {
            self.draw_caret(grid, y, &mut target);
        }
        Image {
            width,
            height: ch,
            rgb,
        }
    }

    /// Ink between native controls, with premultiplied colours and coverage.
    /// The caller selects the visible items with indexed_paint_on_row.
    pub fn overlay(
        &mut self,
        grid: &Grid,
        y: u16,
        items: &[&Paint],
        last: bool,
    ) -> (Image, Vec<u8>) {
        let (cw, ch) = self.cell;
        let width = cw * grid.width() as usize;
        let mut rgb = vec![0; width * ch * 3];
        let mut alpha = vec![0; width * ch];
        let mut target = Target {
            rgb: &mut rgb,
            alpha: Some(&mut alpha),
            width,
            height: ch,
            top: y as i32 * ch as i32,
        };
        for paint in items {
            self.draw_paint(&mut target, paint);
        }
        if last {
            self.draw_caret(grid, y, &mut target);
        }
        (
            Image {
                width,
                height: ch,
                rgb,
            },
            alpha,
        )
    }

    fn draw_caret(&self, grid: &Grid, y: u16, target: &mut Target) {
        let (cw, ch) = self.cell;
        // A thin caret, as in a real editor, not a terminal's block.
        if let Some(bounds) = caret_bounds(grid) {
            let row = (y as i32 * UNIT, (y as i32 + 1) * UNIT);
            if bounds.y < row.1 && bounds.y + bounds.h > row.0 {
                // As tall as the words it stands among, whatever the row's height.
                let tall = bounds.h as f32 * ch as f32 / UNIT as f32;
                let own = if bounds.h <= UNIT {
                    bounds.h as f32 * self.type_row as f32 / UNIT as f32
                } else {
                    tall
                };
                let shape = Shape {
                    x: bounds.x as f32 * cw as f32 / UNIT as f32,
                    y: bounds.y as f32 * ch as f32 / UNIT as f32 + (tall - own) / 2.0,
                    w: (cw as f32 / 9.0).max(2.0),
                    h: own,
                    radius: 0.0,
                };
                target.panel(
                    shape,
                    (Some(caret_color(grid)), None),
                    false,
                    false,
                    self.type_row as f32,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::{Grid, Rect, Style};

    #[test]
    fn text_over_a_native_control_composites_like_the_complete_row() {
        let mut r = rasterizer().unwrap();
        let mut grid = Grid::new(30, 4, style());
        grid.button(3, 1, " OK ", "OK", Rgb(39, 62, 81), style());
        let complete = r.row(&grid, 1);
        let back = r.row_before(&grid, 1, Some(1));
        let (front, alpha) = r.overlay(&grid, 1, &[&grid.paint[1]], true);
        assert!(alpha.contains(&0) && alpha.iter().any(|a| *a > 0));
        for (at, value) in complete.rgb.iter().enumerate() {
            let blended = front.rgb[at].saturating_add(blend(0, back.rgb[at], alpha[at / 3]));
            assert!(value.abs_diff(blended) <= 1);
        }
    }

    fn rasterizer() -> Option<SoftwareRasterizer> {
        SoftwareRasterizer::new(10, 20)
    }

    fn style() -> Style {
        Style {
            fg: Rgb(250, 250, 250),
            bg: Rgb(10, 20, 30),
            ..Style::default()
        }
    }

    fn lit(image: &Image, cell: usize, width: usize) -> usize {
        let mut count = 0;
        for y in 0..image.height {
            for x in cell * width..(cell + 1) * width {
                let i = (y * image.width + x) * 3;
                count += usize::from(image.rgb[i] > 128);
            }
        }
        count
    }

    #[test]
    fn row_image_is_exactly_the_grid_size() {
        let Some(mut r) = rasterizer() else { return };
        let grid = Grid::new(8, 1, style());
        let image = r.row(&grid, 0);
        assert_eq!((image.width, image.height), (80, 20));
        assert_eq!(image.rgb.len(), 80 * 20 * 3);
    }

    #[test]
    fn solid_panel_interiors_match_the_rounded_edge_calculation() {
        for radius in [0., 4.3, 13.] {
            for x in [-9.7, 0., 3.2, 72.5] {
                let shape = Shape {
                    x,
                    y: 1.4,
                    w: 70.7,
                    h: 26.3,
                    radius,
                };
                let mut rgb = vec![0; 80 * 30 * 3];
                let mut alpha = vec![0; 80 * 30];
                let white = Rgb(255, 255, 255);
                let mut target = Target {
                    rgb: &mut rgb,
                    alpha: Some(&mut alpha),
                    width: 80,
                    height: 30,
                    top: 0,
                };
                target.panel(shape, (Some(white), Some(Rgb(0, 0, 0))), false, false, 36.);
                for (i, &coverage) in alpha.iter().enumerate() {
                    let d = rounded_distance(&shape, (i % 80) as f32 + 0.5, (i / 80) as f32 + 0.5);
                    let inside = ((0.5 - d) * 255.).clamp(0., 255.) as u8;
                    let edge = ((0.5 - (d + 0.6).abs() + 0.6) * 255.).clamp(0., 255.) as u8;
                    assert_eq!(coverage, blend(255, inside, edge));
                    assert_eq!(rgb[i * 3], blend(0, inside, edge));
                }
            }
        }
    }

    #[test]
    fn cached_icon_coverage_follows_colour_clipping_and_position() {
        let mut r = rasterizer().unwrap();
        let mut fresh = rasterizer().unwrap();
        for x in [2.17, 2.17, 2.23, -0.5] {
            for fg in [Rgb(220, 100, 40), Rgb(40, 100, 220)] {
                let mut grid = Grid::new(9, 2, style());
                grid.put_icon(5, 0, Icon::Files, (3, 2), Style { fg, ..style() });
                grid.paint.push(Paint::Icon {
                    bounds: Bounds::cells(x, 0.4, 2.0, 1.2),
                    icon: Icon::Program,
                    color: fg,
                });
                for y in 0..2 {
                    fresh.icons.0.clear();
                    let expected = fresh.row(&grid, y);
                    assert_eq!(r.row(&grid, y), expected);
                    assert_eq!(r.row(&grid, y), expected);
                    let (_, alpha) = r.overlay(&grid, y, &[&grid.paint[0]], false);
                    assert!(alpha.iter().any(|&a| a > 0));
                }
            }
        }
        assert_eq!(r.icons.0.len(), 6 + 3 * 2);
    }

    /// Compare the ink seen on screen with the pixels of the same badge before its cutout.
    #[test]
    fn program_monograms_center_the_visible_ink() {
        let ink = |image: &Image, under: &Image| {
            let mut edges = (usize::MAX, 0, usize::MAX, 0);
            let pixels = image.rgb.as_chunks::<3>().0;
            let grounds = under.rgb.as_chunks::<3>().0;
            for (at, (pixel, background)) in pixels.iter().zip(grounds).enumerate() {
                if pixel[0].abs_diff(background[0]) >= INK {
                    let (x, y) = (at % image.width, at / image.width);
                    edges = (
                        edges.0.min(x),
                        edges.1.max(x),
                        edges.2.min(y),
                        edges.3.max(y),
                    );
                }
            }
            assert!(edges.0 <= edges.1 && edges.2 <= edges.3, "no visible ink");
            edges
        };
        for (width, line) in [(10, 20), (17, 36), (21, 46)] {
            for row in [line, line + 11] {
                let mut r = SoftwareRasterizer::new(width, row)
                    .unwrap()
                    .with_type_row(line);
                for (color, ground) in [
                    (Rgb(255, 255, 255), Rgb(0, 0, 0)),
                    (Rgb(0, 0, 0), Rgb(255, 255, 255)),
                ] {
                    let mut grid = Grid::new(
                        6,
                        2,
                        Style {
                            bg: ground,
                            ..Style::default()
                        },
                    );
                    let blank = r.row(&grid, 1);
                    for size in [0.43, 0.7, 0.86] {
                        let bounds = Bounds::cells(2.17, 1.0 + (1.0 - size) / 2.0, 2.0, size);
                        grid.paint.push(Paint::Icon {
                            bounds,
                            icon: Icon::Program,
                            color,
                        });
                        let badge = r.row(&grid, 1);
                        let (left, right, top, bottom) = ink(&badge, &blank);
                        for letter in ['C', 'I', 'J', 'W', 'Ȉ'] {
                            grid.paint[0] = Paint::Monogram {
                                bounds,
                                color,
                                letter,
                                ground,
                            };
                            let (l, r, t, b) = ink(&r.row(&grid, 1), &badge);
                            let horizontal =
                                (l as isize - left as isize, right as isize - r as isize);
                            let vertical =
                                (t as isize - top as isize, bottom as isize - b as isize);
                            assert!(
                                horizontal.0 >= 0
                                    && horizontal.1 >= 0
                                    && vertical.0 >= 0
                                    && vertical.1 >= 0
                                    && horizontal.0.abs_diff(horizontal.1) <= 1
                                    && vertical.0.abs_diff(vertical.1) <= 1,
                                "{letter} at {width}×{line} in a {row}px row ({size}): {horizontal:?} across, {vertical:?} down"
                            );
                        }
                        grid.paint.clear();
                    }
                }
            }
        }
    }

    #[test]
    fn han_characters_are_drawn_in_the_cells() {
        let Some(mut r) = rasterizer() else { return };
        let fonts = crate::typeface::installed();
        let has_han = fonts.faces().any(|face| {
            let name = &face.families[0].0;
            CJK_FONTS.iter().any(|font| font == name)
        });
        if !has_han {
            return;
        }
        let mut grid = Grid::new(4, 1, style());
        grid.put_str(0, 0, "中", style(), 4);
        let image = r.row(&grid, 0);
        assert!(lit(&image, 0, 10) > 10);
    }

    #[test]
    fn a_wide_glyph_keeps_its_right_half() {
        let Some(mut r) = rasterizer() else { return };
        let mut grid = Grid::new(4, 1, style());
        grid.put_str(1, 0, "MM", style(), 4);
        let image = r.row(&grid, 0);
        assert!(lit(&image, 1, 10) > 10);
        assert!(
            lit(&image, 2, 10) > 10,
            "the next cell's colour didn't cover it"
        );
    }

    #[test]
    fn terminal_nerd_symbols_draw_distinct_ink_and_reuse_the_masks() {
        let mut raster = SoftwareRasterizer::new(19, 56).unwrap().with_type_row(40);
        let mut grid = Grid::new(5, 1, style());
        grid.put_str(0, 0, "\u{e0b0} \u{e7a8} M", style(), 5);
        let image = raster.row(&grid, 0);
        let ink = |column| {
            image
                .rgb
                .as_chunks::<{ 5 * 19 * 3 }>()
                .0
                .iter()
                .flat_map(|row| &row[column * 19 * 3..(column + 1) * 19 * 3])
                .copied()
                .collect::<Vec<_>>()
        };
        assert!(lit(&image, 0, 19) > 20 && lit(&image, 2, 19) > 20);
        assert_ne!(
            ink(0usize),
            ink(2usize),
            "both symbols drew the same missing glyph"
        );
        let count = raster.masks.len();
        assert!(count >= 3);
        assert_eq!(image.rgb, raster.row(&grid, 0).rgb);
        assert_eq!(raster.masks.len(), count);
    }

    #[test]
    fn zoomed_terminal_icons_keep_their_overhang() {
        let mut raster = SoftwareRasterizer::new(19, 56).unwrap().with_type_row(40);
        let font = Font {
            mono: true,
            size: 124,
            ..Font::default()
        };
        for glyph in ["\u{e0b0}", "\u{e7a8}"] {
            let padded = raster.text_mask_with_padding(glyph, font, 40);
            let regular = raster.text_mask(glyph, font);
            let sum = |mask: &TextMask| mask.alpha.iter().map(|a| u64::from(*a)).sum::<u64>();
            assert_eq!(sum(&regular), sum(&padded), "{glyph}");
        }
    }

    #[test]
    fn glyphs_land_in_their_own_cells() {
        let Some(mut r) = rasterizer() else { return };
        let mut grid = Grid::new(4, 1, style());
        grid.put_str(2, 0, "M", style(), 4);
        let image = r.row(&grid, 0);
        assert_eq!(lit(&image, 0, 10), 0);
        assert!(lit(&image, 2, 10) > 10, "M drew nothing");
        assert_eq!(lit(&image, 3, 10), 0, "M spilled into the next cell");
    }

    #[test]
    fn the_caret_is_a_thin_line() {
        let Some(mut r) = rasterizer() else { return };
        let mut grid = Grid::new(3, 1, style());
        grid.cursor = Some((1, 0));
        let image = r.row(&grid, 0);
        let at = |x: usize| image.rgb[(10 * image.width + x) * 3];
        assert_eq!(at(10), 250);
        assert_eq!(at(15), 10);
        grid.caret = Some(Bounds::cells(1.5, 0.0, 0.0, 1.0));
        let image = r.row(&grid, 0);
        let at = |x: usize| image.rgb[(10 * image.width + x) * 3];
        assert_eq!(at(10), 10, "the exact caret replaces the cell one");
        assert_eq!(at(15), 250);
    }

    #[test]
    fn labels_draw_without_their_cell_glyphs() {
        let Some(mut r) = rasterizer() else { return };
        let mut grid = Grid::new(20, 1, style());
        grid.label(1, 0, "Illi", style(), 20);
        assert!(grid.cell(1, 0).style.painted);
        let with_paint = r.row(&grid, 0);
        // Inter is proportional: this text is far narrower than four cells.
        let lit_right = (0..20)
            .flat_map(|y| (40..200).map(move |x| (x, y)))
            .any(|(x, y)| with_paint.rgb[(y * with_paint.width + x) * 3] > 128);
        assert!(!lit_right, "drew past the narrow label");
    }

    /// Words are set at the size VS Code sets its own: 13 pt. A terminal set to 14 pt has a
    /// cell of 17 by 37 px at two pixels a point, and a capital of 13 pt Inter stands 19 px
    /// tall there, with as much of the row over it as under it. At three fifths of a row,
    /// as the words were, it stood 16.
    #[test]
    fn words_are_thirteen_points_in_a_terminal_set_to_fourteen() {
        use crate::measure::Measure as _;
        let Some(mut r) = SoftwareRasterizer::new(17, 37) else {
            return;
        };
        let mut grid = Grid::new(8, 1, style());
        grid.label(1, 0, "H", style(), 8);
        let image = r.row(&grid, 0);
        let inked: Vec<usize> = (0..image.height)
            .filter(|y| (0..image.width).any(|x| image.rgb[(y * image.width + x) * 3] > 128))
            .collect();
        let (top, bottom) = (inked[0], inked[inked.len() - 1]);
        let tall = bottom - top + 1;
        assert!((18..=20).contains(&tall), "a capital is {tall} px tall");
        let (over, under) = (top, image.height - 1 - bottom);
        assert!(
            over.abs_diff(under) <= 2,
            "{over} px over it, {under} under"
        );
        // And as wide as 13 pt is: the measure and the picture agree on it.
        let wide = crate::measure::FontMeasure::new(17, 37).width("H", Font::default()) * 17.0;
        assert!((17.0..21.0).contains(&wide), "an H is {wide} px wide");
    }

    /// Where Cellix's rows are taller than the terminal's line, words stay the size they are
    /// on that line and stand in the middle of the taller row, which is air round them. So
    /// does a chip, being shorter than a row. And the side of a terminal's box is drawn the
    /// whole height of the row, so it meets the one in the next.
    #[test]
    fn a_taller_row_is_air_round_what_stands_in_it() {
        use crate::measure::Measure as _;
        let Some(r) = SoftwareRasterizer::new(17, 52) else {
            return;
        };
        let mut r = r.with_type_row(37);
        let mut grid = Grid::new(8, 1, style());
        grid.label(1, 0, "H", style(), 8);
        let image = r.row(&grid, 0);
        assert_eq!(image.height, 52);
        let inked: Vec<usize> = (0..image.height)
            .filter(|y| (0..image.width).any(|x| image.rgb[(y * image.width + x) * 3] > 128))
            .collect();
        let (top, bottom) = (inked[0], inked[inked.len() - 1]);
        let tall = bottom - top + 1;
        assert!(
            (18..=20).contains(&tall),
            "a capital is still {tall} px tall"
        );
        let (over, under) = (top, image.height - 1 - bottom);
        assert!(
            over.abs_diff(under) <= 2,
            "{over} px over it, {under} under"
        );
        let measure = crate::measure::FontMeasure::new(17, 52).with_type_row(37);
        let wide = measure.width("H", Font::default()) * 17.0;
        assert!((17.0..21.0).contains(&wide), "and as wide: {wide} px");
        // A badge five eighths of a row tall is five eighths of the line's 37 pixels. A chip
        // that holds words is taller than that, and grows: see
        // `a_control_is_one_height_on_a_taller_row`.
        let mut grid = Grid::new(8, 1, style());
        let chip = crate::paint::Bounds::cells(1.0, 0.1875, 4.0, 0.625);
        grid.panel(chip, 20, Some(Rgb(255, 0, 0)), None);
        let image = r.row(&grid, 0);
        let red: Vec<usize> = (0..image.height)
            .filter(|y| {
                let at = (y * image.width + 51) * 3;
                image.rgb[at] > 200 && image.rgb[at + 1] < 60
            })
            .collect();
        assert!(
            (22..=25).contains(&red.len()),
            "the badge is {} px tall",
            red.len()
        );
        let (over, under) = (red[0], 51 - red[red.len() - 1]);
        assert!(
            over.abs_diff(under) <= 2,
            "{over} px over it, {under} under"
        );
        // The side of a box, from a terminal in the side pane.
        let mut grid = Grid::new(4, 1, style());
        grid.put_str(1, 0, "│", style(), 4);
        let image = r.row(&grid, 0);
        let inked = (0..image.height)
            .filter(|y| (17..34).any(|x| image.rgb[(y * image.width + x) * 3] > 100))
            .count();
        assert!(inked >= 50, "the side is {inked} px of the row's 52");
    }

    /// On a taller row a control was the 32 px it is on the terminal's line, in 50 px of
    /// row, with its words 3 px high in it. The design has one height for a button, a text
    /// box, the band behind a picked row and a tip: about 20 pt in a row of 26.
    #[test]
    fn a_control_is_one_height_on_a_taller_row() {
        let Some(r) = SoftwareRasterizer::new(17, 52) else {
            return;
        };
        let mut r = r.with_type_row(37);
        // A box that all but fills its row on the terminal's line is a control: on the
        // taller row it's 0.78 of it, whichever of them it is, and stands in the middle.
        for share in [0.89, 0.92, 0.98] {
            let mut grid = Grid::new(8, 1, style());
            let inset = (1.0 - share) / 2.0;
            let field = crate::paint::Bounds::cells(1.0, inset, 4.0, share);
            grid.panel(field, 20, Some(Rgb(255, 0, 0)), None);
            let image = r.row(&grid, 0);
            let red: Vec<usize> = (0..image.height)
                .filter(|y| {
                    let at = (y * image.width + 51) * 3;
                    image.rgb[at] > 200 && image.rgb[at + 1] < 60
                })
                .collect();
            assert!(
                (39..=42).contains(&red.len()),
                "a box of {share} is {} px tall",
                red.len()
            );
            let (over, under) = (red[0], 51 - red[red.len() - 1]);
            assert!(over.abs_diff(under) <= 2, "{over} over, {under} under");
        }
        // On the terminal's own line it's what it was.
        assert_eq!(stood(4, 57, 36.0, 36.0), (2.25, 57.0 * 36.0 / 64.0));
        // A chip that holds words, three quarters of the line, is 0.714 of the taller row,
        // which leaves room under a tail with its words in its middle.
        let (top, chip) = stood(8, 48, 52.0, 37.0);
        assert!((chip - 52.0 * 0.714).abs() < 0.01, "{chip}");
        assert!(
            (top + chip / 2.0 - 26.0).abs() < 0.01,
            "in the row's middle: {top}"
        );
        // A mark or a badge, shorter than that, keeps the height it has on the line.
        let (_, mark) = stood(12, 40, 52.0, 37.0);
        assert!((mark - 40.0 * 37.0 / 64.0).abs() < 0.01, "{mark}");
        // And a control never outgrows the room it was given.
        let (top, tall) = stood(0, 60, 40.0, 37.0);
        assert!(top >= 0.0 && tall <= 60.0 * 40.0 / 64.0, "{top} {tall}");
    }

    /// A button on a pointed row's wash stands inside it where a row has room. Both were a
    /// control's height on a taller row, 39 px in one of 50, so the button's edges lay on the
    /// wash's. It keeps the 32 px it has on the terminal's line, in the middle of the wash.
    #[test]
    fn a_spinner_is_a_faint_ring_with_a_quarter_of_it_in_full_colour() {
        let Some(r) = SoftwareRasterizer::new(17, 50) else {
            return;
        };
        let mut r = r.with_type_row(37);
        let black = Style {
            bg: Rgb(0, 0, 0),
            ..style()
        };
        let side = 0.86 * 37.0;
        let (left, top) = (17.0, (50.0 - side) / 2.0);
        let ring = 3.0 / 24.0;
        // 0.86 of the line, 32 px across, in the middle of a row of 50: how blue it is at a
        // place in its box.
        let mut drawn = |turn: Option<u8>| {
            let mut grid = Grid::new(6, 1, black);
            grid.turn = turn;
            grid.spinner(1.0, 0, 0.86, Rgb(0, 0, 200), black);
            let image = r.row(&grid, 0);
            assert!(image.rgb.chunks(3).all(|p| p[0] == 0), "only its colour");
            move |u: f32, v: f32| {
                let (x, y) = ((left + u * side) as usize, (top + v * side) as usize);
                image.rgb[(y * image.width + x) * 3 + 2]
            }
        };
        // On the ring at its middle height: at the first step the arc is at the right, and the
        // left and the foot are only the faint ring, a quarter of the colour's strength.
        let at = drawn(Some(0));
        assert!(
            at(1.0 - ring, 0.5) > 150,
            "the arc: {}",
            at(1.0 - ring, 0.5)
        );
        assert!(
            (25..=70).contains(&at(ring, 0.5)),
            "faint: {}",
            at(ring, 0.5)
        );
        assert!((25..=70).contains(&at(0.5, 1.0 - ring)), "and at the foot");
        assert_eq!(at(0.5, 0.5), 0, "nothing in its middle");
        // Half a turn on, the arc is at the left.
        let at = drawn(Some(5));
        assert!(at(ring, 0.5) > 150);
        assert!(at(1.0 - ring, 0.5) < 70);
        // Still, it's a dot in its middle and no ring.
        let at = drawn(None);
        assert!(at(0.5, 0.5) > 150);
        assert_eq!(at(ring, 0.5), 0);
    }

    #[test]
    fn a_button_on_a_rows_wash_stands_inside_it() {
        let Some(r) = SoftwareRasterizer::new(17, 50) else {
            return;
        };
        let mut r = r.with_type_row(36);
        let mut grid = Grid::new(12, 1, style());
        grid.roomy = true;
        grid.row_air = 139;
        // The wash behind the row, and the button at its end.
        let wash = crate::paint::Bounds::cells(0.4, 0.06, 11.2, 0.88);
        grid.panel(wash, 12, Some(Rgb(0, 0, 255)), None);
        grid.row_button((6, 0), "    ", "", Rgb(255, 0, 0), style());
        let image = r.row(&grid, 0);
        let rows = |x: usize, red: bool| -> Vec<usize> {
            (0..image.height)
                .filter(|y| {
                    let at = (y * image.width + x) * 3;
                    let (r, b) = (image.rgb[at], image.rgb[at + 2]);
                    if red {
                        r > 200 && b < 60
                    } else {
                        b > 200 && r < 60
                    }
                })
                .collect()
        };
        // Down the button's middle, eight cells along: wash, button, wash.
        let (button, round) = (rows(136, true), rows(136, false));
        // 31.7 px, the height it has on the terminal's line, thirty rows of it whole and a
        // blended one at each edge, so the wash has 4 px over it and under it. At 27 px, three
        // quarters of the line, its words' tails touched its foot.
        assert!(
            (30..=33).contains(&button.len()),
            "{} px of button",
            button.len()
        );
        // Inside the wash, gone down with its words onto the row's baseline
        // (`WORDS_BASELINE`), a pixel under the wash's middle.
        let over = round.iter().filter(|y| **y < button[0]).count();
        let under = round.len() - over;
        assert!(
            (4..=6).contains(&over) && (2..=4).contains(&under) && over >= under,
            "{over} px of wash over the button, {under} under"
        );
        // Its corners are tighter than a button's, with its height.
        let tight = grid.paint.iter().any(|p| {
            matches!(
                p,
                Paint::Panel {
                    inset: true,
                    radius: 17,
                    ..
                }
            )
        });
        assert!(tight, "17 per cent of the line, where a button's are 22");
        // Beside it the wash is a control, all of 39 px.
        assert!((38..=40).contains(&rows(40, false).len()));
        // Where a row is the terminal's line, it's a button like any other: as it stood.
        assert_eq!(inset(4, 56, 36.0, 36.0), stood(4, 56, 36.0, 36.0));
        grid.paint.clear();
        grid.roomy = false;
        grid.row_button((6, 0), "    ", "", Rgb(255, 0, 0), style());
        let plain = grid
            .paint
            .iter()
            .any(|p| matches!(p, Paint::Panel { inset: true, .. }));
        assert!(!plain, "not inset where a row has no room");
    }

    /// A button at a row's end (`Grid::row_button`) is 32 px on a row of 50, and its words'
    /// ink, a capital's top to a "p"'s tail, stands in its middle with 4 px or more under the
    /// tail: at 27 px the tail of Keep's "p" ended on its foot.
    #[test]
    fn a_row_buttons_words_stand_in_its_middle_tails_and_all() {
        let Some(r) = SoftwareRasterizer::new(17, 50) else {
            return;
        };
        let mut r = r.with_type_row(36);
        let mut grid = Grid::new(16, 1, style());
        grid.roomy = true;
        grid.row_air = 139;
        grid.row_button((2, 0), "            ", "Keep", Rgb(255, 0, 0), style());
        let image = r.row(&grid, 0);
        let at = |x: usize, y: usize| {
            let i = (y * image.width + x) * 3;
            (image.rgb[i], image.rgb[i + 1])
        };
        // The button, down a column inside it and clear of its words.
        let button: Vec<usize> = (0..image.height).filter(|y| at(45, *y).0 > 200).collect();
        assert!(
            (30..=33).contains(&button.len()),
            "{} px of button",
            button.len()
        );
        // Clear of the row over it; under it, it's gone down onto the row's baseline.
        let (top, foot) = (button[0], *button.last().unwrap());
        assert!(top >= 8, "{top} px over it");
        // Its words, white on its red: the capital's top as far from its top as the baseline
        // from its foot, and the tail of its "p" clear of the foot.
        let [.., caps, tail, baseline] = chip_and_ink(&image, 45, (100, 170));
        let (over, under) = (caps - top, foot - baseline);
        assert!(
            over.abs_diff(under) <= 1 && foot - tail >= 2,
            "{over} px over its capitals, {under} under its baseline, {} under its tail",
            foot - tail
        );
    }

    /// Where a row's picture has a red chip with white words on it between columns `from` and
    /// `to`: the chip's first and last whole rows, down column `side` clear of its words; its
    /// words' first and last inked rows; and their baseline, the row most of their inked
    /// columns end on.
    fn chip_and_ink(image: &Image, side: usize, (from, to): (usize, usize)) -> [usize; 5] {
        let at = |x: usize, y: usize| {
            let i = (y * image.width + x) * 3;
            (image.rgb[i], image.rgb[i + 1])
        };
        let chip: Vec<usize> = (0..image.height)
            .filter(|y| {
                let (r, g) = at(side, *y);
                r > 200 && g < 60
            })
            .collect();
        let inked = |x: usize, y: usize| {
            let (r, g) = at(x, y);
            r > 200 && g > 90
        };
        let ink: Vec<usize> = (0..image.height)
            .filter(|y| (from..to).any(|x| inked(x, *y)))
            .collect();
        let mut feet = HashMap::new();
        for x in from..to {
            if let Some(foot) = (0..image.height).rev().find(|y| inked(x, *y)) {
                *feet.entry(foot).or_insert(0) += 1;
            }
        }
        let baseline = feet.into_iter().max_by_key(|(_, n)| *n).unwrap().0;
        [
            chip[0],
            *chip.last().unwrap(),
            ink[0],
            *ink.last().unwrap(),
            baseline,
        ]
    }

    /// A button's words stand by a capital's height in its middle, its top as far from the
    /// button's top as the baseline from its foot, whatever their letters, on a row with room
    /// and on the terminal's line alike: so every label of a size has one baseline, a row of
    /// buttons with it, and tails hang under it. In the font's line "Show Source" stood 5 px
    /// under its button's top and 10 over its foot; each by its own ink, "Dismiss" stood 4 px
    /// under its top and 10 over its foot beside "Keep"; by a capital's top to a tail's foot,
    /// every label without tails stood 2 to 3 px high (the release review of next). A button in
    /// a row of words, at its end or on its own, goes down onto the words' baseline with its
    /// words (`Grid::beside_words`): "Reject" rode 3 px over the hunk's heading beside it.
    #[test]
    fn a_buttons_words_stand_on_one_baseline_by_their_fonts_span() {
        let red = Rgb(255, 0, 0);
        for (row, line, roomy) in [(50, 36, true), (37, 37, false)] {
            let Some(r) = SoftwareRasterizer::new(17, row) else {
                return;
            };
            let mut r = r.with_type_row(line);
            for large in [false, true] {
                let mut baselines = Vec::new();
                for label in ["Show Source", "Accept Rewrite", "Next", "Keep", "Dismiss"] {
                    let mut grid = Grid::new(24, 1, style());
                    grid.roomy = roomy;
                    let cells = " ".repeat(20);
                    if large {
                        grid.large_button(1, 0, &cells, label, red, style());
                    } else {
                        grid.button(1, 0, &cells, label, red, style());
                    }
                    let image = r.row(&grid, 0);
                    let [top, foot, caps, tails, baseline] = chip_and_ink(&image, 21, (40, 330));
                    baselines.push((label, baseline - top, foot - baseline));
                    // A capital's top as far from the top as the baseline from the foot, and
                    // a tail, where there is one, clear of the foot.
                    let (over, under) = (caps - top, foot - baseline);
                    assert!(
                        over.abs_diff(under) <= 1 && foot - tails >= 2,
                        "{label} on a row of {row}: {over} px over its capitals, {under} under"
                    );
                }
                let first = baselines[0];
                assert!(
                    baselines.iter().all(|b| (b.1, b.2) == (first.1, first.2)),
                    "one baseline on a row of {row}: {baselines:?}"
                );
            }
        }
        // Beside words of 13 pt, on a row with room: at a row's end, and on its own.
        let Some(r) = SoftwareRasterizer::new(17, 50) else {
            return;
        };
        let mut r = r.with_type_row(36);
        for label in ["Keep", "Install", "Reject"] {
            for own in [false, true] {
                let mut grid = Grid::new(32, 1, style());
                grid.roomy = true;
                grid.row_air = 139;
                grid.label(1, 0, "Say what a caller", style(), 14);
                let cells = " ".repeat(10);
                if own {
                    let from = grid.painted_so_far();
                    grid.button(18, 0, &cells, label, red, style());
                    grid.beside_words(from);
                } else {
                    grid.row_button((18, 0), &cells, label, red, style());
                }
                let image = r.row(&grid, 0);
                let [.., words] = chip_and_ink(&image, 18 * 17 + 4, (17, 14 * 17));
                let [top, foot, .., baseline] =
                    chip_and_ink(&image, 18 * 17 + 4, (18 * 17 + 20, 27 * 17));
                assert!(
                    baseline.abs_diff(words) <= 1,
                    "{label}: its baseline at {baseline}, the words' at {words}"
                );
                // Its chip went down with its words, from the row's middle; at a row's end, at
                // the terminal's line's height, it keeps 8 px from the row's foot.
                let (over, under) = (top, image.height - 1 - foot);
                assert!(
                    over >= under && (own || under >= 8),
                    "{label}: {over} px over it, {under} under"
                );
            }
        }
    }

    /// An emoji in a line of painted text keeps its own colours, where the machine has a
    /// font that holds them: the letters beside it take the text's.
    #[test]
    fn an_emoji_in_painted_text_keeps_its_own_colours() {
        let Some(mut r) = rasterizer() else { return };
        let mask = r.text_mask("ok 🚀", Font::default());
        // Without a colour emoji font it's a blank, in the text's colour like the rest.
        let Some(own) = &mask.own else { return };
        let coloured = own.iter().flatten().filter(|rgb| rgb.0 != rgb.2).count();
        assert!(coloured > 10, "a rocket has red and blue in it: {coloured}");
        let plain = r.text_mask("ok", Font::default());
        assert!(plain.own.is_none(), "letters have no colour of their own");
        // Drawn in dark text on light, the letters are dark and the emoji is still itself.
        let mut grid = Grid::new(12, 1, style());
        let dark = Style {
            fg: Rgb(10, 10, 10),
            bg: Rgb(240, 240, 240),
            ..Style::default()
        };
        grid.fill(Rect::new(0, 0, 12, 1), dark);
        grid.label(0, 0, "ok 🚀", dark, 12);
        let image = r.row(&grid, 0);
        let pixels: Vec<Rgb> = image.rgb.chunks(3).map(|p| Rgb(p[0], p[1], p[2])).collect();
        let tinted = |p: &&Rgb| p.0.abs_diff(p.2) > 60;
        assert!(pixels.iter().filter(tinted).count() > 10);
    }

    #[test]
    fn panels_have_rounded_corners() {
        let Some(mut r) = rasterizer() else { return };
        let mut grid = Grid::new(10, 1, style());
        grid.panel(
            crate::paint::Bounds::cells(1.0, 0.0, 8.0, 1.0),
            40,
            Some(Rgb(255, 0, 0)),
            None,
        );
        let image = r.row(&grid, 0);
        let red = |x: usize, y: usize| image.rgb[(y * image.width + x) * 3];
        assert_eq!(red(50, 10), 255, "the middle is filled");
        assert_eq!(red(10, 0), 10, "the corner is cut");
    }

    /// A hairline a fraction of a row down stands on whole pixels, in its full colour: between
    /// two it was a pale band a pixel taller, as a menu's rules were where they shared out a
    /// half row.
    #[test]
    fn a_hairline_stands_on_whole_pixels() {
        let Some(mut r) = rasterizer() else { return };
        let mut grid = Grid::new(10, 1, style());
        // A third of a row down a row of 20 pixels: 6.67 pixels.
        let line = crate::paint::Bounds::cells(1.0, 1.0 / 3.0, 8.0, 0.0);
        grid.hairline(line, Rgb(255, 0, 0));
        let image = r.row(&grid, 0);
        let red = |y: usize| image.rgb[(y * image.width + 50) * 3];
        let touched: Vec<u8> = (0..image.height).map(red).filter(|r| *r > 10).collect();
        assert!(!touched.is_empty(), "the line is drawn");
        assert!(
            touched.iter().all(|r| *r == 255),
            "every row it touches in full: {touched:?}"
        );
    }

    #[test]
    fn a_wash_lets_what_is_under_it_show() {
        let Some(mut r) = rasterizer() else { return };
        let mut grid = Grid::new(20, 2, style());
        let bounds = crate::paint::Bounds::cells(1.0, 0.0, 18.0, 2.0);
        grid.wash(bounds, 10, (Rgb(255, 0, 0), 64), Some(Rgb(0, 0, 255)));
        let image = r.row(&grid, 0);
        let at = |x: usize, y: usize| {
            let i = (y * image.width + x) * 3;
            (image.rgb[i], image.rgb[i + 1], image.rgb[i + 2])
        };
        let middle = at(image.width / 2, image.height - 1);
        assert!(middle.0 > 0 && middle.0 < 200, "a little red: {middle:?}");
        let edge = at(image.width / 2, 0);
        assert!(edge.2 > 200, "the border: {edge:?}");
    }

    #[test]
    fn a_dashed_border_has_gaps() {
        let Some(mut r) = rasterizer() else { return };
        let mut grid = Grid::new(20, 1, style());
        grid.dashed_panel(
            crate::paint::Bounds::cells(1.0, 0.0, 18.0, 1.0),
            10,
            None,
            Rgb(255, 0, 0),
        );
        let image = r.row(&grid, 0);
        // Along the top edge, past the corner: some pixels inked, some left.
        let y = 0;
        let reds: Vec<u8> = (30..170)
            .map(|x| image.rgb[(y * image.width + x) * 3])
            .collect();
        assert!(reds.iter().any(|r| *r > 200), "dashes are drawn");
        assert!(reds.iter().any(|r| *r < 60), "with gaps between them");
    }

    /// The emoji font in the binary draws in colour with none of the machine's fonts, which
    /// is what a server reached over SSH has, and holds the eight emoji that stand under a
    /// comment being written.
    #[test]
    fn the_emoji_font_in_the_binary_draws_in_colour_by_itself() {
        let mut db = crate::typeface::bundled().clone();
        db.load_font_data(EMOJI.to_vec());
        let mut fonts = FontSystem::new_with_locale_and_db("en-US".to_string(), db);
        assert!(draws_colour(&mut fonts, BUILT_IN_EMOJI));
        let found = find_emoji_font(&mut fonts).map(|(family, _)| family);
        assert_eq!(found.as_deref(), Some(BUILT_IN_EMOJI));
        for emoji in ["👍", "💯", "❤\u{fe0f}", "🎉", "😄", "👀", "🚀", "✅"] {
            assert!(
                set_in(&mut fonts, BUILT_IN_EMOJI, emoji).is_some(),
                "{emoji}"
            );
        }
        // A family the machine doesn't have draws nothing in colour.
        assert!(!draws_colour(&mut fonts, "No Such Emoji"));
        // It holds a flag and a family whole, and not an emoji newer than it is.
        for emoji in ["🇹🇷", "👩\u{200d}💻", "❤\u{fe0f}", "1\u{fe0f}\u{20e3}"] {
            assert!(built_in_emoji_holds(emoji), "{emoji}");
        }
        assert!(
            !built_in_emoji_holds("🫨"),
            "a face from a year after the font"
        );
        assert!(!built_in_emoji_holds("ok"));
        // And through the rasterizer itself: a line of words with two in it.
        let metrics = fit_font(&mut fonts, 10, 20).unwrap();
        let mut r = SoftwareRasterizer {
            fonts,
            emoji: Some(BUILT_IN_EMOJI.to_string()),
            swash: SwashCache::new(),
            metrics,
            cell: (10, 20),
            type_row: 20,
            masks: HashMap::new(),
            icons: IconMasks::default(),
            painted: HashMap::new(),
            text: HashMap::new(),
        };
        let mask = r.text_mask("ok 🚀 ❤\u{fe0f}", Font::default());
        let own = mask
            .own
            .as_ref()
            .expect("the emoji have colours of their own");
        let red = own
            .iter()
            .flatten()
            .filter(|rgb| rgb.0 > 150 && rgb.2 < 120);
        assert!(red.count() > 10, "a heart and a rocket's flame are red");
    }

    #[test]
    fn fonts_ship_in_the_binary() {
        let mut r = SoftwareRasterizer::new(10, 20).unwrap();
        assert!(
            r.fonts
                .db()
                .faces()
                .any(|f| f.families.iter().any(|(n, _)| n.contains("Inter")))
        );
        assert!(
            r.text_mask("x", Font::default())
                .alpha
                .iter()
                .any(|a| *a > 0)
        );
    }

    #[test]
    fn unknown_cell_size_refuses_pixels() {
        assert!(SoftwareRasterizer::new(0, 20).is_none());
    }
}
