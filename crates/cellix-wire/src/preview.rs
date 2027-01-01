//! Read-only previews on the state route. A PDF uses its tab's object id. The
//! side pane has its own id, replaced on each open. Neither watch names a path.
//! A row is one page. Watch ranges cover the pages in view, with resolution
//! in physical pixels across the pane (zero on cells). On a new size the
//! previous bitmap can be drawn in the new rectangle until the next fill.
//! Ranges are strictly the visible pages. A server may prefetch at most the
//! page immediately before and after each range, using only spare capacity.
//! `need` is the subset missing words. When only resolution changes the
//! answer is a Bitmap, without a new head, page sizes or text.

use serde::{Deserialize, Serialize};

use crate::state::{ObjectId, Watch};

pub const SINCE: u16 = 107;
pub const MOST_PAGES: usize = 16_384;
pub const MOST_VISIBLE: usize = 64;
pub const MOST_VIEWS: usize = 8;
pub const MOST_TEXT: usize = 512 << 10;
pub const MOST_WORDS: usize = 8192;
pub const HELD_TEXT: usize = 4 << 20;

/// A rewrite replaces every page. Positions at the previous revision
/// cannot identify the new words just because the page number survived.
pub fn row_id(revision: u64, index: u32) -> u64 {
    revision
        .wrapping_mul(MOST_PAGES as u64)
        .wrapping_add(u64::from(index))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Pdf,
    Image,
    #[serde(other)]
    Unknown,
}

/// The view beside the editor. Its label is for display only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Side {
    pub id: ObjectId,
    pub kind: Kind,
    pub label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Reading,
    Ready,
    Failed,
    Missing,
    #[serde(other)]
    Unknown,
}

pub type Head = crate::page::Head<Book>;
pub type Fill = crate::page::Fill<Page>;

/// The ledger sends the pixels before this reference. A bitmap replaces
/// only the picture of a held row, at that row's revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bitmap {
    pub id: ObjectId,
    pub revision: u64,
    pub generation: u32,
    pub reset: u64,
    pub index: u32,
    pub bitmap: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Book {
    pub state: State,
    /// Width and height in points, or original pixels for an image.
    pub sizes: Vec<(f32, f32)>,
    /// A short explanation for the reader, without the file's location.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

/// A comment's place on a page, kept outside the PDF: a passage or a region.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub id: String,
    /// Counting from one.
    pub page: u32,
    /// Left, top, right, bottom as fractions of the page.
    pub bounds: [f32; 4],
    /// Empty for a region.
    pub quote: String,
    pub comment: String,
    pub thread: Option<u32>,
}

/// The marks of a document, in the place of those sent before.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Marks {
    pub id: ObjectId,
    pub marks: Vec<Mark>,
}

/// More than these on one document aren't sent.
pub const MOST_MARKS: usize = 2000;

/// A new comment on a page of the PDF acted on, at the revision the window drew.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub page: u32,
    pub bounds: [f32; 4],
    pub quote: String,
    pub text: String,
    pub kind: String,
}

