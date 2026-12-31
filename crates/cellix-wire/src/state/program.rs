//! A program in a terminal pane, as data (#115 step 4): the rows of its screen and history as
//! runs of styled text, with colours as the program named them, so the window that draws them
//! picks what each looks like in its own theme, with the head that says how they're numbered
//! and what else the window draws. See `docs/plans/client-drawing.md` §8.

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

/// A program's head: all a window needs besides its lines, sent whole when any of it changes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head {
    /// Its screen, as the window that sizes it last set it.
    pub columns: u16,
    pub rows: u16,
    /// How its lines are numbered: the screen's top row is line `base`, the `history` lines
    /// above it count down to `base - history`. A line keeps its number as it scrolls into
    /// history until `epoch` changes, and then every line held of it goes.
    pub epoch: u32,
    pub base: u32,
    pub history: u32,
    /// On the alternate screen, which keeps no history: the wheel goes to the program.
    #[serde(default, skip_serializing_if = "is_false")]
    pub alternate: bool,
    /// Where its cursor is, on the screen, unless it hid it.
    pub cursor: Option<Cursor>,
    /// It takes the mouse: presses, drags and the wheel go to it rather than selecting.
    #[serde(default, skip_serializing_if = "is_false")]
    pub mouse: bool,
    /// What it calls itself (OSC 0 and 2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Bells it has rung: a window rings each one it sees the count rise by.
    #[serde(default, skip_serializing_if = "is_zero32")]
    pub bells: u32,
    /// It has ended, its last screen kept.
    #[serde(default, skip_serializing_if = "is_false")]
    pub exited: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<Box<Conversation>>,
    /// It stopped without finishing, or a browser couldn't start, and can be brought back
    /// (1.107).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<Box<Stopped>>,
    /// What its agent is asking the person, as the line over its first row says it (1.107).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asking: Option<String>,
}

/// The card over a program that stopped: why, and its buttons, the first the answer. A press
/// names the button (`Action::Revive`), and holds only while the card is as it was shown.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stopped {
    pub title: String,
    pub detail: String,
    pub buttons: Vec<String>,
    /// It may be running somewhere: a press asks first, and none is drawn as the one to press.
    #[serde(default, skip_serializing_if = "is_false")]
    pub asks: bool,
}

/// Recent messages and the shared input of an ACP session (1.101). The window
/// wraps these for its own pane and fonts. Offsets in the draft are UTF-8 bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversation {
    pub folder: String,
    pub status: Vec<String>,
    pub ended: bool,
    pub can_stop: bool,
    pub entries: Vec<Entry>,
    pub earlier: bool,
    pub draft: String,
    pub anchor: u32,
    pub caret: u32,
    pub partial_draft: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controls: Option<Controls>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission: Option<Box<Permission>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edits: Vec<Edit>,
    /// A specific prompt that can now be sent without its checkpoint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_without: Option<u64>,
}

/// A write Cellix actually made. The server alone keeps the original file.
/// The entry is a position in the recent conversation, never an action target.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    pub id: u64,
    pub entry: u32,
    pub path: String,
    pub preview: Vec<(char, String)>,
    pub decision: Option<String>,
}

/// An agent supplies option identifiers, never the meaning of the buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Choice {
    Allow,
    AlwaysAllow,
    Deny,
    AlwaysDeny,
}

impl Choice {
    pub fn grants(self) -> bool {
        matches!(self, Self::Allow | Self::AlwaysAllow)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Allow => "Allow",
            Self::AlwaysAllow => "Always Allow",
            Self::Deny => "Deny",
            Self::AlwaysDeny => "Always Deny",
        }
    }
}

/// What the pending tool call would do. Lines are logical lines before
/// wrapping. An edit's optional diff follows its required summary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Permission {
    pub request: String,
    pub heading: String,
    pub claim: Option<String>,
    pub lines: Vec<String>,
    /// Lines supplied by Cellix as a named field, never inferred from the command.
    pub keyed: Vec<u32>,
    pub marks: Vec<(u32, String)>,
    pub required: u32,
    pub detail: String,
    pub warning: Option<String>,
    pub choices: Vec<Choice>,
}

/// Only a session the window is watching can take a press. It chooses the
/// command or sign-in method itself. No credentials travel in the head.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Controls {
    pub generation: u64,
    pub attached: Vec<String>,
    pub sign_in: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AcpPress {
    Restart,
    SignIn {
        index: u32,
        label: String,
    },
    Attach {
        document: super::ObjectId,
        path: String,
    },
    Remove(String),
    SendWithout {
        hold: u64,
        ms: u32,
    },
    Review {
        edit: u64,
        keep: bool,
        ms: u32,
    },
    Answer {
        request: String,
        choice: Choice,
        /// Logical lines the window read in full before lighting Allow.
        read: u32,
        /// Time the button stood where it was pressed.
        ms: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Entry {
    User(String),
    Reply(String),
    Thought(String),
    Note(String),
    Error(String),
    Tool {
        title: String,
        state: Progress,
        output: String,
    },
    Plan(Vec<(Progress, String)>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Progress {
    Waiting,
    Active,
    Asking,
    Completed,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    pub column: u16,
    pub row: u16,
    pub shape: Shape,
    pub blinks: bool,
}

/// The cursor's shape as the program asked for it (DECSCUSR).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shape {
    #[default]
    Block,
    Bar,
    Underline,
    /// A newer peer's: drawn as a block.
    #[serde(other)]
    Unknown,
}

/// Line `at` of a program, as `Head` numbers them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub at: u32,
    pub row: Row,
}

/// Where Find found the words, on line `line` from `column`, `columns` wide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub line: u32,
    pub column: u16,
    pub columns: u16,
}

/// A picture the program showed (kitty graphics, OSC 7501), its bitmap sent once as a
/// `ServerMsg::Bitmap`, placed at a line and column, `columns` by `rows` cells. One whose
/// bitmap isn't sent, as bigger than the window's budget for pictures, says why.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Placed {
    pub bitmap: u64,
    pub line: u32,
    pub column: u16,
    pub columns: f32,
    pub rows: f32,
    /// Where it starts within its first cell, as parts of a cell.
    pub offset: (f32, f32),
    /// Under the text when below zero.
    pub layer: i32,
    /// Why its bitmap isn't sent, which the window says in its place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub withheld: Option<String>,
}

fn is_zero32(n: &u32) -> bool {
    *n == 0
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
