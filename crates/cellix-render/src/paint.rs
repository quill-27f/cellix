//! What the pixel tiers draw that a cell can't hold: proportional text, rounded panels,
//! hairlines, shadows and small icons. The grid stays the source of truth for layout and
//! hit-testing, and the cell tier ignores all of this.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use crate::grid::{Rect, Rgb};
use crate::icon::Icon;
use crate::measure::Font;

/// Paint positions are in 64ths of a cell, so they can sit between cells and still hash.
pub const UNIT: i32 = 64;

/// Converts cells to paint units.
pub fn units(cells: f32) -> i32 {
    (cells * UNIT as f32).round() as i32
}

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Bounds {
    pub fn cells(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            x: units(x),
            y: units(y),
            w: units(w),
            h: units(h),
        }
    }

    /// A rect shrunk by `x` columns and `y` rows on each side.
    pub fn inset(rect: Rect, x: f32, y: f32) -> Self {
        Self::cells(
            rect.x as f32 + x,
            rect.y as f32 + y,
            rect.w as f32 - x * 2.0,
            rect.h as f32 - y * 2.0,
        )
    }
}

/// One bar in a minimap, in 256ths of its box.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Strip {
    pub x: u8,
    pub y: u8,
    pub w: u8,
    pub color: Rgb,
}

pub const TOP_LEFT: u8 = 1;
pub const TOP_RIGHT: u8 = 2;
pub const BOTTOM_RIGHT: u8 = 4;
pub const BOTTOM_LEFT: u8 = 8;
pub const ALL_CORNERS: u8 = 15;

/// What a bitmap's bytes are.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pixels {
    /// One byte a pixel of ink, drawn in a colour: a formula takes the text's.
    Coverage,
    /// Four bytes a pixel: a picture or a page of a PDF.
    Rgba,
}

/// Pixels made elsewhere. `id` stands for the content, so a tile hashes it and not every byte.
#[derive(Clone, Debug)]
pub struct Bitmap {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub kind: Pixels,
    pub pixels: Arc<Vec<u8>>,
}

impl PartialEq for Bitmap {
    fn eq(&self, other: &Self) -> bool {
        (self.id, self.width, self.height) == (other.id, other.width, other.height)
    }
}

impl Eq for Bitmap {}

impl Hash for Bitmap {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (self.id, self.width, self.height).hash(state);
    }
}

/// A bitmap goes by what stands for it, without its pixels: the wire sends those once, by
/// themselves, and what reads a grid puts them back by `id` (`cellix_wire::ledger::Held`).
/// Read back, `pixels` is empty until then.
#[cfg(feature = "serde")]
mod bitmap_serde {
    use super::{Bitmap, Pixels};
    use std::sync::Arc;

    #[derive(serde::Serialize, serde::Deserialize)]
    struct Named {
        id: u64,
        width: u32,
        height: u32,
        kind: Pixels,
    }

