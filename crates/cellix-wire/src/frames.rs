//! A frame: the change from the last grid sent to a client to the one just drawn for it.
//! `grid::encode` makes one and `grid::apply` makes the client's grid equal the server's.

use std::sync::Arc;

use cellix_render::{Blinked, Bounds, Cell, CursorShape, Pixels, Rect, Rgb, Style, TermCursor};
use compact_str::CompactString;
use serde::{Deserialize, Serialize};

/// Rows that moved: both sides move the base's rows and paint in `area` by `rows` (up when
/// positive, as `Grid::scroll_rows`) before the rest of the frame applies, so a scroll sends
/// only what came into view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScrollHint {
    pub area: Rect,
    pub rows: i32,
}

/// Changed cells on one row, from `x` on: each its symbol and an index into the frame's
/// style table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellRun {
    pub x: u16,
    pub y: u16,
    pub cells: Vec<(CompactString, u16)>,
}

/// The paint list's change: the first `keep_front` and last `keep_back` items of the base
/// stay, and `put` stands between them. Each of `put` is a `Paint`, decoded one by one, so a
/// kind of paint a newer server draws costs that item and not the frame.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PaintEdit {
    pub keep_front: u32,
    pub keep_back: u32,
    pub put: Vec<rmpv::Value>,
}

/// Every part of a grid but its size, cells and paint, when any of them changed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridMeta {
    pub cursor: Option<(u16, u16)>,
    pub caret: Option<Bounds>,
    pub bands: Vec<u16>,
    pub edge: Option<Rgb>,
    pub roomy: bool,
    pub row_air: u16,
    pub foot: u16,
    pub row_bands: Option<(u16, Vec<u16>)>,
    pub turn: Option<u8>,
    pub spinning: bool,
    pub turning: Vec<(u16, u16)>,
    pub kept: Vec<((usize, usize), (u16, u16))>,
    pub cursor_shape: CursorShape,
    pub cursor_blinks: bool,
    pub term_cursors: Vec<TermCursor>,
    pub blinking: Vec<(u16, u16, Cell, Cell)>,
    pub blinked: Option<Blinked>,
}

/// The change from the grid numbered `base` to the one numbered `seq`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub seq: u64,
    /// The frame this one applies to; 0 means a blank grid of `size`.
    pub base: u64,
    /// Columns and rows.
    pub size: (u16, u16),
    pub scroll: Option<ScrollHint>,
    /// This frame's style table, which `runs` index.
    pub styles: Vec<Style>,
    pub runs: Vec<CellRun>,
    pub paint: PaintEdit,
    /// Omitted for an unchanged list, including every terminal-only grid.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "read_regions"
    )]
    pub regions: Option<Vec<cellix_render::Region>>,
    /// None means unchanged.
    pub meta: Option<GridMeta>,
    /// The dialog placement this frame draws, if it draws one: the same number while its
    /// buttons stay where they are. A window counts how long it has shown it (`ClientMsg::Seen`)
    /// (1.27).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialog: Option<u64>,
}

/// A remote writer may send one channel of an opaque neutral RGBA
/// picture from 1.107. Only Grey appears on the wire. The local hint
/// lets the writer, rather than the server loop, examine the pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BitmapEncoding {
    #[default]
    Original,
    #[serde(skip)]
    TryGrey,
    Grey,
}

impl BitmapEncoding {
    fn original(&self) -> bool {
        *self != Self::Grey
    }
}

/// A picture's header. Its bytes travel after it in a frame of their own (`frame::BYTES`),
/// deflated if `deflated`; `bytes` holds them on either side and isn't part of the message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BitmapHead {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub kind: Pixels,
    pub deflated: bool,
    #[serde(default, skip_serializing_if = "BitmapEncoding::original")]
    pub encoding: BitmapEncoding,
    #[serde(skip)]
    pub bytes: Arc<Vec<u8>>,
}

impl BitmapHead {
    pub fn for_minor(&mut self, minor: u16) {
        if minor >= 107 && self.kind == Pixels::Rgba && !self.deflated {
            self.encoding = BitmapEncoding::TryGrey;
        }
    }

    /// Check the expanded length as well as the single channel length.
    pub(crate) fn grey_len(&self) -> Option<usize> {
        let n = self.width.checked_mul(self.height)?;
        (self.kind == Pixels::Rgba && n > 0 && n <= crate::MAX_FRAME / 4).then_some(n as usize)
    }

    pub(crate) fn packed(&self) -> Option<Self> {
        if self.deflated {
            return None;
        }
        let mut encoding = self.encoding;
        let mut bytes = self.bytes.as_slice();
        let grey;
        if encoding == BitmapEncoding::TryGrey {
            encoding = BitmapEncoding::Original;
            let (rgba, _) = bytes.as_chunks::<4>();
            if self.grey_len().is_some_and(|n| n * 4 == bytes.len())
                && rgba
                    .iter()
                    .all(|p| p[3] == 255 && p[0] == p[1] && p[1] == p[2])
            {
                grey = rgba.iter().map(|p| p[0]).collect::<Vec<_>>();
                bytes = &grey;
                encoding = BitmapEncoding::Grey;
            }
        }
        Some(Self {
            deflated: true,
            encoding,
            bytes: Arc::new(crate::deflate(bytes).ok()?),
            ..self.clone()
        })
    }
}

/// Future controls can carry new payloads. An older client can still paint
/// their cells and ink, and understands the other regions on the same grid.
fn read_regions<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<Option<Vec<cellix_render::Region>>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Item {
        Known(cellix_render::Region),
        Other(serde::de::IgnoredAny),
    }
    let items = Option::<Vec<Item>>::deserialize(input)?;
    Ok(items.map(|all| {
        all.into_iter()
            .filter_map(|item| match item {
                Item::Known(r) => Some(r),
                Item::Other(_) => None,
            })
            .collect()
    }))
}
