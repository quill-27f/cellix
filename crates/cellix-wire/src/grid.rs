//! Frames made from grids and grids made from frames. `encode` takes the change from one
//! grid to the next; `apply` makes the client's grid equal the server's, field for field.
//! `Sender` and `Mirror` number them, per client, on either side.

use std::collections::HashMap;

use cellix_render::{Bounds, Cell, Grid, GridParts, Paint, Style};

use crate::frames::{BitmapHead, CellRun, Frame, GridMeta, PaintEdit, ScrollHint};
use crate::ledger;

/// Why a frame couldn't be applied. The client then asks for a whole one (`ClientMsg::Redraw`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApplyError {
    /// The frame applies to another grid than the one held.
    Base { want: u64, have: u64 },
    /// It changes a grid of another size.
    Size,
    /// A run, a style, a scroll or a paint range reaches past what there is.
    Range,
    /// It names a picture that never came.
    Missing(u64),
}

impl std::fmt::Display for ApplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Base { want, have } => write!(f, "a frame for grid {want} came to grid {have}"),
            Self::Size => write!(f, "a frame for a grid of another size"),
            Self::Range => write!(f, "a frame reaching past its grid"),
            Self::Missing(id) => write!(f, "a frame naming picture {id}, which never came"),
        }
    }
}

impl std::error::Error for ApplyError {}

/// The grid a frame with `base` 0 applies to: blank, of `size`.
pub fn blank((width, height): (u16, u16)) -> Grid {
    Grid::new(width, height, Style::default())
}

/// Whether a scroll hint moves anything that stays in view, in a grid of `size`.
fn moves((width, height): (u16, u16), hint: &ScrollHint) -> bool {
    let area = hint.area;
    hint.rows != 0
        && area.h > 0
        && area.w > 0
        && area.bottom() <= height
        && area.right() <= width
        && hint.rows.unsigned_abs() < u32::from(area.h)
}

/// Moves the cells and paint in a scroll hint's area by its rows, as both sides do before a
/// frame's runs: up when `rows` is positive. Only the area's columns move, unlike a
/// terminal's scroll region, so a sidebar beside a scrolled file isn't sent again. The rows
/// left behind hold a cell no real one matches, so the frame's runs fill them.
pub fn shift(grid: &mut Grid, hint: &ScrollHint) {
    let area = hint.area;
    if !moves((grid.width(), grid.height()), hint) {
        return;
    }
    let mut parts = std::mem::replace(grid, blank((0, 0))).into_parts();
    let width = usize::from(parts.width);
    let (left, right) = (usize::from(area.x), usize::from(area.right()));
    let (top, bottom) = (usize::from(area.y), usize::from(area.bottom()));
    let n = hint.rows.unsigned_abs() as usize;
    let cells = &mut parts.cells;
    let unknown = Cell {
        symbol: "\u{fffe}".into(),
        style: Style::default(),
    };
    if hint.rows > 0 {
        for y in top..bottom - n {
            let (to, from) = cells.split_at_mut((y + n) * width);
            to[y * width + left..y * width + right].clone_from_slice(&from[left..right]);
        }
        for y in bottom - n..bottom {
            cells[y * width + left..y * width + right].fill(unknown.clone());
        }
    } else {
        for y in (top + n..bottom).rev() {
            let (from, to) = cells.split_at_mut(y * width);
            let start = (y - n) * width;
            to[left..right].clone_from_slice(&from[start + left..start + right]);
        }
        for y in top..top + n {
            cells[y * width + left..y * width + right].fill(unknown.clone());
        }
    }
    *grid = Grid::from_parts(parts);
    grid.scroll_paint(area, hint.rows);
}