    impl serde::Serialize for Bitmap {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            Named {
                id: self.id,
                width: self.width,
                height: self.height,
                kind: self.kind,
            }
            .serialize(serializer)
        }
    }

    impl<'de> serde::Deserialize<'de> for Bitmap {
        fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            let named = Named::deserialize(deserializer)?;
            Ok(Bitmap {
                id: named.id,
                width: named.width,
                height: named.height,
                kind: named.kind,
                pixels: Arc::new(Vec::new()),
            })
        }
    }
}

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Paint {
    Panel {
        bounds: Bounds,
        /// As a percentage of a row's height.
        radius: u8,
        fill: Option<Rgb>,
        border: Option<Rgb>,
        shadow: bool,
        /// The border in dashes.
        dashed: bool,
        /// A button on a row's wash. On a row taller than the terminal's line it keeps the
        /// height it has on that line and isn't grown to a control's, which is the wash's
        /// own: the wash shows over and under it. See `raster::inset`. A floating panel, with
        /// a shadow, is drawn exactly over its bounds, however short of its row
        /// (`Grid::exact_popup`).
        inset: bool,
    },
    /// A see-through wash with round corners over what's already drawn, text included, and
    /// a border twice a panel's weight: where something dragged would land.
    Wash {
        bounds: Bounds,
        /// As a percentage of a row's height.
        radius: u8,
        color: Rgb,
        /// Out of 255.
        alpha: u8,
        border: Option<Rgb>,
    },
    /// A line one device pixel thick, along the top or left of `bounds`.
    Hairline { bounds: Bounds, color: Rgb },
    Text {
        x: i32,
        /// The row it's centred on, in paint units.
        y: i32,
        max_width: i32,
        text: String,
        color: Rgb,
        font: Font,
        /// `x` is the right edge rather than the left.
        align_right: bool,
        /// `x` is the middle of the text. Only the rasterizer knows a text's true width.
        centred: bool,
        /// Drawn under the text at its true width.
        underline: bool,
        /// It's a button's words: a capital's height in its font, its top to the baseline,
        /// stands in the middle of the row `y` starts, rather than the font's line, which stood
        /// words of 13 pt a pixel or two high in a button. Every such run of one size stands
        /// the same whatever its letters, so a row of buttons has one baseline, and tails hang
        /// under it.
        span_centred: bool,
    },
    Icon {
        bounds: Bounds,
        icon: Icon,
        color: Rgb,
    },
    /// A program badge with its initial centred by the glyph's visible ink.
    Monogram {
        bounds: Bounds,
        color: Rgb,
        letter: char,
        ground: Rgb,
    },
    /// Something under way: a faint ring with a quarter of it in full colour, at a step of its
    /// turn, or with no step a still dot. Sized and placed as an icon is. See `spinner`.
    Spinner {
        bounds: Bounds,
        color: Rgb,
        step: Option<u8>,
    },
    /// Fills the listed corners of `bounds` back in. Cells can't be rounded and paint
    /// can't go under text, so a rounded surface is cells with its corners painted out.
    Corners {
        bounds: Bounds,
        /// As a percentage of a row's height.
        radius: u8,
        color: Rgb,
        which: u8,
    },
    /// A row's share of a minimap: many small bars, which as panels would be slow.
    Strips { bounds: Bounds, strips: Vec<Strip> },
    /// A bitmap scaled to `bounds`. Coverage is inked in `color`.
    Image {
        bounds: Bounds,
        /// What it stays inside, since a page scrolls past its pictures.
        clip: Bounds,
        bitmap: Bitmap,
        color: Rgb,
    },
}

/// How far past a row a shape's edge can still change it: the largest corner, 255% of a row,
/// and a shadow's reach, with room to spare.
const ROW_REACH: i32 = 4 * UNIT;

/// `bounds` cut to within reach of the row starting at `top`, which leaves what the row shows
/// of a plain shape as it was.
fn beyond_the_row(bounds: Bounds, top: i32, reach: i32) -> Bounds {
    let (low, high) = (top - reach, top + UNIT + reach);
    let y = bounds.y.clamp(low, high);
    let bottom = (bounds.y + bounds.h).clamp(low, high);
    Bounds {
        y,
        h: bottom - y,
        ..bounds
    }
}

impl Paint {
    /// Where its top is, in paint units from the grid's first row.
    pub fn top(&self) -> i32 {
        match self {
            Self::Text { y, .. } => *y,
            Self::Panel { bounds, .. }
            | Self::Wash { bounds, .. }
            | Self::Hairline { bounds, .. }
            | Self::Icon { bounds, .. }
            | Self::Monogram { bounds, .. }
            | Self::Spinner { bounds, .. }
            | Self::Corners { bounds, .. }
            | Self::Strips { bounds, .. }
            | Self::Image { bounds, .. } => bounds.y,
        }
    }

    /// Moves it up by `by` paint units.
    pub fn lift(&mut self, by: i32) {
        match self {
            Self::Text { y, .. } => *y -= by,
            Self::Panel { bounds, .. }
            | Self::Wash { bounds, .. }
            | Self::Hairline { bounds, .. }
            | Self::Icon { bounds, .. }
            | Self::Monogram { bounds, .. }
            | Self::Spinner { bounds, .. }
            | Self::Corners { bounds, .. }
            | Self::Strips { bounds, .. } => bounds.y -= by,
            Self::Image { bounds, clip, .. } => {
                bounds.y -= by;
                clip.y -= by;
            }
        }
    }

