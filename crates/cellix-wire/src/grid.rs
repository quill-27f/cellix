//! Frames made from grids and grids made from frames.

use cellix_render::{Grid, Style};

use crate::frames::{BitmapHead, Frame, ScrollHint};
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

/// The frame that takes `base` to `next`, moving `base`'s rows by `scroll` first, and the
/// pictures to send before it, with their bytes. `seq` is left 0 for the caller to number;
/// `base` is 0 where the sizes differ and the frame starts from `blank`, else 1, for the
/// caller to set to the base's number.
pub fn encode(
    _base: &Grid,
    _next: &Grid,
    _scroll: Option<ScrollHint>,
    _sent: &mut ledger::Sent,
) -> (Frame, Vec<BitmapHead>) {
    todo!("chunk A step 2")
}

/// Takes `grid` to the one `frame` was made from, field for field: from `blank` where
/// `frame.base` is 0, else from `grid` as it is, which must be the frame's base.
pub fn apply(_grid: &mut Grid, _frame: Frame, _held: &ledger::Held) -> Result<(), ApplyError> {
    todo!("chunk A step 2")
}