fn meta(parts: GridParts) -> GridMeta {
    GridMeta {
        cursor: parts.cursor,
        caret: parts.caret,
        bands: parts.bands,
        edge: parts.edge,
        roomy: parts.roomy,
        row_air: parts.row_air,
        foot: parts.foot,
        row_bands: parts.row_bands,
        turn: parts.turn,
        spinning: parts.spinning,
        turning: parts.turning,
        kept: parts.kept,
        cursor_shape: parts.cursor_shape,
        cursor_blinks: parts.cursor_blinks,
        term_cursors: parts.term_cursors,
        blinking: parts.blinking,
        blinked: parts.blinked,
    }
}

/// One paint item as the wire carries it: MessagePack with named fields, as every message.
fn paint_value(paint: &Paint) -> rmpv::Value {
    rmp_serde::to_vec_named(paint)
        .ok()
        .and_then(|bytes| rmpv::decode::read_value(&mut &bytes[..]).ok())
        .unwrap_or(rmpv::Value::Nil)
}

/// What stands in for a paint item this side can't read: it draws nothing, and keeps the
/// list's places, which later frames count by.
fn nothing() -> Paint {
    Paint::Strips {
        bounds: Bounds::default(),
        strips: Vec::new(),
    }
}

/// A paint item from the wire, or `nothing` where it's of a kind a newer server draws.
fn paint_from(value: &rmpv::Value) -> Paint {
    let mut bytes = Vec::new();
    if rmpv::encode::write_value(&mut bytes, value).is_err() {
        return nothing();
    }
    rmp_serde::from_slice(&bytes).unwrap_or_else(|_| nothing())
}

/// The frame that takes `base` to `next`, moving `base`'s rows by `scroll` first, and the
/// pictures to send before it, with their bytes. `seq` is left 0 for the caller to number;
/// `base` is 0 where the sizes differ and the frame starts from `blank`, else 1, for the
/// caller to set to the base's number (`Sender` does both).
pub fn encode(
    base: &Grid,
    next: &Grid,
    scroll: Option<ScrollHint>,
    sent: &mut ledger::Sent,
) -> (Frame, Vec<BitmapHead>) {
    let size = (next.width(), next.height());
    let same = (base.width(), base.height()) == size;
    let scroll = scroll.filter(|hint| same && moves(size, hint));
    let shifted;
    let from: &Grid = if !same {
        shifted = blank(size);
        &shifted
    } else if let Some(hint) = &scroll {
        let mut grid = base.clone();
        shift(&mut grid, hint);
        shifted = grid;
        &shifted
    } else {
        base
    };

    let mut styles = Vec::new();
    let mut style_at: HashMap<Style, u16> = HashMap::new();
    let mut runs = Vec::new();
    for run in next.diff(from) {
        let row = next.row(run.y);
        let cells = row[run.x as usize..(run.x + run.len) as usize]
            .iter()
            .map(|cell| {
                let at = *style_at.entry(cell.style).or_insert_with(|| {
                    styles.push(cell.style);
                    u16::try_from(styles.len() - 1).unwrap_or(u16::MAX)
                });
                (cell.symbol.clone(), at)
            })
            .collect();
        runs.push(CellRun {
            x: run.x,
            y: run.y,
            cells,
        });
    }

    let (old, new) = (&from.paint, &next.paint);
    let front = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let room = old.len().min(new.len()) - front;
    let back = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take(room)
        .take_while(|(a, b)| a == b)
        .count();
    let put = new[front..new.len() - back]
        .iter()
        .map(paint_value)
        .collect();
    let paint = PaintEdit {
        keep_front: front as u32,
        keep_back: back as u32,
        put,
    };

    let (was, now) = (meta(from.meta_parts()), meta(next.meta_parts()));
    let meta = (was != now).then_some(now);

    let heads = sent.name(new.iter().filter_map(|paint| match paint {
        Paint::Image { bitmap, .. } => Some(bitmap),
        _ => None,
    }));
    let frame = Frame {
        seq: 0,
        base: u64::from(same),
        size,
        scroll,
        styles,
        runs,
        paint,
        regions: (from.regions() != next.regions()).then(|| next.regions().to_vec()),
        meta,
        dialog: None,
    };
    (frame, heads)
}