    /// Paint units of the columns this can touch, as (left, right). It may overstate them:
    /// that costs a tile, where understating would leave stale pixels.
    pub fn reach(&self) -> (i32, i32) {
        match self {
            Self::Panel { bounds, shadow, .. } => {
                let shade = if *shadow { 2 * UNIT } else { 0 };
                (bounds.x - shade, bounds.x + bounds.w + shade)
            }
            Self::Hairline { bounds, .. }
            | Self::Wash { bounds, .. }
            | Self::Icon { bounds, .. }
            | Self::Monogram { bounds, .. }
            | Self::Spinner { bounds, .. }
            | Self::Strips { bounds, .. }
            | Self::Corners { bounds, .. } => (bounds.x, bounds.x + bounds.w.max(1)),
            Self::Image { bounds, clip, .. } => (
                bounds.x.max(clip.x),
                (bounds.x + bounds.w.max(1)).min(clip.x + clip.w),
            ),
            Self::Text {
                x,
                max_width,
                text,
                align_right,
                centred,
                ..
            } => {
                // Only the rasterizer knows true widths, but a character is never this wide.
                let wide = (text.chars().count() as i32 + 1).saturating_mul(4 * UNIT);
                if *align_right {
                    (x.saturating_sub(wide), *x)
                } else if *centred {
                    (x.saturating_sub(wide), x.saturating_add(wide))
                } else {
                    (*x, x.saturating_add(*max_width))
                }
            }
        }
    }

    /// This as seen from a row starting at `top`. What's drawn in a row depends on this and not
    /// on where the row stands, so a row that scrolls keeps its tile.
    pub fn on_row(&self, top: i32) -> Self {
        let mut paint = self.clone();
        match &mut paint {
            // A shape reaching well past the row on a side looks the same in it however far
            // it goes, so that far is left out: a page's sheet runs the height of the view,
            // and seen whole, every row under it looked new after each scroll.
            // With a corner at most half a line high and no shadow,
            // a whole row clears both the curve and the border. A pane
            // printing one line can reuse every tile along its sides.
            Self::Panel {
                bounds,
                radius: 0..=50,
                shadow: false,
                dashed: false,
                inset: false,
                ..
            }
            | Self::Corners {
                bounds,
                radius: 0..=50,
                ..
            } => {
                *bounds = beyond_the_row(*bounds, top, UNIT);
                bounds.y -= top;
            }
            Self::Panel {
                bounds,
                dashed: false,
                ..
            }
            | Self::Wash { bounds, .. }
            | Self::Hairline { bounds, .. }
            | Self::Corners { bounds, .. } => {
                *bounds = beyond_the_row(*bounds, top, ROW_REACH);
                bounds.y -= top;
            }
            Self::Panel { bounds, .. }
            | Self::Icon { bounds, .. }
            | Self::Monogram { bounds, .. }
            | Self::Spinner { bounds, .. }
            | Self::Strips { bounds, .. } => bounds.y -= top,
            Self::Image { bounds, clip, .. } => {
                // A clip that doesn't reach into the row makes no difference to it.
                let bottom = (clip.y + clip.h).min(top + UNIT);
                clip.y = clip.y.max(top);
                clip.h = bottom - clip.y;
                clip.y -= top;
                bounds.y -= top;
            }
            Self::Text { y, .. } => *y -= top,
        }
        paint
    }

    /// Paint units of the rows this touches, as (top, bottom).
    pub fn span(&self) -> (i32, i32) {
        match self {
            Self::Panel { bounds, shadow, .. } => {
                let reach = if *shadow { UNIT } else { 0 };
                (bounds.y - reach, bounds.y + bounds.h + reach)
            }
            Self::Hairline { bounds, .. }
            | Self::Wash { bounds, .. }
            | Self::Icon { bounds, .. }
            | Self::Monogram { bounds, .. }
            | Self::Spinner { bounds, .. }
            | Self::Strips { bounds, .. }
            | Self::Corners { bounds, .. } => (bounds.y, bounds.y + bounds.h.max(1)),
            Self::Image { bounds, clip, .. } => (
                bounds.y.max(clip.y),
                (bounds.y + bounds.h.max(1)).min(clip.y + clip.h),
            ),
            // Large text stands taller than its row.
            Self::Text { y, font, .. } if font.size > 100 => (*y - UNIT, *y + 2 * UNIT),
            Self::Text { y, .. } => (*y, *y + UNIT),
        }
    }