/// Fractions of a page, in order.
pub fn within_page([left, top, right, bottom]: [f32; 4]) -> bool {
    let on = |a: f32, b: f32| (0.0..=1.0).contains(&a) && (a..=1.0).contains(&b);
    on(left, right) && on(top, bottom)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub text: String,
    /// Left, top, right, bottom from the top left of the page, in points.
    pub bounds: [f32; 4],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Page {
    /// An id in the connection's bitmap ledger. Absent on cells.
    pub bitmap: Option<u64>,
    pub words: Vec<Word>,
    /// A page too large to send as words can still be drawn. If its
    /// picture failed, the explanation can accompany its complete words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

fn valid_detail(text: &str) -> bool {
    text.len() <= 1024 && !text.contains(['/', '\\']) && !text.chars().any(char::is_control)
}

impl Book {
    pub fn valid(&self, rows: u32) -> bool {
        self.sizes.len() == rows as usize
            && self.sizes.len() <= MOST_PAGES
            && valid_detail(&self.detail)
            && match self.state {
                State::Ready => rows > 0,
                State::Unknown => true,
                _ => rows == 0,
            }
            && self.sizes.iter().all(|&(w, h)| {
                [w, h]
                    .iter()
                    .all(|n| n.is_finite() && (0.01..=1_000_000.).contains(n))
            })
    }
}

impl Page {
    /// A conservative charge for a page, including its word boxes and framing.
    pub fn cost(&self) -> Option<usize> {
        if self.words.len() > MOST_WORDS
            || !valid_detail(&self.detail)
            || (self.bitmap.is_some() && !self.detail.is_empty() && !self.words.is_empty())
        {
            return None;
        }
        let mut bytes = 192 + self.detail.len();
        for word in &self.words {
            let [l, t, r, b] = word.bounds;
            if l > r
                || t > b
                || !word
                    .bounds
                    .iter()
                    .all(|v| v.is_finite() && v.abs() <= 1_000_000.)
            {
                return None;
            }
            bytes += 64 + word.text.len();
            if bytes > MOST_TEXT {
                return None;
            }
        }
        Some(bytes)
    }
}

/// Check ranges before expanding a single index. An empty watch releases
/// the view. At revision zero the first range requests the head.
pub fn valid_watch(watch: &Watch) -> bool {
    let fits = |ranges: &[crate::state::Lines]| {
        let mut end = 0;
        let mut total = 0;
        ranges.len() <= MOST_VISIBLE
            && ranges.iter().all(|range| {
                if range.is_empty() || range.start < end || range.end > MOST_PAGES as u32 {
                    return false;
                }
                end = range.end;
                total += range.len();
                total <= MOST_VISIBLE as u32
            })
    };
    fits(&watch.ranges)
        && fits(&watch.need)
        && watch.need.iter().all(|need| {
            watch
                .ranges
                .iter()
                .any(|r| r.start <= need.start && need.end <= r.end)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Lines;

    #[test]
    fn preview_watches_and_words_are_bounded_before_use() {
        let mut watch = Watch {
            id: 8,
            revision: 1,
            generation: 1,
            resolution: 1360,
            ranges: vec![Lines::new(1, 3)],
            need: vec![Lines::new(2, 3)],
        };
        assert!(valid_watch(&watch));
        watch.need[0].end += 1;
        assert!(!valid_watch(&watch));
        watch.need.clear();
        watch.ranges[0].end = u32::MAX;
        assert!(!valid_watch(&watch));
        watch.ranges = vec![Lines::new(0, MOST_VISIBLE as u32 + 1)];
        assert!(!valid_watch(&watch));
        watch.ranges = vec![Lines::new(1, 2); MOST_VISIBLE + 1];
        assert!(!valid_watch(&watch));
        let mut page = Page {
            bitmap: None,
            detail: String::new(),
            words: vec![Word {
                text: "ink".into(),
                bounds: [12., 3., 22., 14.],
            }],
        };
        assert!(page.cost().is_some());
        page.words[0].bounds[1] = f32::NAN;
        assert_eq!(page.cost(), None);
        page.words[0].bounds[1] = 3.;
        let first = page.words[0].clone();
        page.words.resize(MOST_WORDS + 1, first);
        assert_eq!(page.cost(), None);
        page.words.truncate(1);
        page.words[0].text = "a".repeat(MOST_TEXT);
        assert_eq!(page.cost(), None);
        let mut book = Book {
            state: State::Ready,
            sizes: vec![(612., 792.)],
            detail: String::new(),
        };
        assert!(book.valid(1));
        book.detail = "/private/study/paper.pdf".into();
        assert!(!book.valid(1));
        book.detail.clear();
        assert!(!book.valid(2));
        book.sizes[0].0 = f32::INFINITY;
        assert!(!book.valid(1));
    }

    #[test]
    fn a_future_preview_kind_or_state_cannot_turn_into_text() {
        let later = rmp_serde::to_vec_named("Later").unwrap();
        assert_eq!(
            rmp_serde::from_slice::<Kind>(&later).unwrap(),
            Kind::Unknown
        );
        assert_eq!(
            rmp_serde::from_slice::<State>(&later).unwrap(),
            State::Unknown
        );
        let old = crate::state::Tab::default();
        let old = rmp_serde::to_vec_named(&old).unwrap();
        assert_eq!(
            rmp_serde::from_slice::<crate::state::Tab>(&old)
                .unwrap()
                .preview,
            None
        );
    }
}
