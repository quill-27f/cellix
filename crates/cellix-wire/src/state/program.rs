//! A program in a terminal pane, as data (#115 step 4): the rows of its screen and history as
//! runs of styled text, with colours as the program named them, so the window that draws them
//! picks what each looks like in its own theme. See `docs/plans/client-drawing.md` §8.

use serde::{Deserialize, Serialize};

/// A colour as the program asked for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Colour {
    /// The terminal's own for that place: its text colour for text, its ground for a
    /// background.
    #[default]
    Default,
    /// The terminal's dim text colour.
    Dim,
    /// One of the 256: the sixteen, the cube and the greys.
    Indexed(u8),
    Rgb(u8, u8, u8),
}

/// What a run of cells looks like, beyond its colours.
pub mod flags {
    pub const BOLD: u16 = 1;
    pub const DIM: u16 = 1 << 1;
    pub const ITALIC: u16 = 1 << 2;
    pub const UNDERLINE: u16 = 1 << 3;
    pub const DOUBLE_UNDERLINE: u16 = 1 << 4;
    pub const UNDERCURL: u16 = 1 << 5;
    pub const DOTTED_UNDERLINE: u16 = 1 << 6;
    pub const DASHED_UNDERLINE: u16 = 1 << 7;
    pub const STRIKE: u16 = 1 << 8;
    pub const INVERSE: u16 = 1 << 9;
    pub const HIDDEN: u16 = 1 << 10;
    pub const ALL_UNDERLINES: u16 =
        UNDERLINE | DOUBLE_UNDERLINE | UNDERCURL | DOTTED_UNDERLINE | DASHED_UNDERLINE;
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CellStyle {
    #[serde(default, skip_serializing_if = "is_default")]
    pub fg: Colour,
    #[serde(default, skip_serializing_if = "is_default")]
    pub bg: Colour,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub flags: u16,
    /// The underline's own colour, where the program gave one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub underline: Option<Colour>,
    /// Where the text links to (OSC 8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

impl CellStyle {
    pub fn has(&self, flag: u16) -> bool {
        self.flags & flag != 0
    }
}

/// Cells of one style, left to right. Each char of `text` is a cell, two columns wide in a
/// wide run; a mark that joins the char before it (a combining accent, a variation selector)
/// is in `marks` with the index of its cell in the run.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Span {
    pub text: String,
    #[serde(default, skip_serializing_if = "is_plain")]
    pub style: CellStyle,
    #[serde(default, skip_serializing_if = "is_false")]
    pub wide: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<(u16, String)>,
}

impl Span {
    /// Columns it takes.
    pub fn columns(&self) -> usize {
        self.text.chars().count() * if self.wide { 2 } else { 1 }
    }
}

/// One row of a program's screen or history, from its first column; cells after its spans are
/// blank in the terminal's own colours.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Row {
    pub spans: Vec<Span>,
}

impl Row {
    /// The cell at `column`: its span, the index of its cell there, and whether `column` is
    /// a wide cell's right half.
    pub fn cell(&self, column: usize) -> Option<(&Span, usize, bool)> {
        let mut at = 0;
        for span in &self.spans {
            let columns = span.columns();
            if column < at + columns {
                let width = if span.wide { 2 } else { 1 };
                let offset = column - at;
                return Some((span, offset / width, offset % width == 1));
            }
            at += columns;
        }
        None
    }

    /// The row's text, a wide cell's right half left out, marks after their cells.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for span in &self.spans {
            for (i, c) in span.text.chars().enumerate() {
                text.push(c);
                for (_, mark) in span.marks.iter().filter(|(at, _)| usize::from(*at) == i) {
                    text.push_str(mark);
                }
            }
        }
        text
    }
}

fn is_default(colour: &Colour) -> bool {
    *colour == Colour::Default
}

fn is_zero(n: &u16) -> bool {
    *n == 0
}

fn is_false(b: &bool) -> bool {
    !b
}

fn is_plain(style: &CellStyle) -> bool {
    *style == CellStyle::default()
}