    /// Whether what this inks meets the open box from `(left, top)` to `(right, bottom)`, in
    /// paint units: not `reach` and `span`, which overstate for tiles. A panel with no fill
    /// inks only the four strips of its border, its inside open; corners ink the squares they
    /// fill back in; a shadow inks a band outside its panel; a line, or a border's strip,
    /// stands on its own place, one unit wide, so one lying along the box's edge, outside a
    /// box shrunk by a unit, isn't in it; words ink their row, and past it only where their
    /// size outgrows it; anything else its whole box. A card asks it of what's painted after
    /// it (`CardShown` in cellix, #185).
    pub fn inks_in(&self, (left, top, right, bottom): (i32, i32, i32, i32)) -> bool {
        let meets =
            |(l, t, r, b): (i32, i32, i32, i32)| l < right && r > left && t < bottom && b > top;
        let whole = |b: &Bounds| (b.x, b.y, b.x + b.w.max(1), b.y + b.h.max(1));
        // The four strips a unit wide just inside (l, t, r, b), or round it outside.
        let ring = |(l, t, r, b): (i32, i32, i32, i32), out: (i32, i32)| {
            let (across, down) = out;
            let (ol, ot, or, ob) = (l - across, t - down, r + across, b + down);
            if across == 0 && down == 0 {
                meets((l, t, r, t + 1))
                    || meets((l, b - 1, r, b))
                    || meets((l, t, l + 1, b))
                    || meets((r - 1, t, r, b))
            } else {
                meets((ol, ot, or, t))
                    || meets((ol, b, or, ob))
                    || meets((ol, t, l, b))
                    || meets((r, t, or, b))
            }
        };
        match self {
            Self::Panel {
                bounds,
                fill,
                border,
                shadow,
                ..
            } => {
                let at = whole(bounds);
                let inside = match (fill, border) {
                    (Some(_), _) => meets(at),
                    (None, Some(_)) => ring(at, (0, 0)),
                    (None, None) => false,
                };
                inside || *shadow && ring(at, (2 * UNIT, UNIT))
            }
            Self::Corners {
                bounds,
                radius,
                which,
                ..
            } => {
                // A corner's square is `radius` percent of a row high; across, as a row is
                // never more than four cells wide, four times as many units.
                let down = UNIT * i32::from(*radius) / 100;
                let across = 4 * down;
                let (l, t, r, b) = whole(bounds);
                [
                    (TOP_LEFT, l, t),
                    (TOP_RIGHT, r - across, t),
                    (BOTTOM_RIGHT, r - across, b - down),
                    (BOTTOM_LEFT, l, b - down),
                ]
                .into_iter()
                .any(|(flag, x, y)| which & flag != 0 && meets((x, y, x + across, y + down)))
            }
            // Along the top of its bounds, or down the left of an upright one.
            Self::Hairline { bounds, .. } if bounds.h > bounds.w => {
                meets((bounds.x, bounds.y, bounds.x + 1, bounds.y + bounds.h))
            }
            Self::Hairline { bounds, .. } => {
                meets((bounds.x, bounds.y, bounds.x + bounds.w.max(1), bounds.y + 1))
            }
            Self::Text { y, font, .. } => {
                // A glyph inks at most three quarters of its line, a row at the words' size:
                // only words past a third larger reach out of their row.
                let (l, r) = self.reach();
                let line = UNIT * i32::from(font.size) / 100;
                let over = (line * 3 / 4 - UNIT).max(0) / 2;
                meets((l, y - over, r, y + UNIT + over))
            }
            Self::Image { .. } => {
                let ((l, r), (t, b)) = (self.reach(), self.span());
                meets((l, t, r, b))
            }
            Self::Wash { bounds, .. }
            | Self::Icon { bounds, .. }
            | Self::Monogram { bounds, .. }
            | Self::Spinner { bounds, .. }
            | Self::Strips { bounds, .. } => meets(whole(bounds)),
        }
    }
}

#[cfg(test)]
mod inks {
    use super::*;

    /// The box a card two cells in from the left and a row down, eight across and three
    /// high, stands on, shrunk by a unit as `CardShown` asks.
    const CARD: (i32, i32, i32, i32) = (2 * UNIT + 1, UNIT + 1, 10 * UNIT - 1, 4 * UNIT - 1);

    fn panel(bounds: Bounds, fill: Option<Rgb>, border: Option<Rgb>, shadow: bool) -> Paint {
        Paint::Panel {
            bounds,
            radius: 0,
            fill,
            border,
            shadow,
            dashed: false,
            inset: false,
        }
    }

    const INK: Option<Rgb> = Some(Rgb(1, 2, 3));

    #[test]
    fn a_filled_panel_inks_its_box() {
        let over = panel(Bounds::cells(5.0, 2.0, 2.0, 1.0), INK, None, false);
        assert!(over.inks_in(CARD));
        let beside = panel(Bounds::cells(10.0, 1.0, 3.0, 3.0), INK, None, false);
        assert!(!beside.inks_in(CARD));
    }

