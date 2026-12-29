//! Markdown on a card, behind what each client fills. A comment's or an answer's words are laid
//! out as a page lays out Markdown where a client has the page's layout: the terminal and the
//! frame route fill [`Markdown`] with `card_page`, which lays out with `rendered` and colours
//! code with the grammars. Those are too heavy for every client, so a client without them, as
//! Desktop's state route is until rendered Markdown has a light home, gives [`Plain`], and
//! a card shows its words as written, broken where its rows end.

use std::any::Any;
use std::rc::Rc;

use cellix_render::{Bitmap, Grid, Measure, Rgb};

use crate::theme::Theme;

/// A row of Markdown as a client laid it out: its glyphs where they stand, and where each
/// comes from in the words.
pub trait PageRow: Any {
    /// A letter for each of its glyphs, a table's lines included, so a place in it is a glyph's.
    fn letters(&self) -> String;
    /// How many glyphs it has.
    fn count(&self) -> usize;
    /// How many of its glyphs stand before `x`, in columns from where the row starts.
    fn glyphs_before(&self, x: f32) -> usize;
    /// Where in the words, in letters, its glyphs from `from` to `to` come from.
    fn source_of(&self, range: (usize, usize)) -> Option<(usize, usize)>;
    /// Where in the words, in letters, the glyph at `x` comes from, if one is there and has a
    /// place.
    fn source_at(&self, x: f32) -> Option<usize>;
    /// Whether it's in a table's or code's box.
    fn boxed(&self) -> bool;
    /// The line of the words it was laid out from.
    fn line(&self) -> usize;
    fn as_any(&self) -> &dyn Any;
}

/// How a row of words is drawn: where it starts and where it's cut, what it stands on and
/// the colour of its plain words, which of its glyphs are selected, and which places in the
/// words are on a link.
pub struct Look<'a> {
    pub x: f32,
    pub y: u16,
    pub right: f32,
    pub ground: Rgb,
    pub words: Rgb,
    pub selected: Option<(usize, usize)>,
    pub linked: &'a dyn Fn(Option<usize>) -> bool,
}

/// What lays out and draws Markdown on a card, as each client has it.
pub trait Markdown: std::fmt::Debug {
    /// A preview for a formula button. Clients without a typesetter use the symbol caption.
    fn formula(&self, _words: &str, _em: u32) -> Option<cellix_render::Bitmap> {
        None
    }

    /// Whether words hold Markdown a page shows otherwise than as written.
    fn is_markdown(&self, words: &str) -> bool;
    /// `words` laid out `width` columns wide when set at `size` percent of the interface's.
    fn lay_out(
        &self,
        words: &str,
        width: f32,
        size: u8,
        measure: &dyn Measure,
    ) -> Vec<Rc<dyn PageRow>>;
    /// The words as plain words, without their marks.
    fn plain(&self, words: &str, measure: &dyn Measure) -> String;
    /// What a run of rows stands on, each at its row: code's box, a table's lines, a quote's bar.
    fn draw_blocks(
        &self,
        grid: &mut Grid,
        rows: &[(&dyn PageRow, f32)],
        place: (f32, f32, Rgb),
        pair: (&dyn Measure, &Theme),
    );
    /// A row of words as `look` says.
    fn draw_row(
        &self,
        grid: &mut Grid,
        row: &dyn PageRow,
        look: &Look,
        pair: (&dyn Measure, &Theme),
    );
}

/// Markdown shown as written: every card's words are broken into rows as plain words are.
#[derive(Debug, Default, Clone, Copy)]
pub struct Plain;

impl Markdown for Plain {
    fn is_markdown(&self, _: &str) -> bool {
        false
    }

    fn lay_out(&self, _: &str, _: f32, _: u8, _: &dyn Measure) -> Vec<Rc<dyn PageRow>> {
        Vec::new()
    }

    fn plain(&self, words: &str, _: &dyn Measure) -> String {
        words.to_string()
    }

    fn draw_blocks(
        &self,
        _: &mut Grid,
        _: &[(&dyn PageRow, f32)],
        _: (f32, f32, Rgb),
        _: (&dyn Measure, &Theme),
    ) {
    }

    fn draw_row(&self, _: &mut Grid, _: &dyn PageRow, _: &Look, _: (&dyn Measure, &Theme)) {}
}

/// A typeset formula or an image, sized for the page.
#[derive(Clone, Debug, PartialEq)]
pub struct Figure {
    pub bitmap: Bitmap,
    /// Its size in cells.
    pub width: f32,
    pub height: f32,
    /// How far its baseline sits below its top, in rows.
    pub baseline: f32,
}

/// The web address, picture or mention a place in the words is on, as the bytes it takes of
/// them, where `spans` are those the words hold (`threads::link_spans`): the one it's inside,
/// or for a Markdown link's words, the address after them.
pub fn link_span(words: &str, at: usize, spans: &[(usize, usize)]) -> Option<(usize, usize)> {
    let byte = words.char_indices().nth(at).map_or(words.len(), |(b, _)| b);
    if let Some(span) = spans.iter().find(|(s, e)| *s <= byte && byte < *e) {
        return Some(*span);
    }
    // Inside `[words](address)`: the `[` before it on its line, and the `](` after it.
    let line_start = words[..byte].rfind('\n').map_or(0, |i| i + 1);
    let open = words[line_start..byte].rfind('[')? + line_start;
    let close = words[open..].find("](")? + open;
    if close < byte {
        return None;
    }
    let target = close + 2;
    let end = words[target..].find(')')? + target;
    spans
        .iter()
        .find(|(s, _)| *s >= target && *s < end)
        .copied()
        .or_else(|| (end > target).then_some((target, end)))
}

/// Spans of the words as bytes, as the letters they take: a glyph's place is a letter's.
pub fn char_spans(words: &str, spans: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let letter = |byte: usize| words[..byte.min(words.len())].chars().count();
    spans
        .iter()
        .map(|(s, e)| (letter(*s), letter(*e)))
        .collect()
}