/// Takes `grid` to the one `frame` was made from, field for field: from `blank` where
/// `frame.base` is 0, else from `grid` as it is, which must be the frame's base. A frame that
/// doesn't fit leaves `grid` as it was.
pub fn apply(grid: &mut Grid, frame: Frame, held: &ledger::Held) -> Result<(), ApplyError> {
    let size = frame.size;
    let (width, height) = size;
    let whole = frame.base == 0;
    if !whole && (grid.width(), grid.height()) != size {
        return Err(ApplyError::Size);
    }
    if frame
        .scroll
        .is_some_and(|hint| whole || !moves(size, &hint))
    {
        return Err(ApplyError::Range);
    }
    for run in &frame.runs {
        let fits = run.y < height && usize::from(run.x) + run.cells.len() <= usize::from(width);
        let styled = run
            .cells
            .iter()
            .all(|(_, style)| usize::from(*style) < frame.styles.len());
        if !fits || !styled {
            return Err(ApplyError::Range);
        }
    }
    // A scroll can discard paint. Check the ranges against the shifted grid, keeping
    // the original intact until the frame and its pictures have passed every check.
    let shifted = frame.scroll.map(|hint| {
        let mut next = grid.clone();
        shift(&mut next, &hint);
        next
    });
    let kept = if whole {
        0
    } else {
        shifted.as_ref().unwrap_or(grid).paint.len()
    };
    let (front, back) = (
        frame.paint.keep_front as usize,
        frame.paint.keep_back as usize,
    );
    if front.saturating_add(back) > kept {
        return Err(ApplyError::Range);
    }
    let base_regions = if whole {
        &[][..]
    } else {
        shifted.as_ref().unwrap_or(grid).regions()
    };
    let regions = frame.regions.as_deref().unwrap_or(base_regions);
    let len = front + back + frame.paint.put.len();
    if regions.iter().any(|r| {
        r.paint.0 > r.paint.1
            || r.paint.1 as usize > len
            || r.bounds.w <= 0
            || r.bounds.h <= 0
            || r.bounds.x.checked_add(r.bounds.w).is_none()
            || r.bounds.y.checked_add(r.bounds.h).is_none()
    }) {
        return Err(ApplyError::Range);
    }
    let mut put: Vec<Paint> = frame.paint.put.iter().map(paint_from).collect();
    for paint in &mut put {
        if let Paint::Image { bitmap, .. } = paint {
            let held = held.get(bitmap.id).ok_or(ApplyError::Missing(bitmap.id))?;
            bitmap.pixels = held.pixels.clone();
        }
    }

    if whole {
        *grid = blank(size);
    } else if let Some(next) = shifted {
        *grid = next;
    }
    let mut parts = std::mem::replace(grid, blank((0, 0))).into_parts();
    for run in frame.runs {
        let start = usize::from(run.y) * usize::from(width) + usize::from(run.x);
        for (at, (symbol, style)) in run.cells.into_iter().enumerate() {
            parts.cells[start + at] = Cell {
                symbol,
                style: frame.styles[usize::from(style)],
            };
        }
    }
    let tail = parts.paint.split_off(parts.paint.len() - back);
    parts.paint.truncate(front);
    parts.paint.extend(put);
    parts.paint.extend(tail);
    if let Some(regions) = frame.regions {
        parts.regions = regions;
    }
    if let Some(meta) = frame.meta {
        parts.cursor = meta.cursor;
        parts.caret = meta.caret;
        parts.bands = meta.bands;
        parts.edge = meta.edge;
        parts.roomy = meta.roomy;
        parts.row_air = meta.row_air;
        parts.foot = meta.foot;
        parts.row_bands = meta.row_bands;
        parts.turn = meta.turn;
        parts.spinning = meta.spinning;
        parts.turning = meta.turning;
        parts.kept = meta.kept;
        parts.cursor_shape = meta.cursor_shape;
        parts.cursor_blinks = meta.cursor_blinks;
        parts.term_cursors = meta.term_cursors;
        parts.blinking = meta.blinking;
        parts.blinked = meta.blinked;
    }
    *grid = Grid::from_parts(parts);
    Ok(())
}