    #[test]
    fn a_border_with_no_fill_inks_its_edges_only() {
        // A sheet round the card: open over it.
        let round = panel(Bounds::cells(0.0, 0.0, 20.0, 10.0), None, INK, false);
        assert!(!round.inks_in(CARD));
        // Its edges along the card's own: not in it.
        let along = panel(Bounds::cells(2.0, 1.0, 8.0, 3.0), None, INK, false);
        assert!(!along.inks_in(CARD));
        // A strip of it across the card's rows.
        let across = panel(Bounds::cells(0.0, 2.0, 20.0, 5.0), None, INK, false);
        assert!(across.inks_in(CARD));
        let neither = panel(Bounds::cells(5.0, 2.0, 2.0, 1.0), None, None, false);
        assert!(!neither.inks_in(CARD));
    }

    #[test]
    fn a_shadow_inks_round_its_panel() {
        // A panel with no fill a cell right of the card, its shadow over the card's edge.
        let near = panel(Bounds::cells(11.0, 1.0, 3.0, 3.0), None, None, true);
        assert!(near.inks_in(CARD));
        let far = panel(Bounds::cells(14.0, 1.0, 3.0, 3.0), None, None, true);
        assert!(!far.inks_in(CARD));
    }

    #[test]
    fn corners_ink_their_squares_only() {
        let corners = |bounds, which| Paint::Corners {
            bounds,
            radius: 25,
            color: Rgb(0, 0, 0),
            which,
        };
        // The sheet's corners, far from the card.
        let sheet = Bounds::cells(0.0, 0.0, 20.0, 10.0);
        assert!(!corners(sheet, TOP_LEFT | TOP_RIGHT | BOTTOM_LEFT | BOTTOM_RIGHT).inks_in(CARD));
        // The card's own lower right corner filled back in from a box ending with it.
        let ending = Bounds::cells(0.0, 0.0, 10.0, 4.0);
        assert!(corners(ending, BOTTOM_RIGHT).inks_in(CARD));
        assert!(!corners(ending, TOP_LEFT).inks_in(CARD));
    }

    #[test]
    fn a_line_on_the_cards_edge_is_not_in_it_and_one_across_it_is() {
        let line = |bounds| Paint::Hairline {
            bounds,
            color: Rgb(0, 0, 0),
        };
        // A rule at the card's top row, and an edge down its left.
        assert!(!line(Bounds::cells(0.0, 1.0, 20.0, 0.0)).inks_in(CARD));
        assert!(!line(Bounds::cells(2.0, 0.0, 0.0, 6.0)).inks_in(CARD));
        assert!(line(Bounds::cells(0.0, 2.0, 20.0, 0.0)).inks_in(CARD));
        assert!(line(Bounds::cells(6.0, 0.0, 0.0, 6.0)).inks_in(CARD));
    }

    #[test]
    fn words_ink_their_row_and_large_ones_past_it() {
        let words = |y: f32, size: u8| Paint::Text {
            x: units(3.0),
            y: units(y),
            max_width: units(4.0),
            text: "+".into(),
            color: Rgb(0, 0, 0),
            font: Font {
                size,
                ..Font::default()
            },
            align_right: false,
            centred: false,
            underline: false,
            span_centred: false,
        };
        assert!(words(2.0, 100).inks_in(CARD));
        // On the row over the card: a group's heading at 125 stays in it.
        assert!(!words(0.0, 100).inks_in(CARD));
        assert!(!words(0.0, 125).inks_in(CARD));
        assert!(words(0.0, 200).inks_in(CARD));
    }

    #[test]
    fn a_picture_icons_and_washes_ink_their_box() {
        let picture = Paint::Image {
            bounds: Bounds::cells(4.0, 2.0, 2.0, 1.0),
            clip: Bounds::cells(0.0, 0.0, 20.0, 10.0),
            bitmap: Bitmap {
                id: 1,
                width: 1,
                height: 1,
                kind: Pixels::Coverage,
                pixels: Arc::new(vec![255]),
            },
            color: Rgb(0, 0, 0),
        };
        assert!(picture.inks_in(CARD));
        let icon = Paint::Icon {
            bounds: Bounds::cells(9.5, 3.5, 1.0, 1.0),
            icon: Icon::Close,
            color: Rgb(0, 0, 0),
        };
        assert!(icon.inks_in(CARD));
        let wash = Paint::Wash {
            bounds: Bounds::cells(10.0, 0.0, 2.0, 1.0),
            radius: 0,
            color: Rgb(0, 0, 0),
            alpha: 40,
            border: None,
        };
        assert!(!wash.inks_in(CARD));
    }
}
