//! Between a paper's source and the PDF built from it (1.107), by the map LaTeX writes beside
//! the PDF. The server reads the map; a window names a line of a document or a place on a page.

use serde::{Deserialize, Serialize};

use crate::state::ObjectId;

/// First window that can ask.
pub const SINCE: u16 = 107;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Press {
    /// Where the act's document's line came out, counting from one.
    Line(u32),
    /// The source of a place on the act's PDF: its page counting from zero, and points from
    /// the page's top left.
    At { page: u32, x: f32, y: f32 },
    #[serde(other)]
    Unknown,
}

/// A place on a PDF to show, in points from its page's top.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    pub id: ObjectId,
    pub page: u32,
    pub y: f32,
}