/// The server's side of one client's frames: the last grid sent, and its number.
#[derive(Debug, Default)]
pub struct Sender {
    last: Option<Grid>,
    seq: u64,
}

impl Sender {
    pub fn new() -> Self {
        Self::default()
    }

    /// The frame from the last grid sent to `next`, numbered, with the pictures to send
    /// before it; none when nothing changed. Send `sent.take_forget()` before the pictures,
    /// the pictures before the frame.
    pub fn frame(
        &mut self,
        next: &Grid,
        scroll: Option<ScrollHint>,
        sent: &mut ledger::Sent,
    ) -> Option<(Frame, Vec<BitmapHead>)> {
        self.make_frame(std::borrow::Cow::Borrowed(next), scroll, sent)
    }

    /// Keep a freshly drawn grid as the next base without copying its cells
    /// and paint. The caller has finished with it once the frame is made.
    pub fn frame_owned(
        &mut self,
        next: Grid,
        scroll: Option<ScrollHint>,
        sent: &mut ledger::Sent,
    ) -> Option<(Frame, Vec<BitmapHead>)> {
        self.make_frame(std::borrow::Cow::Owned(next), scroll, sent)
    }

    fn make_frame(
        &mut self,
        next: std::borrow::Cow<'_, Grid>,
        scroll: Option<ScrollHint>,
        sent: &mut ledger::Sent,
    ) -> Option<(Frame, Vec<BitmapHead>)> {
        let from_blank = self.last.is_none();
        let base = self
            .last
            .take()
            .unwrap_or_else(|| blank((next.width(), next.height())));
        // A whole frame moves nothing first.
        let scroll = scroll.filter(|_| !from_blank);
        let (mut frame, heads) = encode(&base, &next, scroll, sent);
        let unchanged = frame.base != 0
            && frame.scroll.is_none()
            && frame.runs.is_empty()
            && frame.meta.is_none()
            && frame.regions.is_none()
            && frame.paint.put.is_empty()
            && (frame.paint.keep_front + frame.paint.keep_back) as usize == base.paint.len();
        if !from_blank && unchanged {
            self.last = Some(base);
            return None;
        }
        self.seq += 1;
        frame.seq = self.seq;
        frame.base = if from_blank || frame.base == 0 {
            0
        } else {
            self.seq - 1
        };
        self.last = Some(next.into_owned());
        Some((frame, heads))
    }

    /// The next frame is whole, from a blank grid: for a client that's new or asked for one
    /// (`ClientMsg::Redraw`, after which `Sent::clear` too).
    pub fn restart(&mut self) {
        self.last = None;
    }

    /// The number of the last frame made.
    pub fn seq(&self) -> u64 {
        self.seq
    }
}

/// A client's copy of the server's grid, and the number of the last frame applied.
#[derive(Debug)]
pub struct Mirror {
    grid: Grid,
    seq: u64,
}

impl Default for Mirror {
    fn default() -> Self {
        Self {
            grid: blank((0, 0)),
            seq: 0,
        }
    }
}

impl Mirror {
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies a frame, which must be whole or for the grid held, and returns its number for
    /// `ClientMsg::Ack`. On an error the grid is as it was, and the client asks for a whole
    /// frame (`ClientMsg::Redraw`).
    pub fn apply(&mut self, frame: Frame, held: &ledger::Held) -> Result<u64, ApplyError> {
        if frame.base != 0 && frame.base != self.seq {
            return Err(ApplyError::Base {
                want: frame.base,
                have: self.seq,
            });
        }
        let seq = frame.seq;
        apply(&mut self.grid, frame, held)?;
        self.seq = seq;
        Ok(seq)
    }

    pub fn grid(&self) -> &Grid {
        &self.grid
    }

    pub fn seq(&self) -> u64 {
        self.seq
    }
}
