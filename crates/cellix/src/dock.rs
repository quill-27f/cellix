//! The side pane. Agents and shells run here in a real terminal, beside the file, so working
//! with one doesn't mean leaving the other. The program is the real one, on a real PTY, and
//! it updates itself: nothing here knows what Claude Code looks like.

use std::cell::Cell;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};

pub(crate) use cellix_components::links::place_in;
pub use cellix_components::links::places_in;

use alacritty_terminal::event::{Event as TermEvent, EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{
    Color, CursorShape, CursorStyle, NamedColor, Processor, Rgb as TermRgb,
};
use cellix_input::{Key, KeyEvent, MouseKind};
use cellix_render::{Bitmap, Bounds, Grid, Icon, Paint, Rect, Rgb, Style};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::hold::Held;
use crate::kitty::{Delete, Outcome, Piece, Protocol, Scanner, Shown};
use crate::pdfview::PdfView;
use crate::theme::Theme;
use crate::threads::Draft;
use cellix_components::terminal;
use cellix_wire::state::program;

/// How a terminal pane starts: its cursor a block that blinks, as every caret in Cellix does,
/// until its program asks for a steady one (DECSCUSR 2, 4 or 6, or `CSI ? 12 l`). DECSCUSR 0
/// comes back to this.
fn term_config() -> Config {
    Config {
        default_cursor_style: CursorStyle {
            shape: CursorShape::Block,
            blinking: true,
        },
        ..Config::default()
    }
}

/// Lines a counted program's history may grow past its limit, so that every line scrolled into
/// it is counted (#115): the oldest go in a batch once half of this is used.
pub(crate) const COUNT_ROOM: usize = 1024;

/// How the state route numbers a program's lines (#115, `docs/plans/client-drawing.md` §8):
/// the screen's top row is line `base`, the rows under it count on from there, and the history
/// above it counts down to 0. A line keeps its number as it scrolls into history until the
/// epoch changes, which starts the numbers again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Numbering {
    pub epoch: u32,
    pub base: u32,
}

/// Columns the file beside the pane keeps, and the pane's own least, at the width it opens.
pub(crate) const MIN_MAIN: u16 = 44;
pub(crate) const MIN_WIDTH: u16 = 40;
/// Columns each side keeps however far the line between them is dragged. Less than what the
/// pane opens with: in a window of 90 columns, as inside Claude Code, those two leave the
/// line 6 columns to move in, which is no resize at all.
const DRAGGED_LEAST: u16 = 24;
/// Share of the room right of the sidebar, in percent.
const SHARE: u16 = 46;
/// Lines a wheel notch moves through scrollback.
const WHEEL_LINES: i32 = 3;
/// How long after the person's last key, paste or press in a session what its program copies
/// still reaches their clipboard: Claude Code copies a selection as the press that made it
/// lets go, and an agent's copy command as Enter is pressed.
const COPY_AFTER_PRESS: std::time::Duration = std::time::Duration::from_secs(10);
const TAB_PADDING: u16 = 2;
const CLOSE_WIDTH: u16 = 2;
/// The Comments tab at the far end, and what a count adds to it.
const COMMENTS_WIDTH: u16 = 11;
const COUNT_WIDTH: u16 = 2;
/// The button that starts something, and the tab it becomes while that list shows.
const NEW_WIDTH: u16 = 3;
/// The button after it that maximizes the pane.
const MAXIMIZE_WIDTH: u16 = 3;
/// The column between it and the +, so the row keeps one step between its tabs and buttons.
const MAXIMIZE_GAP: u16 = 1;
/// Columns it keeps clear of the icons at the top right, so it isn't read as one of them.
const MAXIMIZE_CLEAR: u16 = 2;
/// Columns kept for it at the end of the pane's own part of its row, whatever the tabs do:
/// after the +, and in a row too short for the +, where it stands right at the row's end.
/// The column the icons keep clear before them and the air in its own cell and theirs put
/// 46 px between its strokes and the first icon's, where the icons are 28 px apart.
const MAXIMIZE_ROOM: u16 = MAXIMIZE_GAP + MAXIMIZE_WIDTH + MAXIMIZE_CLEAR;
const MAXIMIZE_SHORT: u16 = MAXIMIZE_WIDTH;
const AGENTS_WIDTH: u16 = 12;
const PREVIEW_WIDTH: u16 = 13;
const LOG_WIDTH: u16 = 9;
const PROBLEMS_WIDTH: u16 = 14;
const PORTS_WIDTH: u16 = 11;
/// Where a tab's parts start, in cells: its mark's box where every tab's is
/// (`measures::TAB_MARK`), its ink about 18 px in, as far as its ×'s ink is from its other
/// end (`HUG_CLOSE`), and 8 px past the sheet's line for the first tab, whose sheet starts
/// half a column into it. At a column and a half the mark stood 21 to 27 px in and the × 9 to
/// 22 px from the end.
const TAB_TEXT: f32 = crate::measures::TAB_MARK + ICON_SIZE - ICON_MIDDLE;
/// The column between an agent's name and how full its context is.
const CONTEXT_GAP: u16 = 1;
/// Room between the name and the context, in cells: about 16 px.
const CONTEXT_AIR: f32 = 0.9;
/// The size the context is set at, smaller than the name it follows.
const CONTEXT_SIZE: u8 = 85;
/// Columns for the chevron on the tab in front that lists every tab, when they don't all fit.
const PICK_WIDTH: u16 = 2;
/// The fewest letters a tab behind the one in front shows of a name cut short, before its "…".
/// Tabs behind share the room evenly, so where three letters each have no room they go to
/// their marks together, and the marks tell them apart (the user's choice after 0.11.0's
/// release check, R3). Three, and one tab went to its mark beside another's name; then one,
/// and "p…" and "pr…" said nothing the mark didn't (the release review of 0.12.0, 14-agents,
/// m1-agent-tabs).
const CUT_LETTERS: usize = 3;
/// The air a tab behind the one in front has either side of its name, in cells: about 8 px.
/// Its chip under the pointer is exactly its name and that air.
const CUT_AIR: f32 = 0.5;
/// The air a tab cut to its mark has either side of it, in cells: 14 px to the mark's box and
/// about 16 to its ink, so three columns hold the mark centred, and five the mark and what its
/// program is doing. Its chip under the pointer is exactly that. A tab is cut this far before
/// the + after the tabs gives way, since marks tell tabs apart.
const MARK_AIR: f32 = 0.8;
/// What the tab in front has beside its name when the row is short, in cells: the lead a
/// tab's name always has, 12 px to its ×, the ×, and as much air after it as before the mark.
/// With room, a tab has more than this; without, the slack is what would cut its neighbours.
pub(crate) const HUG: f32 = TAB_TEXT + crate::measures::TAB_CLOSE_AIR + HUG_CLOSE;
/// How far before a tab's right edge its × is drawn, so its ink is as far from that edge as
/// the mark's is from the other: every tab's (`measures::TAB_CLOSE_END`).
const HUG_CLOSE: f32 = crate::measures::TAB_CLOSE_END;
/// Columns a program's mark takes before its name on its tab, as a file's icon does on its
/// own, and how tall it is in rows: 13 pt. On cells it's one letter and a space.
const ICON_ROOM: u16 = 2;
const ICON_SIZE: f32 = cellix_render::SMALL_GLYPH;
/// How far the mark's middle stands past where a tab's name would start without it, and how
/// far the name moves for it, in cells: where a file's tab has them.
const ICON_MIDDLE: f32 = 0.5;
pub(crate) const ICON_SHIFT: f32 = crate::measures::TAB_NAME - TAB_TEXT;
/// Columns an agent's tab has before its × on cells for what it's doing, while it shows it.
const MARK_ROOM: u16 = 2;
/// How tall that mark is, in the terminal's lines: a spinner of 12 pt, and a dot half that.
pub const MARK_SIZE: f32 = 0.65;
/// How far after the name, or its context, the state starts: half a cell, 8 px, so it reads as
/// the name's and never as the next tab's.
const STATE_AIR: f32 = 0.5;
/// The whole columns a tab gains while it shows what its agent is doing: that air and the
/// mark, 1.9 columns, and a tenth to spare after its ×.
const STATE_COLUMNS: u16 = 2;
/// What a whole tab has after its last part, in cells: 12 px to its ×, the ×, and 10 px to its
/// edge, as the tab in front hugs them in a short row. Its width is what's painted, so the ×
/// follows the last part closely and nothing stands idle before it.
const TAIL: f32 = HUG - TAB_TEXT;
/// Where the × stands after the last part, in cells: the glyph's own lead and 12 px of air.
const CLOSE_AIR: f32 = TAIL - HUG_CLOSE;
use cellix_components::measures::TAB_ROUNDING as ROUNDING;
/// The columns a tab painted `wide` cells takes.
pub(crate) use cellix_components::measures::tab_columns as columns;
/// What a tab cut short gives its mark, or its state, at either end of its name, in cells:
/// from its edge to the mark's middle and half its width, and the air before the name.
const CUT_SIDE: f32 = CUT_ICON + ICON_SIZE;
/// A tab cut short behind the one in front: from its edge to its mark's middle, and from its
/// state's start to its other edge, in cells, so the ink at either end is about 16 px from
/// it, as a whole tab's and one cut to its mark are. At 10 and 11 px either side of the line
/// between two, they read as one tab (0.11.0's release review, m1-agent-tabs).
const CUT_ICON: f32 = 1.55;
const CUT_MARK: f32 = 2.25;
/// How wide that mark is, in cells, where a cell is 17 px and a line 37.
const MARK_WIDE: f32 = 1.4;
/// How far inside its square a ×'s ink ends, and the ink of the button that maximizes the
/// pane starts, as parts of it (`icon.rs`).
const CLOSE_INK: f32 = 5.6 / 24.0;
const MAXIMIZE_INK: f32 = 2.1 / 24.0;
/// The button that closes the pane.
const HIDE_WIDTH: u16 = 3;
/// Toolbar actions share Desktop's 16pt box. Small inline marks stay at text size.
pub const ACTION_ICON: f32 = cellix_render::GLYPH;
/// The chip behind one of them that's showing or hovered, in columns and rows: as tall as a
/// button, with the icon's box 8 px inside it at the sides.
pub const ACTION_PILL: (f32, f32) = (2.75, 0.89);
/// The hover chip of the button that hides the pane, and of the one that shows it: as tall
/// and round as the icons' chips, narrower, so a column stays clear between it and the
/// sheet's edge.
pub const BESIDE_LINE_PILL: (f32, f32) = (1.95, 0.89);
const HIDE_PILL: (f32, f32) = BESIDE_LINE_PILL;
const HIDE_RADIUS: u8 = 30;
/// What the pane's browser tab is called.
pub const BROWSER: &str = "Browser";
/// Pictures kept per session, oldest going first.
const MAX_PICTURES: usize = 512;

/// What the terminal state machine has to say, collected for the next poll.
#[derive(Clone, Default)]
struct Events(Arc<Mutex<Vec<TermEvent>>>);

impl EventListener for Events {
    fn send_event(&self, event: TermEvent) {
        if let Ok(mut events) = self.0.lock() {
            events.push(event);
        }
    }
}

#[derive(Clone, Copy)]
struct Size {
    columns: usize,
    lines: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.lines
    }

    fn screen_lines(&self) -> usize {
        self.lines
    }

    fn columns(&self) -> usize {
        self.columns
    }
}

/// A program Cellix started itself, without a host: signalled only while it's held unreaped,
/// as a host holds its own. Its number, given to a killer of its own that signalled it, was
/// signalled after the waiter had reaped it, when the number could be another program's by
/// then, as a tab kept after its program ended was closed (noend final review, 4).
struct Owned {
    /// The program, until it's been reaped: looking and signalling take turns here.
    child: Arc<Mutex<Option<Box<dyn portable_pty::Child + Send + Sync>>>>,
}

impl Owned {
    /// How often the waiter looks whether the program has ended.
    const LOOK: std::time::Duration = std::time::Duration::from_millis(50);

    /// Watches `child` until it ends, then tells `ended` its code.
    fn watch(
        child: Box<dyn portable_pty::Child + Send + Sync>,
        ended: impl FnOnce(Option<u32>) + Send + 'static,
    ) -> Self {
        let child = Arc::new(Mutex::new(Some(child)));
        let waited = child.clone();
        std::thread::spawn(move || {
            let code = loop {
                {
                    let mut held = waited.lock().unwrap_or_else(|e| e.into_inner());
                    let Some(child) = held.as_mut() else {
                        break None;
                    };
                    match child.try_wait() {
                        Ok(Some(status)) => {
                            // Reaped: nothing is signalled from here on.
                            *held = None;
                            break Some(status.exit_code());
                        }
                        // Only the system's saying there's no such child is an end; a look
                        // that failed otherwise is made again (noend final review, 5).
                        #[cfg(unix)]
                        Err(e) if e.raw_os_error() == Some(libc::ECHILD) => {
                            *held = None;
                            break None;
                        }
                        Ok(None) | Err(_) => {}
                    }
                }
                std::thread::sleep(Self::LOOK);
            };
            ended(code);
        });
        Self { child }
    }

    /// Hangs up on the program, if it hasn't been reaped.
    fn kill(&mut self) {
        let held = self.child.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(child) = held.as_ref() {
            // A hang-up, as portable-pty's own killer sends, while the number is still this
            // program's.
            let _ = child.clone_killer().kill();
        }
    }
}

/// How a session reaches its program.
enum Link {
    /// Cellix owns the PTY, so the program ends with Cellix.
    Own {
        master: Box<dyn MasterPty + Send>,
        killer: Owned,
        /// Read only where a PTY can say what's in front of it.
        #[cfg_attr(not(unix), allow(dead_code))]
        pid: Option<u32>,
    },
    /// A host of its own owns the PTY, so the program can outlive Cellix.
    Held(Held),
    /// Its host died without finishing, as when the machine restarted: only what it last
    /// showed is left.
    Gone,
}

/// A place in the visible text, as (column, row).
type Spot = (u16, u16);
/// A place in a terminal's text that stays on its words as it scrolls: a column, and the line
/// counting from the top of the scrollback, as Find and the commands count.
type Place = (u16, usize);

/// Pixels in a cell, and none when the terminal outside can't show pictures.
pub type CellPixels = (u16, u16);

/// A picture a program put on its screen.
struct Picture {
    image: u32,
    placement: u32,
    bitmap: Bitmap,
    /// Where it starts: counting from the top of the scrollback, so it scrolls with the text.
    line: usize,
    column: u16,
    /// How big it stands, in cells.
    columns: f32,
    rows: f32,
    /// How far into its first cell it starts, as parts of a cell.
    offset: (f32, f32),
    /// Which pictures it covers: those with lower numbers.
    layer: i32,
    /// Whether it belongs to the screen a full-screen program uses.
    alternate: bool,
}

/// How much of what a task printed is kept.
const PRINTED_MOST: usize = 8 << 20;
/// What starts a synchronized update.
const UPDATE_START: &[u8] = b"\x1b[?2026h";

/// A program running on a PTY, and the screen it has drawn.
/// A program's ask for SGR-Pixels (mode 1016): the mode is on while it asked for, and reads
/// that split the sequence are kept together.
#[derive(Default)]
struct PixelMouse {
    on: bool,
    tail: Vec<u8>,
}

impl PixelMouse {
    /// Takes what the program printed, and gives back a DECRQM answer where it asked about
    /// the mode: 1 where it is set, 2 where it is reset and known.
    fn feed(&mut self, text: &[u8]) -> Option<String> {
        let mut seen = std::mem::take(&mut self.tail);
        seen.extend_from_slice(text);
        if contains(&seen, b"\x1b[?1016h") {
            self.on = true;
        }
        if contains(&seen, b"\x1b[?1016l") {
            self.on = false;
        }
        let reply = contains(&seen, b"\x1b[?1016$p").then(|| {
            let state = if self.on { 1 } else { 2 };
            format!("\x1b[?1016;{state}$y")
        });
        if reply.is_some() {
            seen.clear();
        } else if seen.len() > 16 {
            // Enough only to complete a sequence asked for across two reads.
            let keep = seen.len() - 16;
            seen.drain(..keep);
        }
        self.tail = seen;
        reply
    }
}

/// The SGR mouse report a program gets: its spot in cells, or in the terminal's pixels when
/// it asked for those.
fn mouse_report(
    button: u8,
    (x, y): Spot,
    fine: (f32, f32),
    cell: CellPixels,
    pixels: bool,
    size: (u16, u16),
    press: bool,
) -> String {
    let end = if press { 'M' } else { 'm' };
    let (x, y) = if pixels {
        let width = size.0.max(1) as f32 * cell.0.max(1) as f32;
        let height = size.1.max(1) as f32 * cell.1.max(1) as f32;
        let x = (fine.0 * cell.0.max(1) as f32).clamp(0.0, width - 1.0) as u16;
        let y = (fine.1 * cell.1.max(1) as f32).clamp(0.0, height - 1.0) as u16;
        (x, y)
    } else {
        (x, y)
    };
    format!("\x1b[<{button};{};{}{end}", x + 1, y + 1)
}

/// A renderer can fail even after painting its splash screen.
pub(crate) enum BrowserFailure {
    Missing,
    Start(String),
    Exit(Option<u32>),
}

pub struct Session {
    pub name: String,
    /// A plain shell, which runs what it's sent. Comments must never reach one.
    pub shell: bool,
    /// A browser, which is neither something to send comments to nor work to lose.
    pub browser: bool,
    /// Once a page has painted, quitting the browser should remove its tab.
    browser_painted: bool,
    pub(crate) browser_target: Option<String>,
    /// The agent that asked for this page, if one did: recovery passes it on, so the person is asked.
    pub(crate) browser_driver: Option<String>,
    pub(crate) browser_failure: Option<BrowserFailure>,
    pub local_id: usize,
    /// How often its program was started again in this same tab: each is another to a stop.
    pub restarts: usize,
    /// Its identity on the state route (1.30), from the count documents take theirs from.
    pub object: u64,
    /// Bells it has rung, for a window to ring each new one (1.30).
    bells: u32,
    term: Term<Events>,
    parser: Processor,
    events: Events,
    writer: Box<dyn Write + Send>,
    link: Link,
    /// Left running if Cellix goes without saying otherwise, as when a connection drops.
    keep: bool,
    /// The person agreed to stop it, closing its tab: what an earlier Cellix left running is
    /// stopped only then (`runs_on`).
    pub agreed: bool,
    /// Something here would have stopped it, which only the person may, so it ran on: for the
    /// status bar to say (`Dock::take_ran_on`).
    ran_on: bool,
    output: crate::wake::Fed,
    output_trace: Option<crate::prof::PtyTrace>,
    finished: Receiver<Option<u32>>,
    pub exited: bool,
    /// When it last wrote anything, which says when it's settled.
    wrote: Option<std::time::Instant>,
    size: (u16, u16),
    cell: CellPixels,
    /// Whether the program asked for the mouse in pixels (SGR-Pixels, mode 1016), and the
    /// tail of what it printed, so a mode asked for across two reads is seen whole.
    pixel_mouse: PixelMouse,
    /// Where the selection started and where it ends now, in the order they were made. A
    /// click leaves both on the place it pressed, so a Shift+click after it selects from there.
    selection: Option<(Place, Place)>,
    /// The press now held selects here, though the program takes the mouse: it came with Shift.
    selecting: bool,
    scanner: Scanner,
    protocol: Protocol,
    pictures: Vec<Picture>,
    /// What it was, when it stopped without finishing, so it can be resumed.
    pub stopped: Option<crate::hold::Stopped>,
    /// What the program put on the clipboard, as Claude Code does when text is selected in
    /// it, for Cellix to pass on to the terminal's clipboard.
    pub copied: Option<String>,
    /// When the person last typed, pasted or pressed in it. What its program copies reaches
    /// their clipboard only just after, so a program can't put something there on its own,
    /// nor a host showing again, on joining, what one copied long ago.
    pressed: Option<std::time::Instant>,
    /// Where each command entered at a shell's prompt starts, as (line counting from the top
    /// of the scrollback, column), so output can be traced to the command that printed it.
    commands: Vec<(usize, u16)>,
    /// Where the command being typed at the prompt starts, from its first key.
    typing: Option<(usize, u16)>,
    /// Everything it printed, kept for a task, whose errors are read from it once it ends.
    pub printed: Option<Vec<u8>>,
    /// The agent's session id and where its transcript is, once known.
    pub transcript: Option<(String, std::path::PathBuf)>,
    /// What the transcript says of its tokens, which the tab shows.
    pub usage: Option<crate::transcript::Usage>,
    /// When it started here, or was joined.
    pub born: std::time::Instant,
    /// What a test has it kept as, standing in for a host's socket (`kept_as`).
    #[cfg(test)]
    pub kept_for_test: Option<String>,
    /// What Find found here, each as its line counting from the top of the scrollback, its
    /// first column and how many it takes, and which of them Find is on.
    found: Vec<(usize, u16, u16)>,
    found_at: Option<usize>,
    /// What the program said of itself (OSC 7501) since it was last asked, in order, each
    /// with whether it was only said again as a joined host showed what it kept.
    pub reports: Vec<(crate::program::Report, bool)>,
    /// Joined again, so what comes first is what the host kept, said before.
    pub replaying: bool,
    /// How much of its output has been taken in, to tell what a joined host kept, shown again
    /// (`Held::replayed`), from what the program writes now.
    taken: usize,
    /// Tells it from the others when nothing outside names it.
    serial: u64,
    /// The title the program last gave its terminal: an agent's names what it's working on.
    pub title: Option<String>,
    /// What the person named its tab, which outranks anything the program says.
    pub renamed: Option<String>,
    /// Its agent's own title for the conversation it holds now, as its transcript keeps it:
    /// what Claude Code's /resume lists it by, or a name the person gave it there. Its tab goes
    /// by it when its terminal's title is only the program's name.
    pub topic: Option<String>,
    /// The first thing the person asked in that conversation, as its transcript has it.
    pub first_asked: Option<String>,
    /// The first thing the person asked it, as its prompt hook said, with the conversation it
    /// was asked in: it names the tab only while the tab holds that conversation.
    pub asked: Option<(String, String)>,
    /// What Claude Code itself says of the conversation its process holds (`sessions/<pid>
    /// .json`): an agent's tab's own process, or the command in front of a shell.
    pub registered: Option<crate::transcript::Registered>,
    /// What the program in it called itself (OSC 7501's `app`), until it takes that back: the
    /// name the Agents list and the inbox know it by, which its tab goes by too.
    pub reported: Option<String>,
    /// What its agent is doing, as its hooks last said: its tab's mark.
    pub doing: Doing,
    /// What the person has typed at its prompt and not sent, as far as keys show it: what
    /// goes in `queued` if they send it while the agent is at work.
    draft_line: String,
    /// Messages sent while its agent was working, which it takes up when its turn ends: shown
    /// as chips over the pane while they wait. Only what Cellix saw typed and sent.
    queued: Vec<String>,
    /// Its agent finished a turn while its tab wasn't in front: a dot until it's looked at.
    pub done_unseen: bool,
    /// Its agent's last turn was cut short, by the API or an error, and it hasn't started
    /// another: its tab says "Failed".
    pub failed: bool,
    /// What its agent asks is a question to answer, not leave (#127).
    pub question: bool,
    /// Its agent's context is past `transcript::WARN` and the person has been told it will
    /// compact soon; until it's under again.
    pub context_warned: bool,
    /// A card asks the person on its behalf, Allow or Deny another agent's start, and it
    /// waits on the answer: its tab says it needs them, whatever its hooks last said.
    pub card: bool,
    /// How it stands among the agents here: the name they reach it by, and who started it.
    /// None for a shell or a browser.
    pub member: Option<crate::hold::Member>,
    /// What the person has typed into it, so a message from an agent waits for them.
    pub typed: Typed,
    /// When Cellix last typed a message in and entered it, until the program says it took it.
    pub prompted: Option<std::time::Instant>,
    /// Whether it has a tab of its own. A helper an agent started has none: it's looked at
    /// from the Agents list, over the pane, until the person keeps it as a tab.
    pub tabbed: bool,
    /// Whether it's kept only because the agent that started it can't be reached: not seen to
    /// end, nor stopped by the person, so it runs on, said so on its row, for the person to
    /// stop (#137, A1 and A2).
    pub parent_unreached: bool,
    /// The folder it was started in, as a worktree is for an agent working in one: where the
    /// paths its output names are from, when they aren't from the project's own folder.
    folder: Option<std::path::PathBuf>,
    /// The branch it works on, where it was started in a worktree of its own: its tab says it.
    pub branch: Option<String>,
    /// For a shell, the program in front of it by name, and since when: what its tab is
    /// called while it runs, once it has run a moment.
    running: Option<(String, std::time::Instant)>,
    /// What its tab last showed of that, so a poll can say the tab changed.
    shown_running: Option<String>,
    /// For a shell Cellix runs itself, the process group last in front of it, its name, and
    /// when that was read.
    own_front: Option<(i32, String, std::time::Instant)>,
    /// The id its agent's hooks give the session in it, once they've said anything.
    pub agent_session: Option<String>,
    /// Which agent its hooks last spoke for in it, and from which process, until it ends.
    pub spoke: Option<crate::app::Spoke>,
    /// What its program was last told of the keyboard, once it asked to be told (focus
    /// reporting, DECSET 1004): whether the person's keys come to it. None while it hasn't.
    told_keys: Option<bool>,
    /// Joined again from a host an earlier Cellix ran, whose program may still take as so
    /// whatever that one told it last: it's told where the keyboard is at once, either way.
    pub rejoined: bool,
    /// Only watched, as a folder's broker watches an agent beside the person's Cellix: it never
    /// answers what the program asks its terminal, which the person's Cellix does.
    pub watching: bool,
    /// An agent spoken to over the Agent Client Protocol rather than run in a terminal: the
    /// tab is its conversation, drawn by Cellix (`acp.rs`, `app/acp_tab.rs`).
    pub acp: Option<Box<crate::acp::Tab>>,
    /// Its lines numbered for windows on the state route that watch it.
    counting: Counting,
}

/// Whether a session's lines are numbered, and how far.
#[derive(Debug)]
struct Counting {
    on: bool,
    numbering: Numbering,
    /// The history it keeps, which its main screen's may pass by `COUNT_ROOM` while counted.
    limit: usize,
    /// The main screen's limit was raised and not yet put back.
    lifted: bool,
    /// The last bytes of what came before, so a sequence split across reads is still seen.
    tail: Vec<u8>,
    /// A clear or a switch of screen was seen in text the parser still holds, in a
    /// synchronized update: lines can't be followed once it's flushed.
    unfollowable: bool,
}

/// What, in a program's output, leaves lines that can't be followed by their numbers: a
/// cleared history, a reset, and the alternate screen's switches.
const UNFOLLOWABLE: [&[u8]; 5] = [
    b"\x1b[3J",
    b"\x1bc",
    b"\x1b[?1049",
    b"\x1b[?1047",
    b"\x1b[?47",
];

/// A person's typing into a session, as it holds back what agents send it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Typed {
    /// Their last key or paste.
    pub last: Option<std::time::Instant>,
    /// Characters of a prompt they've begun and not yet sent or cleared.
    pub draft: usize,
}

impl Typed {
    /// How much longer a message must wait: until `quiet` after their last key, or with a
    /// prompt half typed, until they send or clear it, but no more than `draft` after their
    /// last key.
    pub fn hold(
        &self,
        quiet: std::time::Duration,
        draft: std::time::Duration,
    ) -> std::time::Duration {
        let Some(last) = self.last else {
            return std::time::Duration::ZERO;
        };
        let hold = if self.draft > 0 {
            quiet.max(draft)
        } else {
            quiet
        };
        hold.saturating_sub(last.elapsed())
    }

    fn key(&mut self, key: KeyEvent) {
        self.last = Some(std::time::Instant::now());
        let plain = !key.mods.ctrl && !key.mods.alt;
        match key.key {
            // Sent. Shift or Alt with Enter is a new line in most agents' prompts.
            Key::Enter if plain && !key.mods.shift => self.draft = 0,
            // Thrown away, as Ctrl+C and Ctrl+U clear a prompt.
            Key::Char('c' | 'C' | 'u' | 'U') if key.mods.ctrl => self.draft = 0,
            Key::Esc => {}
            Key::Backspace => self.draft = self.draft.saturating_sub(1),
            Key::Char(_) if plain => self.draft += 1,
            _ => {}
        }
    }

    fn pasted(&mut self, text: &str) {
        self.last = Some(std::time::Instant::now());
        // Only whether there's a draft matters, and a paste can be megabytes: counted no
        // further than a backspace could take it back.
        self.draft += text.chars().take(PASTE_COUNTED).count();
    }
}

/// How many characters of a paste count toward a person's draft.
const PASTE_COUNTED: usize = 4096;
/// How often the name of what's in front of a shell Cellix runs itself is read again.
const OWN_FRONT_EVERY: std::time::Duration = std::time::Duration::from_millis(250);
/// How long a command runs before its shell's tab is named after it and turns: one that ends
/// sooner doesn't make the tab flicker.
const RUN_SHOWN_AFTER: std::time::Duration = std::time::Duration::from_secs(1);

/// What an agent in a tab is doing, as its hooks say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Doing {
    #[default]
    Idle,
    Working,
    NeedsYou,
}

/// The mark at the end of a tab's name, and before its ×: what the agent in it is doing, as
/// far as it wants anyone to know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabMark {
    /// Turning, in the accent.
    Working,
    /// It's asking: for leave, a ring round a dot in amber, or a question to answer, a
    /// question mark in the accent (#127).
    NeedsYou { question: bool },
    /// A tick in green: it finished while its tab wasn't in front.
    Done,
    /// A cross in red: its last turn was cut short, until it goes on.
    Failed,
}

impl TabMark {
    /// What the mark says the agent wants of the person, as every notification says it (#127).
    pub fn want(self) -> Option<cellix_components::want::Want> {
        use cellix_components::want::Want;
        match self {
            TabMark::Working => None,
            TabMark::NeedsYou { question: false } => Some(Want::Approval),
            TabMark::NeedsYou { question: true } => Some(Want::Question),
            TabMark::Done => Some(Want::Done),
            TabMark::Failed => Some(Want::Failed),
        }
    }
}

/// Glyphs an agent puts before its title to show it's busy, as Claude Code's turning star
/// and Codex's braille do: one of them, and the spaces after it, aren't part of its name.
const TITLE_MARKS: [char; 10] = ['·', '✢', '✳', '✶', '✻', '✽', '◐', '◓', '◑', '◒'];

/// The name an agent's own title gives it, with the glyph that says it's busy taken off the
/// front: one braille letter or one of `TITLE_MARKS`, and the spaces after it.
pub fn own_name(title: &str) -> Option<String> {
    let title = title.trim();
    let mut chars = title.chars();
    let rest = match chars.next() {
        Some(c) if ('\u{2800}'..='\u{28ff}').contains(&c) || TITLE_MARKS.contains(&c) => {
            chars.as_str()
        }
        _ => title,
    };
    let name = rest.trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// Whether a title starts with the glyph an agent puts before its name, which a shell's own
/// title, as `user@host: ~/shop` or the command it runs, never has.
fn busy_marked(title: &str) -> bool {
    let first = title.trim_start().chars().next();
    first.is_some_and(|c| ('\u{2800}'..='\u{28ff}').contains(&c) || TITLE_MARKS.contains(&c))
}

/// The most letters an agent's tab's name has when it comes from its conversation's title or
/// its first prompt; the rest is in its tip.
const NAME_LETTERS: usize = 32;

/// Whether an agent's own name for itself is only its program's: "Claude Code", or the
/// command it runs as, "claude", or the name its hooks give it, "Gemini" for Gemini CLI.
fn only_program(name: &str, program: &str) -> bool {
    let name = name.trim().to_lowercase();
    let command = crate::agents::AGENTS
        .iter()
        .find(|(shown, _)| *shown == program)
        .map(|(_, command)| *command);
    name == program.to_lowercase()
        || command.is_some_and(|command| name == command)
        || program
            .to_lowercase()
            .strip_suffix(" cli")
            .is_some_and(|short| name == short)
}

/// A name cut to `NAME_LETTERS` at the end of a word, with "…" where it was cut; a first word
/// longer than that is cut inside it.
pub fn short_name(name: &str) -> String {
    if name.chars().count() <= NAME_LETTERS {
        return name.to_string();
    }
    let mut kept = String::new();
    for word in name.split_whitespace() {
        let longer = kept.chars().count() + usize::from(!kept.is_empty()) + word.chars().count();
        if longer > NAME_LETTERS - 1 {
            break;
        }
        if !kept.is_empty() {
            kept.push(' ');
        }
        kept.push_str(word);
    }
    if kept.is_empty() {
        kept = name.chars().take(NAME_LETTERS - 1).collect();
    }
    // Not ending on a word that leads into the next, "after a…", nor on a comma.
    loop {
        let trimmed = kept.trim_end_matches([',', ';', ':', '-', '.', '…', '—', ' ']);
        let (head, last) = trimmed.rsplit_once(' ').unwrap_or(("", trimmed));
        let leads = LEADING_WORDS.contains(&last.to_lowercase().as_str());
        if leads && !head.is_empty() {
            kept = head.to_string();
        } else {
            kept = trimmed.to_string();
            break;
        }
    }
    format!("{kept}…")
}

/// Words that lead into the next, which a name cut short doesn't end on.
const LEADING_WORDS: [&str; 18] = [
    "a", "an", "the", "and", "or", "of", "to", "for", "in", "on", "at", "with", "by", "from",
    "after", "before", "into", "about",
];

// The frame route's callers name it here until they move to the components' own.
pub use cellix_components::icons::{
    ProgramMark, icon_colour, initial, paint_program_mark, program_icon,
};

/// The mark a view's tab has before its name.
fn view_icon(view: Front) -> Icon {
    match view {
        Front::Agents => Icon::Agents,
        Front::Comments => Icon::Comment,
        Front::Pdf => Icon::Picture,
        Front::Problems => Icon::CircleX,
        Front::Ports => Icon::Ports,
        _ => Icon::Log,
    }
}

/// The colour of a tab's mark: the accent while it works, the attention colour when it asks,
/// and green when it's done.
pub fn mark_colour(mark: TabMark, theme: &Theme) -> Rgb {
    mark.want().map_or(theme.accent, |want| want.colour(theme))
}

/// Numbers sessions, for those with no host to name them.
static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn pty_size((columns, rows): (u16, u16), (width, height): CellPixels) -> PtySize {
    PtySize {
        rows,
        cols: columns,
        pixel_width: columns.saturating_mul(width),
        pixel_height: rows.saturating_mul(height),
    }
}

/// Why a program has none of what was pasted or sent, or hasn't had it entered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unpasted {
    /// A file's path that would be keys in part.
    Control,
    /// It has left megabytes unread, and takes no more.
    Unread,
    /// The same of a message's Enter alone: the text before it went.
    Unentered,
}

impl Unpasted {
    /// As the status bar says it of the program called `name`.
    pub fn said(self, name: &str) -> String {
        match self {
            Self::Control => format!("Not given to {name}: its path has a control character"),
            Self::Unread => {
                format!("{name} hasn't read what was sent to it, so this wasn't sent")
            }
            Self::Unentered => format!("{name} has the text but not its Enter: press Enter there"),
        }
    }
}

impl Session {
    /// Starts `argv` in `folder`. `env` is `KEY=value` pairs on top of Cellix's own.
    pub fn start(
        name: &str,
        argv: &[String],
        env: &[String],
        folder: &Path,
        size: (u16, u16),
        cell: CellPixels,
    ) -> io::Result<Self> {
        Self::start_as(name, false, argv, env, folder, (size, cell))
    }

    /// Starts the side pane's browser: the one tab that is the browser by how it was started,
    /// whatever else is called "Browser", as a task the person named so (Codex's r4 look at
    /// #107, 5).
    pub fn start_browser(
        argv: &[String],
        env: &[String],
        folder: &Path,
        size: (u16, u16),
        cell: CellPixels,
    ) -> io::Result<Self> {
        Self::start_as(BROWSER, true, argv, env, folder, (size, cell))
    }

    fn start_as(
        name: &str,
        browser: bool,
        argv: &[String],
        env: &[String],
        folder: &Path,
        (size, cell): ((u16, u16), CellPixels),
    ) -> io::Result<Self> {
        let pair = native_pty_system()
            .openpty(pty_size(size, cell))
            .map_err(failed)?;
        let (program, args) = argv.split_first().ok_or(io::ErrorKind::InvalidInput)?;
        // The PTY child can lose its exec-error pipe. On a bad shebang
        // that left only a Rust assertion on screen. Let env exec the
        // browser in place so the OS diagnostic goes to the pane instead.
        // A path containing '=' would be an assignment to env.
        let mut command = if cfg!(unix) && browser && !program.contains('=') {
            let mut env = CommandBuilder::new("/usr/bin/env");
            env.args(["--", program]);
            env
        } else {
            CommandBuilder::new(program)
        };
        command.args(args);
        command.cwd(folder);
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        for pair in env {
            if let Some((key, value)) = pair.split_once('=') {
                command.env(key, value);
            }
        }
        if browser {
            // This is a new terminal. An outer Pixel pane can both steal
            // the browser's output and select a different argument parser.
            command.env_remove("PIXEL_TTY");
            command.env_remove("PIXEL_EMBED");
            command.env_remove("TERMINAL_BROWSER_INTEROP_TARGET");
            command.env("TERMINAL_BROWSER_NO_MERGE", "1");
        }
        let child = pair.slave.spawn_command(command).map_err(failed)?;
        drop(pair.slave);
        let pid = child.process_id();
        let mut reader = pair.master.try_clone_reader().map_err(failed)?;
        // Written off the loop, so a program that isn't reading can't hold it up.
        let writer = pair.master.take_writer().map_err(failed)?;
        let writer: Box<dyn Write + Send> = Box::new(crate::outbox::Outbox::new(writer));
        let (feed, output) = crate::wake::feed();
        std::thread::spawn(move || {
            let mut buffer = [0; 8192];
            while let Ok(count) = reader.read(&mut buffer) {
                if count == 0 || !feed.send(buffer[..count].to_vec()) {
                    break;
                }
            }
        });
        let (done, finished) = crate::wake::channel();
        let killer = Owned::watch(child, move |code| {
            let _ = done.send(code);
        });
        let link = Link::Own {
            master: pair.master,
            killer,
            pid,
        };
        let mut session = Self::around(name, link, writer, (output, finished), (size, cell));
        session.folder = Some(folder.to_path_buf());
        session.browser = browser;
        if session.browser {
            session.browser_target = argv.last().cloned();
        }
        Ok(session)
    }

    /// Joins a program running under a host of its own.
    pub fn join(name: &str, held: Held, size: (u16, u16), cell: CellPixels) -> io::Result<Self> {
        #[cfg(test)]
        if JOIN_FAILS.with(|fails| fails.replace(false)) {
            return Err(io::Error::other("no thread to be had"));
        }
        Self::join_with(name, held, size, cell, crate::wake::feed())
    }

    fn join_with(
        name: &str,
        held: Held,
        size: (u16, u16),
        cell: CellPixels,
        (feed, output): (crate::wake::Feed, crate::wake::Fed),
    ) -> io::Result<Self> {
        let writer = Box::new(held.keys()?);
        let (done, finished) = crate::wake::channel();
        held.listen(feed, move || {
            let _ = done.send(None);
        })?;
        held.resize(
            size,
            (size.0.saturating_mul(cell.0), size.1.saturating_mul(cell.1)),
        );
        let channels = (output, finished);
        let mut session = Self::around(name, Link::Held(held), writer, channels, (size, cell));
        session.output_trace = session
            .socket()
            .and_then(|socket| crate::prof::PtyTrace::start(socket, "consumed"));
        // The folder its host was told to start it in.
        let job = session.socket().and_then(crate::hold::job_beside);
        session.folder = job.map(|job| job.folder);
        session.keep = true;
        Ok(session)
    }

    /// Watches a program held by a host beside the person's Cellix, as a folder's broker does:
    /// the host never takes this one's size, and this one follows the program's.
    pub fn watch(name: &str, held: Held) -> io::Result<Self> {
        held.watch()?;
        let mut session = Self::join_with(
            name,
            held,
            (80, 24),
            CellPixels::default(),
            crate::wake::watched_feed(),
        )?;
        session.watching = true;
        session.replaying = true;
        Ok(session)
    }

    fn around(
        name: &str,
        link: Link,
        writer: Box<dyn Write + Send>,
        (output, finished): (crate::wake::Fed, Receiver<Option<u32>>),
        (size, cell): ((u16, u16), CellPixels),
    ) -> Self {
        let events = Events::default();
        let dimensions = Size {
            columns: size.0 as usize,
            lines: size.1 as usize,
        };
        Self {
            shell: name == crate::agents::SHELL.0,
            browser: false,
            browser_painted: false,
            browser_target: None,
            browser_driver: None,
            browser_failure: None,
            name: name.to_string(),
            local_id: {
                static NEXT: std::sync::atomic::AtomicUsize =
                    std::sync::atomic::AtomicUsize::new(1);
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            },
            restarts: 0,
            term: Term::new(term_config(), &dimensions, events.clone()),
            parser: Processor::new(),
            events,
            writer,
            link,
            keep: false,
            agreed: false,
            ran_on: false,
            output,
            output_trace: None,
            finished,
            exited: false,
            born: std::time::Instant::now(),
            #[cfg(test)]
            kept_for_test: None,
            found: Vec::new(),
            found_at: None,
            wrote: None,
            size,
            cell,
            pixel_mouse: PixelMouse::default(),
            selection: None,
            selecting: false,
            scanner: Scanner::default(),
            protocol: Protocol::default(),
            pictures: Vec::new(),
            stopped: None,
            copied: None,
            pressed: None,
            commands: Vec::new(),
            typing: None,
            printed: None,
            transcript: None,
            usage: None,
            reports: Vec::new(),
            replaying: false,
            taken: 0,
            serial: SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            title: None,
            renamed: None,
            topic: None,
            first_asked: None,
            asked: None,
            registered: None,
            reported: None,
            doing: Doing::Idle,
            draft_line: String::new(),
            queued: Vec::new(),
            done_unseen: false,
            failed: false,
            question: false,
            context_warned: false,
            card: false,
            member: None,
            typed: Typed::default(),
            prompted: None,
            tabbed: true,
            parent_unreached: false,
            folder: None,
            branch: None,
            running: None,
            shown_running: None,
            own_front: None,
            agent_session: None,
            spoke: None,
            told_keys: None,
            rejoined: false,
            watching: false,
            object: crate::editor::next_object(),
            bells: 0,
            acp: None,
            counting: Counting {
                on: false,
                numbering: Numbering::default(),
                limit: term_config().scrolling_history,
                lifted: false,
                tail: Vec::new(),
                unfollowable: false,
            },
        }
    }

    /// The folder it was started in.
    pub fn started_in(&self) -> Option<&std::path::Path> {
        self.folder.as_deref()
    }

    /// What its tab is called: what the person named it, or for an agent the name its own
    /// title gives it, or else the program's name. Where the title says only which program it
    /// is, as Claude Code's does before it has a topic, it goes by its conversation's title, or
    /// the first thing asked of it, cut to `NAME_LETTERS` at a word's end: every tab read
    /// "Claude Code" (the user, 20 November).
    pub fn label(&self) -> String {
        let (whole, fallback) = self.named();
        self.with_machine(if fallback { short_name(&whole) } else { whole })
    }

    /// Whether its tab says more than which program it is: a name the person gave it, its
    /// conversation's title or what it was asked. Its row in Agents shows that after the name
    /// other agents reach it by; "Codex" there said only what its icon does (#199).
    pub fn titled(&self) -> bool {
        let program = self.agent_in_front().unwrap_or(&self.name);
        !only_program(&self.named().0, program)
    }

    /// Its tab's name uncut, which its tip shows where the tab shows less.
    pub fn whole_label(&self) -> String {
        self.with_machine(self.named().0)
    }

    /// Where it runs on another machine, the tab says which before its name, unless the person
    /// named it: an agent there and one here would read alike. First, so a tab cut short keeps
    /// it.
    fn with_machine(&self, name: String) -> String {
        let away = self
            .member
            .as_ref()
            .and_then(|m| m.away.as_ref())
            .or_else(|| {
                let stopped = self.stopped.as_ref()?;
                stopped.job.member.as_ref()?.away.as_ref()
            });
        match away {
            Some(away) if self.renamed.is_none() => format!("{} · {name}", away.machine),
            _ => name,
        }
    }

    /// The machine it runs on, where that's another.
    pub fn away(&self) -> Option<&crate::hold::Away> {
        self.member.as_ref()?.away.as_ref()
    }

    /// Its tab's name whole, and whether it's one an agent with no title of its own goes by,
    /// its topic or what was first asked, which is cut short on the tab. An agent typed at a
    /// shell's prompt is named as an agent's tab is, by its display name and not its command:
    /// a Terminal tab running `claude` stayed "claude" (the user, 20 November: "Claude code
    /// titles are not changing automatically").
    fn named(&self) -> (String, bool) {
        if let Some(name) = self.renamed.as_ref().or(self.reported.as_ref()) {
            return (name.clone(), false);
        }
        let in_front = self.agent_in_front();
        // A shell's is the program running in it, as VS Code names a terminal's tab.
        if let Some(program) = self.running_program().filter(|_| in_front.is_none()) {
            return (program.to_string(), false);
        }
        // An ACP agent keeps the name it was added under: it has no title of its own, and
        // named by what it was asked, two of them couldn't be told apart (the ui-expert).
        if (self.shell && in_front.is_none()) || self.browser || self.acp.is_some() {
            return (self.name.clone(), false);
        }
        let program = in_front.unwrap_or(&self.name);
        // A shell's own title isn't its agent's: only one with an agent's busy mark before it,
        // as Claude Code's has, is one the agent gave.
        let title = self
            .title
            .as_deref()
            .filter(|t| !self.shell || busy_marked(t));
        let own = title.and_then(own_name);
        if let Some(own) = own.filter(|name| !only_program(name, program)) {
            return (own, false);
        }
        let asked = (self.asked.as_ref())
            .filter(|(id, _)| self.agent_session.as_deref() == Some(id.as_str()))
            .map(|(_, asked)| asked.clone());
        let fallback = (self.topic.clone())
            .or_else(|| self.first_asked.clone())
            .or(asked);
        match fallback {
            Some(fallback) => (fallback, true),
            None => (program.to_string(), false),
        }
    }

    /// Whether two tabs whose names read alike are told apart by a number: an agent's are,
    /// an agent's in front of a shell too, unless the person named it so; a shell's and the
    /// browser's are not.
    pub fn numbered(&self) -> bool {
        let agent = !self.shell || self.agent_in_front().is_some();
        self.renamed.is_none() && agent && !self.browser && self.reported.is_none()
    }

    /// Makes a shell's front program `program`, as if it had been typed there a while ago.
    #[cfg(test)]
    pub fn pretend_front(&mut self, program: &str) {
        let a_while = std::time::Instant::now() - std::time::Duration::from_secs(2);
        self.running = Some((program.to_string(), a_while));
    }

    /// Whether an agent has this tab's keyboard: an agent's own tab, or an agent run from a
    /// shell, from the moment it is in front (not only once its tab shows it). Such a program
    /// is sent Ctrl+J as a new line, whatever the key is bound to.
    pub fn holds_agent(&self) -> bool {
        if self.exited || self.browser {
            return false;
        }
        if !self.shell {
            return true;
        }
        self.registered.is_some()
            || self
                .running
                .as_ref()
                .is_some_and(|(name, _)| crate::agents::named_by_command(name).is_some())
    }

    /// The agent in front of a shell, by its display name, once it has run a moment: one of
    /// `AGENTS` by its command, or a program Claude Code says is one of its own, whatever its
    /// process is called (an installed `claude` can run as `node`).
    pub fn agent_in_front(&self) -> Option<&'static str> {
        if !self.shell || self.exited {
            return None;
        }
        let program = self.running_program()?;
        if self.registered.is_some() {
            return Some("Claude Code");
        }
        crate::agents::named_by_command(program)
    }

    /// The process its agent runs as: an agent's tab's own program, or the command in front
    /// of a shell, which is the leader of the process group in front of its terminal.
    pub fn agent_pid(&self) -> Option<u32> {
        if self.exited || self.browser {
            return None;
        }
        if self.shell {
            return self.front_pid();
        }
        self.program_pid()
    }

    /// The leader of the process group in front of a shell, while it isn't the shell itself:
    /// the command typed at its prompt.
    fn front_pid(&self) -> Option<u32> {
        let shell = self.program_pid()?;
        let front = match &self.link {
            #[cfg(unix)]
            Link::Own { master, .. } => {
                let leader = master.process_group_leader()?;
                u32::try_from(leader).ok()
            }
            #[cfg(unix)]
            Link::Held(_) => crate::hold::front_group(shell),
            _ => None,
        };
        front.filter(|front| *front != shell)
    }

    /// The conversation its agent holds, by its id. None where its hooks gave none: an empty id
    /// is every such agent's, and tells no two apart.
    pub fn conversation(&self) -> Option<&str> {
        self.agent_session.as_deref().filter(|id| !id.is_empty())
    }

    /// Notes the conversation its agent holds now, by its id, as its hooks or Claude Code
    /// itself say it. A new one, as /clear, /resume or a new session in the same tab make, is
    /// named afresh: what named the last one doesn't name it.
    pub fn hold_conversation(&mut self, id: &str) {
        if self.agent_session.as_deref() == Some(id) {
            return;
        }
        if self.agent_session.is_some() {
            self.topic = None;
            self.first_asked = None;
            self.usage = None;
        }
        self.agent_session = Some(id.to_string());
    }

    /// Takes in what Claude Code says of its process now. A conversation it changed to is the
    /// one the tab holds, but only once it says so: what it said before, read again, doesn't
    /// take the tab back from one its hooks have just reported.
    pub fn take_registered(&mut self, now: Option<crate::transcript::Registered>) {
        // A shell with nothing in front holds no agent. Its foreground group is read live for
        // this, and a stopped agent can still lead it for a moment after the shell is back at
        // its prompt and the tab has forgotten it: what Claude Code wrote of that process
        // linked the tab to its conversation again, and nothing let go of it (CI caught it, a
        // shell tab named "Terminal" still holding a gone agent's conversation).
        if self.shell && self.running.is_none() {
            self.registered = None;
            return;
        }
        let id = |found: &Option<crate::transcript::Registered>| {
            found.as_ref().map(|found| found.session.clone())
        };
        if id(&now) != id(&self.registered)
            && let Some(session) = id(&now)
        {
            self.hold_conversation(&session);
        }
        self.registered = now;
    }

    /// Whether the agent in it has been heard from by its hooks, so its tab's mark says what
    /// they said. An agent in front of a shell that never reports turns as any program does.
    pub fn heard(&self) -> bool {
        self.agent_session.is_some() && (!self.shell || self.agent_in_front().is_some())
    }

    /// What an agent in front of a shell left when it went: the shell is at its prompt again
    /// or runs something else, which is named and marked afresh.
    fn forget_agent(&mut self) {
        if !self.shell {
            return;
        }
        self.agent_session = None;
        self.spoke = None;
        self.asked = None;
        self.topic = None;
        self.first_asked = None;
        self.transcript = None;
        self.usage = None;
        self.registered = None;
        self.doing = Doing::Idle;
        self.done_unseen = false;
        self.title = None;
    }

    /// The order it started in, among the pane's tabs.
    pub fn serial(&self) -> u64 {
        self.serial
    }

    /// The mark its tab shows after its name, if any: nothing while idle or once it's ended.
    pub fn mark(&self) -> Option<TabMark> {
        if self.exited {
            return None;
        }
        // Its start of another waits on the person's Allow or Deny: it turned, and the tile
        // said "working", while the card asked (0.11.0's release review, 170).
        if self.card {
            return Some(TabMark::NeedsYou { question: false });
        }
        // A task turns until it ends, as VS Code's terminal tab does.
        if self.task() {
            return Some(TabMark::Working);
        }
        match self.doing {
            Doing::Working => Some(TabMark::Working),
            Doing::NeedsYou => Some(TabMark::NeedsYou {
                question: self.question,
            }),
            // A shell running a command turns, as an agent at work does; an agent in front of
            // it that its hooks report for says what they say.
            Doing::Idle if self.running_program().is_some() && !self.heard() => {
                Some(TabMark::Working)
            }
            Doing::Idle if self.failed => Some(TabMark::Failed),
            Doing::Idle => self.done_unseen.then_some(TabMark::Done),
        }
    }

    /// What it's doing in a word, as its tab's tip says it: Running, Needs you, Done or
    /// Failed. A red dot alone didn't say the agent was waiting (to-do 64); Cursor's users ask
    /// for the words. On the tab itself the mark says it: a word there moved the name, the
    /// mark and the × every time the agent started and stopped, against the tab's approved
    /// spacing. Nothing while it's idle.
    pub fn state_word(&self) -> Option<&'static str> {
        match self.mark() {
            Some(TabMark::NeedsYou { .. }) => Some("Needs you"),
            Some(TabMark::Working) => Some("Running"),
            Some(TabMark::Done) => Some("Done"),
            Some(TabMark::Failed) => Some("Failed"),
            None if self.failed && !self.exited => Some("Failed"),
            None => None,
        }
    }

    /// The program a shell is running, by name, once it has run long enough to say so.
    pub fn running_program(&self) -> Option<&str> {
        let (name, since) = self.running.as_ref()?;
        (since.elapsed() >= RUN_SHOWN_AFTER).then_some(name.as_str())
    }

    /// The name of the program in front of a shell, empty while the shell is: as its host
    /// says, or for a shell Cellix runs itself, from the PTY. A console can't say, so on
    /// Windows, which has no host, it's always empty.
    fn foreground(&mut self) -> String {
        match &self.link {
            #[cfg(unix)]
            Link::Held(held) => held.foreground(),
            #[cfg(not(unix))]
            Link::Held(held) => match *held {},
            #[cfg(unix)]
            Link::Own { master, pid, .. } => {
                let leader = master.process_group_leader();
                let Some(leader) = leader.filter(|l| Some(*l as u32) != *pid) else {
                    self.own_front = None;
                    return String::new();
                };
                // Read again a few times a second rather than once per group: the group is in
                // front from the moment the shell forks its leader, which has the shell's own
                // name until it has started the command.
                let stale = self.own_front.as_ref().is_none_or(|(group, _, read)| {
                    *group != leader || read.elapsed() >= OWN_FRONT_EVERY
                });
                if stale {
                    let name = crate::hold::program_name(leader as u32).unwrap_or_default();
                    self.own_front = Some((leader, name, std::time::Instant::now()));
                }
                self.own_front
                    .as_ref()
                    .map(|(_, name, _)| name.clone())
                    .unwrap_or_default()
            }
            #[cfg(not(unix))]
            Link::Own { .. } => String::new(),
            Link::Gone => String::new(),
        }
    }

    /// Notes what runs in front of a shell. Returns true when its tab should change.
    fn follow_foreground(&mut self) -> bool {
        if !self.shell || self.exited {
            self.running = None;
        } else {
            let now = self.foreground();
            if now.is_empty() {
                if self.running.take().is_some() {
                    self.forget_agent();
                }
            } else if self.running.as_ref().is_none_or(|(name, _)| *name != now) {
                if self.running.is_some() {
                    self.forget_agent();
                }
                self.running = Some((now, std::time::Instant::now()));
            }
        }
        let shown = self.running_program().map(str::to_string);
        if shown == self.shown_running {
            return false;
        }
        self.shown_running = shown;
        true
    }

    /// Whether its tab has its program's mark before its name: where there are pictures every
    /// tab has, an agent's or another program's, a shell's prompt whether a command runs in it
    /// or not, and the browser's globe (a shell at its prompt was its name alone beside one
    /// running `sleep` with the prompt before it). On cells, where a mark is a letter and a
    /// space of a narrow row, a shell at its prompt and the browser are names alone, as they
    /// were: a stub of five columns held its prompt and nothing of "Terminal".
    pub fn has_icon(&self, pictures: bool) -> bool {
        pictures || (!self.browser && (!self.shell || self.running_program().is_some()))
    }

    /// Cellix's own mark for its program, as its tab and the Agents list show it: a task's
    /// is a shell's prompt, since it's a command run as one is; an agent's in front of a
    /// shell is that agent's.
    pub fn icon(&self) -> Icon {
        if let Some(agent) = self.agent_in_front() {
            return program_icon(agent, false, false);
        }
        program_icon(&self.name, self.shell || self.task(), self.browser)
    }

    /// An agent that speaks the Agent Client Protocol, its conversation the tab: no terminal,
    /// so nothing it prints comes this way and nothing typed goes to a program's keys.
    pub fn acp(name: &str, tab: crate::acp::Tab, size: (u16, u16), cell: CellPixels) -> Self {
        let (_, output) = crate::wake::feed();
        let (_, finished) = mpsc::channel();
        let writer = Box::new(io::sink());
        let mut session = Self::around(name, Link::Gone, writer, (output, finished), (size, cell));
        session.folder = Some(tab.acp.session.root.clone());
        session.acp = Some(Box::new(tab));
        session
    }

    /// A missing or unlaunchable executable never gets a child or PTY.
    pub(crate) fn failed_browser(
        target: &str,
        failure: BrowserFailure,
        size: (u16, u16),
        cell: CellPixels,
    ) -> Self {
        let (_, output) = crate::wake::feed();
        let (_, finished) = mpsc::channel();
        let mut session = Self::around(
            BROWSER,
            Link::Gone,
            Box::new(io::sink()),
            (output, finished),
            (size, cell),
        );
        session.exited = true;
        session.browser = true;
        session.browser_target = Some(target.to_owned());
        session.browser_failure = Some(failure);
        session
    }

    /// The emulator has already removed escape codes. Keep the rest of
    /// the program's output in the tab so long diagnostics can be read.
    pub(crate) fn browser_reason(&self) -> Option<String> {
        match self.browser_failure.as_ref()? {
            BrowserFailure::Missing => Some(
                "terminal-browser was not found. Install it here or retry after fixing your PATH."
                    .into(),
            ),
            BrowserFailure::Start(reason) => {
                Some(format!("Could not start terminal-browser. {reason}"))
            }
            BrowserFailure::Exit(Some(126 | 127)) => Some(
                "Could not start terminal-browser. Check the launcher and its interpreter.".into(),
            ),
            BrowserFailure::Exit(code) => {
                let top = self.term.grid().history_size();
                let last = (top..top + self.term.screen_lines())
                    .rev()
                    .filter_map(|line| self.line_text(line))
                    .find(|text| !text.trim().is_empty());
                Some(last.unwrap_or_else(|| match code {
                    Some(0) => "terminal-browser closed during startup. Try again.".into(),
                    Some(n) => format!("Stopped with exit code {n}. Try starting it again."),
                    None => "The browser process ended without reporting a reason.".into(),
                }))
            }
        }
    }

    /// A program that stopped without finishing, showing what it last showed.
    pub fn stopped(stopped: crate::hold::Stopped, size: (u16, u16), cell: CellPixels) -> Self {
        // Nothing can arrive: both senders are gone.
        let (_, output) = crate::wake::feed();
        let (_, finished) = mpsc::channel();
        let name = stopped.job.name.clone();
        let channels = (output, finished);
        let writer = Box::new(io::sink());
        let mut session = Self::around(&name, Link::Gone, writer, channels, (size, cell));
        session.take_in(&stopped.output, true);
        // What it said of itself was said by a program that's gone.
        session.reports.clear();
        session.exited = true;
        session.stopped = Some(stopped);
        session
    }

    /// Whether it has started and gone quiet, so it's ready for what's typed at it.
    pub fn settled(&self, quiet: std::time::Duration) -> bool {
        self.wrote.is_some_and(|at| at.elapsed() >= quiet)
    }

    /// Whether this can be left running after Cellix goes.
    pub fn can_outlive(&self) -> bool {
        matches!(self.link, Link::Held(_)) && !self.exited
    }

    /// Whether comments can go here.
    /// Whether it runs a task, whose output is kept so its errors can be read once it ends.
    /// Whether its program runs: for an ACP agent's conversation, the agent or a command it had
    /// Cellix run, which never say they ended the way a terminal's program does.
    pub fn running(&self) -> bool {
        match &self.acp {
            Some(tab) => tab.acp.running(),
            None => !self.exited,
        }
    }

    /// What it is, in the words a question about ending it uses: "Claude Code's conversation",
    /// "Codex's conversation in api" (a folder other than the workspace's, `root`), "the shell
    /// in Terminal 2", "cargo in Terminal 3", never a session's id.
    pub fn in_words(&self, root: &Path) -> String {
        let label = self.label();
        if self.acp.is_some() {
            let folder = (self.folder.as_deref())
                .filter(|folder| *folder != root)
                .and_then(Path::file_name);
            return match folder {
                Some(folder) => format!(
                    "{}'s conversation in {}",
                    self.name,
                    folder.to_string_lossy()
                ),
                None => format!("{}'s conversation", self.name),
            };
        }
        if self.shell {
            return match self.running_program() {
                Some(program) => format!("{program} in {label}"),
                None => format!("the shell in {label}"),
            };
        }
        label
    }

    /// Whether a host of its own holds its program, which runs on whatever this Cellix does.
    pub fn held(&self) -> bool {
        matches!(self.link, Link::Held(_))
    }

    pub fn task(&self) -> bool {
        self.printed.is_some()
    }

    pub fn agent(&self) -> bool {
        !self.exited && !self.shell && !self.browser
    }

    /// What names it among the sessions here from one run to the next: its host's socket,
    /// or the record it left when it stopped, which is named the same.
    pub fn kept_as(&self) -> Option<String> {
        #[cfg(test)]
        if let Some(kept) = &self.kept_for_test {
            return Some(kept.clone());
        }
        match &self.stopped {
            Some(stopped) => stopped.key(),
            None => Some(self.socket()?.file_stem()?.to_string_lossy().into_owned()),
        }
    }

    /// What names it while it runs: what it's kept as, or else its number here.
    pub fn tab_key(&self) -> String {
        self.kept_as()
            .unwrap_or_else(|| format!("tab-{}", self.serial))
    }

    /// The socket of the host it runs under, beside which its agent's hooks leave word.
    pub fn socket(&self) -> Option<&Path> {
        match &self.link {
            #[cfg(unix)]
            Link::Held(held) => Some(held.socket.as_path()),
            // Nothing is held off Unix: there `Held` has no values.
            #[cfg(not(unix))]
            Link::Held(held) => match *held {},
            _ => None,
        }
    }

    /// Keeps its record to resume, before Stop and Quit tells it to stop (`Held::keep_to_quit`):
    /// none where no host holds it.
    pub fn keep_to_quit(&self) -> Option<Result<(), String>> {
        #[cfg(unix)]
        if let Link::Held(held) = &self.link {
            return Some(held.keep_to_quit());
        }
        None
    }

    /// Which launch it shows, where a host holds it: its socket and token.
    #[cfg(unix)]
    pub(crate) fn host(&self) -> Option<crate::ledger::Host> {
        match &self.link {
            Link::Held(held) => Some((held.socket.clone(), held.id().map(str::to_string))),
            _ => None,
        }
    }

    /// Whether its host was heard to say its program ended, though its output is still read.
    pub fn heard_to_end(&self) -> bool {
        matches!(&self.link, Link::Held(held) if held.program_ended())
    }

    /// Bytes queued to its host and not yet written.
    #[cfg(all(test, unix))]
    pub(crate) fn unwritten(&self) -> usize {
        match &self.link {
            Link::Held(held) => held.unwritten(),
            _ => 0,
        }
    }

    /// Its host's connection goes, as where the host lets a viewer go.
    #[cfg(all(test, unix))]
    pub(crate) fn cut_off(&self) {
        if let Link::Held(held) = &self.link {
            held.leave();
        }
    }

    /// How full its agent's context is, as the tab says it: `62%`.
    pub fn context(&self) -> Option<String> {
        let percent = self.usage.as_ref()?.percent()?;
        Some(format!("{percent}%"))
    }

    /// Takes in what the program wrote, with its pictures lifted out in order, so a reply
    /// goes back ahead of anything the terminal says about what came after. Says whether
    /// any of it reached the screen: text inside a synchronized update waits in the parser
    /// until the update ends, and changes nothing until then.
    ///
    /// What a joined host kept (`past`) is the program's past: the questions it asked its
    /// terminal then were answered then, and are taken in for what they change but never
    /// answered again. Answered as the past was shown, the answers reached the program as its
    /// input long after it stopped waiting for them: typed at a shell's prompt, or read by Codex
    /// on every rejoin.
    fn take_in(&mut self, bytes: &[u8], past: bool) -> bool {
        let mut shown = false;
        for piece in self.scanner.feed(bytes) {
            match piece {
                Piece::Text(text) => {
                    self.answer_about_cells(&text, past);
                    self.forget_on_clear(&text);
                    let (was, held) = (self.updating(), self.parser.sync_bytes_count());
                    self.advance(&text);
                    if past {
                        self.forget_answers();
                    }
                    let kept = self.parser.sync_bytes_count();
                    shown |= match (was, self.updating()) {
                        // Not holding now: whatever came is on the screen.
                        (_, false) => true,
                        // All of it held, unless an update ended and another began.
                        (true, true) => kept < held + text.len(),
                        // An update began: anything besides its start went to the screen.
                        (false, true) => text.len() > kept + UPDATE_START.len(),
                    };
                }
                Piece::Graphics(command) => {
                    // Text inside a synchronized update waits in the parser, cursor moves
                    // included, and a picture goes wherever the cursor is.
                    self.stop_sync();
                    let mut outcome = self.protocol.command(&command);
                    if past {
                        outcome.reply = None;
                    }
                    self.follow(outcome);
                    shown = true;
                }
                Piece::Status(payload) => {
                    if let Some(report) = crate::program::parse(&payload) {
                        self.reports.push((report, self.replaying));
                    }
                }
            }
        }
        shown
    }

    /// Whether a synchronized update is under way, its text held in the parser.
    fn updating(&self) -> bool {
        self.parser.sync_timeout().sync_timeout().is_some()
    }

    /// When a synchronized update under way runs out of time, if one is.
    pub fn update_deadline(&self) -> Option<std::time::Instant> {
        self.parser.sync_timeout().sync_timeout()
    }

    /// Ends a synchronized update its program never ended, once its time is up, as a
    /// terminal does. The parser only checks the time when more comes, so a program killed
    /// halfway through one left its pane as it was until two megabytes more arrived. Says
    /// whether it ended one.
    fn end_overdue_update(&mut self, now: std::time::Instant) -> bool {
        if self
            .update_deadline()
            .is_some_and(|deadline| now >= deadline)
        {
            self.stop_sync();
            return true;
        }
        false
    }

    /// Flushes the text a synchronized update holds onto the screen, counting the lines it
    /// scrolls as `advance` counts them.
    fn stop_sync(&mut self) {
        self.counted(&[], |session| session.parser.stop_sync(&mut session.term));
    }

    /// What the terminal emulator would answer of what it was just shown, which isn't answered
    /// when that is the program's past. Anything else it heard, as a title, stands.
    fn forget_answers(&mut self) {
        if let Ok(mut events) = self.events.0.lock() {
            events.retain(|event| {
                !matches!(
                    event,
                    TermEvent::PtyWrite(_)
                        | TermEvent::ColorRequest(..)
                        | TermEvent::TextAreaSizeRequest(_)
                )
            });
        }
    }

    /// How much at the start of its output is what a joined host kept, shown again.
    fn replayed(&self) -> usize {
        match &self.link {
            #[cfg(unix)]
            Link::Held(held) => held.replayed(),
            #[cfg(not(unix))]
            Link::Held(held) => match *held {},
            _ => 0,
        }
    }

    /// The one size question the terminal emulator leaves unanswered, unless it's the past.
    fn answer_about_cells(&mut self, text: &[u8], past: bool) {
        if self.cell.0 > 0 && !past && contains(text, b"\x1b[16t") {
            let reply = format!("\x1b[6;{};{}t", self.cell.1, self.cell.0);
            self.write(reply.as_bytes());
        }
        // A program that asks for SGR-Pixels (mode 1016) gets its mouse in the terminal's
        // pixels, as it asked, and a reply to its question about the mode, as a terminal
        // answers one. A terminal-browser in the pane takes its page's clicks by pixels:
        // cells put every click near the page's top left.
        if let Some(reply) = self.pixel_mouse.feed(text).filter(|_| !past) {
            self.write(reply.as_bytes());
        }
    }

    /// Clearing a screen takes its pictures with it.
    fn forget_on_clear(&mut self, text: &[u8]) {
        if contains(text, b"\x1b[2J") || contains(text, b"\x1b[3J") || contains(text, b"\x1bc") {
            let alternate = self.term.mode().contains(TermMode::ALT_SCREEN);
            self.pictures.retain(|p| p.alternate != alternate);
        }
        // The scrollback goes, and with it the lines the commands were on.
        if contains(text, b"\x1b[3J") || contains(text, b"\x1bc") {
            self.commands.clear();
            self.typing = None;
        }
    }

    fn follow(&mut self, outcome: Outcome) {
        if let Some(reply) = outcome.reply {
            self.write(reply.as_bytes());
        }
        match outcome.delete {
            Some(Delete::All) => self.pictures.clear(),
            Some(Delete::Image(image)) => self.pictures.retain(|p| p.image != image),
            Some(Delete::Placement(image, placement)) => {
                let same = |p: &Picture| p.image == image && p.placement == placement;
                self.pictures.retain(|p| !same(p));
            }
            None => {}
        }
        if let Some(shown) = outcome.show {
            self.place(shown);
        }
    }

    /// Puts a picture at the cursor, in place of the one it updates.
    fn place(&mut self, shown: Shown) {
        if self.browser_failure.is_some() {
            return;
        }
        self.browser_painted |= self.browser;
        let (width, height) = (self.cell.0.max(1) as f32, self.cell.1.max(1) as f32);
        let columns = shown
            .columns
            .map_or(shown.bitmap.width as f32 / width, f32::from);
        let rows = shown
            .rows
            .map_or(shown.bitmap.height as f32 / height, f32::from);
        let grid = self.term.grid();
        let cursor = grid.cursor.point;
        let line = grid.history_size() + cursor.line.0.max(0) as usize;
        let same = |p: &Picture| p.image == shown.image && p.placement == shown.placement;
        self.pictures.retain(|p| !same(p));
        if self.pictures.len() >= MAX_PICTURES {
            self.pictures.remove(0);
        }
        self.pictures.push(Picture {
            image: shown.image,
            placement: shown.placement,
            bitmap: shown.bitmap,
            line,
            column: cursor.column.0 as u16,
            columns,
            rows,
            offset: (
                f32::from(shown.offset.0) / width,
                f32::from(shown.offset.1) / height,
            ),
            layer: shown.layer,
            alternate: self.term.mode().contains(TermMode::ALT_SCREEN),
        });
        if !shown.cursor_stays {
            let down = "\r\n".repeat(rows.ceil() as usize);
            self.advance(down.as_bytes());
        }
    }

    fn draw_pictures(&self, grid: &mut Grid, area: Rect, theme: &Theme) {
        let alternate = self.term.mode().contains(TermMode::ALT_SCREEN);
        let top = self.term.grid().history_size() as i64 - self.term.grid().display_offset() as i64;
        let mut pictures: Vec<&Picture> = self.pictures.iter().collect();
        pictures.retain(|p| p.alternate == alternate);
        pictures.sort_by_key(|p| p.layer);
        for picture in pictures {
            let row = picture.line as i64 - top;
            if row >= area.h as i64 || row + (picture.rows.ceil() as i64) < 0 {
                continue;
            }
            grid.paint.push(Paint::Image {
                bounds: Bounds::cells(
                    (area.x + picture.column) as f32 + picture.offset.0,
                    area.y as f32 + row as f32 + picture.offset.1,
                    picture.columns,
                    picture.rows,
                ),
                clip: Bounds::inset(area, 0.0, 0.0),
                bitmap: picture.bitmap.clone(),
                color: theme.text.fg,
            });
        }
    }

    /// Whether closing this would stop something: an agent, a shell running a command rather
    /// than waiting at its prompt, or anything an earlier Cellix left running, which is never
    /// stopped without asking.
    pub fn busy(&self) -> bool {
        // A task is a task whatever it's called: one called Browser or Terminal runs its
        // command, and is busy until it ends (9502151b review, 6).
        if self.exited || (self.browser && !self.task()) {
            return false;
        }
        if self.task() {
            return true;
        }
        self.left_by_earlier() || !self.shell || !self.waits_at_prompt()
    }

    /// Whether its host was left by a Cellix from before hosts said who they are, joined
    /// without proof that it's this workspace's: never stopped without asking the person.
    pub fn left_by_earlier(&self) -> bool {
        matches!(&self.link, Link::Held(held) if held.left_by_earlier())
    }

    /// Whether its program is known to have ended: one of Cellix's own was reaped, and a
    /// host's said so. A host's connection that only went says nothing of its program.
    pub fn seen_to_end(&self) -> bool {
        self.exited
            && match &self.link {
                Link::Own { .. } => true,
                Link::Held(held) => held.program_ended(),
                Link::Gone => false,
            }
    }

    /// Whether it runs on whatever here would stop it: what an earlier Cellix left running,
    /// until the person agrees to stop it by closing its tab. The one rule every way of
    /// stopping keeps (`stop`, `Dock::close`), so none, `cellix server stop`, quitting, an
    /// agent's Stop, its parent's end, a task run again or a move, ends it unasked (972979ce
    /// review, 1, 2 and 4).
    pub fn runs_on(&self) -> bool {
        !self.exited && !self.agreed && self.left_by_earlier()
    }

    /// Whether the program in front is the shell itself, waiting for a command.
    fn waits_at_prompt(&self) -> bool {
        match &self.link {
            #[cfg(unix)]
            Link::Own { master, pid, .. } => {
                let front = master.process_group_leader();
                front.is_some() && front.map(|p| p as u32) == *pid
            }
            // A console can't say what's in front of it, so a shell closes as Windows Terminal
            // closes one, without asking. An agent still asks.
            #[cfg(not(unix))]
            Link::Own { .. } => true,
            Link::Held(held) => held.at_prompt(),
            Link::Gone => true,
        }
    }

    /// Whether what's typed now goes to a shell's prompt, as a command.
    fn typing_a_command(&self) -> bool {
        let alternate = self.term.mode().contains(TermMode::ALT_SCREEN);
        self.shell && !self.exited && !alternate && self.waits_at_prompt()
    }

    /// Where the cursor is, counting lines from the top of the scrollback.
    fn cursor_place(&self) -> (usize, u16) {
        let grid = self.term.grid();
        let point = grid.cursor.point;
        let line = grid.history_size() as i32 + point.line.0;
        (line.max(0) as usize, point.column.0 as u16)
    }

    /// Notes where a command starts, from the first key typed at the prompt.
    fn note_typing(&mut self) {
        if self.typing.is_none() && self.typing_a_command() {
            self.typing = Some(self.cursor_place());
        }
    }

    /// The command typed at the prompt was entered.
    fn note_entered(&mut self) {
        if let Some(start) = self.typing.take() {
            self.commands.push(start);
        }
    }

    /// Sends the program `bytes`, in order with all else sent it, without waiting on it:
    /// what it hasn't read yet waits on a thread of its own (`outbox.rs`).
    pub fn write(&mut self, bytes: &[u8]) {
        self.sends(bytes);
    }

    /// Writes `bytes` as `write` does, and says whether they were taken: they're refused, all of
    /// them, by a program that has left megabytes unread, where more would only pile up.
    fn sends(&mut self, bytes: &[u8]) -> bool {
        let taken = self.writer.write_all(bytes).is_ok();
        let _ = self.writer.flush();
        taken
    }

    /// Tells a program that asked to hear of it (focus reporting, DECSET 1004) whether the
    /// person's keys come to it now: `CSI I` as they come, `CSI O` as they go, as a terminal
    /// says its window gained or lost focus, and only when that differs from what it was last
    /// told. Claude Code takes it that it has them, and draws its prompt's cursor until it
    /// hears otherwise, so one that has just asked is told at once only where it hasn't; one
    /// joined again is told either way. A program that never asked is sent nothing.
    pub fn tell_keys(&mut self, keys: bool) {
        if self.exited || !self.term.mode().contains(TermMode::FOCUS_IN_OUT) {
            self.told_keys = None;
            return;
        }
        let known = self.told_keys.or((!self.rejoined).then_some(true));
        if known != Some(keys) {
            self.write(if keys { b"\x1b[I" } else { b"\x1b[O" });
        }
        self.told_keys = Some(keys);
    }

    /// Whether what the program copies now follows the person's own key, paste or press here,
    /// as a copy they asked for does. Without one it's the program's own doing, or what a
    /// joined host shows again, and the person's clipboard is left as they had it.
    fn copy_follows_a_press(&self) -> bool {
        self.pressed
            .is_some_and(|at| at.elapsed() < COPY_AFTER_PRESS)
    }

    /// Takes in what the program wrote. Returns true if the screen changed.
    pub fn poll(&mut self, theme: &Theme) -> bool {
        // An ACP agent's news is the app's to take (`App::poll_acp`): it reads files the
        // editor has open.
        if self.acp.is_some() {
            return false;
        }
        let mut changed = self.end_overdue_update(std::time::Instant::now());
        let mut came = false;
        while let Some(bytes) = self.output.take() {
            // Counted before the chunk was passed on, so a chunk of the past is known for it.
            let past = self.taken < self.replayed();
            self.taken = self.taken.saturating_add(bytes.len());
            changed |= self.take_in(&bytes, past);
            if let Some(trace) = &mut self.output_trace {
                trace.record(
                    crate::prof::PtyTrace::now(),
                    bytes.len(),
                    self.output.waiting() + 1,
                );
            }
            if let Some(kept) = &mut self.printed {
                kept.extend_from_slice(&bytes);
                // A task that prints without end keeps its last few megabytes.
                if kept.len() > PRINTED_MOST {
                    kept.drain(..kept.len() - PRINTED_MOST / 2);
                }
            }
            self.wrote = Some(std::time::Instant::now());
            came = true;
        }
        // What a joined host kept comes first, all at once.
        self.replaying &= !came;
        if self.watching {
            self.follow_program_size();
        }
        let events = self.events.0.lock().map(|mut e| std::mem::take(&mut *e));
        for event in events.unwrap_or_default() {
            // The person's Cellix answers what the program asks its terminal; two answers
            // would reach it as keys.
            if self.watching
                && matches!(
                    event,
                    TermEvent::PtyWrite(_)
                        | TermEvent::ColorRequest(..)
                        | TermEvent::TextAreaSizeRequest(_)
                )
            {
                continue;
            }
            match event {
                TermEvent::PtyWrite(text) => self.write(text.as_bytes()),
                // A program that takes the mouse selects and copies for itself, through the
                // terminal's clipboard, which here is Cellix.
                TermEvent::ClipboardStore(_, text) if self.copy_follows_a_press() => {
                    self.copied = Some(text);
                    changed = true;
                }
                TermEvent::ColorRequest(index, format) => {
                    let color = asked_colour(index, theme);
                    let reply = format(TermRgb {
                        r: color.0,
                        g: color.1,
                        b: color.2,
                    });
                    self.write(reply.as_bytes());
                }
                TermEvent::Title(title) => {
                    changed |= self.title.as_deref() != Some(title.as_str());
                    self.title = Some(title);
                }
                TermEvent::ResetTitle => {
                    changed |= self.title.take().is_some();
                }
                TermEvent::Bell => {
                    self.bells = self.bells.wrapping_add(1);
                    changed = true;
                }
                TermEvent::TextAreaSizeRequest(format) => {
                    let reply = format(WindowSize {
                        num_lines: self.size.1,
                        num_cols: self.size.0,
                        cell_width: self.cell.0.max(1),
                        cell_height: self.cell.1.max(1),
                    });
                    self.write(reply.as_bytes());
                }
                _ => {}
            }
        }
        if !self.exited
            && let Ok(code) = self.finished.try_recv()
        {
            // Even an exit status of zero can just be a launcher that
            // drew a splash and quit before anyone could use the page.
            if self.browser
                && (!self.browser_painted
                    || code != Some(0)
                    || (self.pressed.is_none() && self.born.elapsed() < FAILED_START))
            {
                self.browser_failure = Some(BrowserFailure::Exit(code));
                self.pictures.clear();
            }
            self.exited = true;
            // Its end seen here is what settles a move's word that it may still run here, and
            // the one thing that does (#137).
            #[cfg(unix)]
            if self.seen_to_end()
                && let Link::Held(held) = &self.link
            {
                held.settle_seen();
            }
            changed = true;
        }
        changed | self.follow_foreground()
    }

    /// A watcher's screen takes the program's size, as its host says it.
    fn follow_program_size(&mut self) {
        let Link::Held(held) = &self.link else {
            return;
        };
        let Some([columns, rows, width, height]) = held.program_size() else {
            return;
        };
        let size = (columns, rows);
        if size == self.size || columns == 0 || rows == 0 {
            return;
        }
        let cell = (width / columns.max(1), height / rows.max(1));
        self.size = size;
        self.cell = cell;
        self.selection = None;
        self.term.resize(Size {
            columns: columns as usize,
            lines: rows as usize,
        });
        self.renumber();
    }

    /// The columns and rows the program was last given.
    pub(crate) fn size(&self) -> (u16, u16) {
        self.size
    }

    pub fn resize(&mut self, size: (u16, u16), cell: CellPixels) {
        if (size == self.size && cell == self.cell) || size.0 == 0 || size.1 == 0 {
            return;
        }
        self.size = size;
        self.cell = cell;
        self.selection = None;
        match &self.link {
            Link::Own { master, .. } => {
                let _ = master.resize(pty_size(size, cell));
            }
            Link::Held(held) => {
                let pixels = pty_size(size, cell);
                held.resize(size, (pixels.pixel_width, pixels.pixel_height));
            }
            Link::Gone => {}
        }
        self.term.resize(Size {
            columns: size.0 as usize,
            lines: size.1 as usize,
        });
        // Reflowed, its lines aren't the ones a window holds.
        self.renumber();
    }

    pub fn key(&mut self, key: KeyEvent) {
        self.pressed = Some(std::time::Instant::now());
        if let Some(tab) = &mut self.acp {
            tab.key(key);
            return;
        }
        let application = self.term.mode().contains(TermMode::APP_CURSOR);
        // A shell's line editor understands Meta-b/f even when it has no binding
        // for modified cursor keys. Leave those keys intact in agents and TUIs.
        let mut sent = key;
        if self.shell
            && !self.keeps_own_screen()
            && key.mods.alt
            && !key.mods.ctrl
            && !key.mods.shift
        {
            sent.key = match key.key {
                Key::Left => Key::Char('b'),
                Key::Right => Key::Char('f'),
                other => other,
            };
        }
        if self.shell && !self.keeps_own_screen() && sent.mods == cellix_input::Mods::default() {
            // A bare zsh need not bind Home or End. Readline and ZLE both
            // understand the corresponding line motions.
            sent = match sent.key {
                Key::LineStart | Key::Home => KeyEvent::ctrl('a'),
                Key::End => KeyEvent::ctrl('e'),
                _ => sent,
            };
        }
        let bytes = key_bytes(sent, application);
        self.term.scroll_display(Scroll::Bottom);
        self.selection = None;
        // One that's refused isn't part of what stands there.
        if !self.sends(&bytes) {
            return;
        }
        self.typed.key(key);
        self.track_line(key);
        match key.key {
            Key::Enter => self.note_entered(),
            // The line is thrown away, and the next prompt starts a new one.
            Key::Char('c' | 'C') if key.mods.ctrl => self.typing = None,
            _ => self.note_typing(),
        }
    }

    /// Follows the line being typed at an agent's prompt, and what's sent while it works.
    fn track_line(&mut self, key: KeyEvent) {
        if !self.agent() {
            return;
        }
        let plain = !key.mods.ctrl && !key.mods.alt;
        match key.key {
            Key::Enter if plain && !key.mods.shift => {
                let line = std::mem::take(&mut self.draft_line);
                let line = line.trim();
                if self.doing == Doing::Working && !line.is_empty() {
                    self.queued.push(line.to_string());
                } else {
                    // Sent to an agent at rest: it takes the message up at once.
                    self.queued.clear();
                }
            }
            Key::Char('c' | 'C' | 'u' | 'U') if key.mods.ctrl => self.draft_line.clear(),
            Key::Esc => {}
            Key::Backspace => {
                self.draft_line.pop();
            }
            Key::Char(c) if plain => self.draft_line.push(c),
            _ => {}
        }
    }

    /// What its agent is doing now. Once it stops working it has taken up what was queued.
    pub fn set_doing(&mut self, doing: Doing) {
        if doing != Doing::Working {
            self.queued.clear();
        }
        self.doing = doing;
    }

    /// The messages that wait for its agent's turn to end, oldest first: none once it isn't
    /// working, since it has taken them up by then.
    pub fn queued(&self) -> &[String] {
        if self.doing == Doing::Working {
            &self.queued
        } else {
            &[]
        }
    }

    /// What the person pasted, or why the program has none of it: of this paste, whatever became
    /// of a key or a paste before it. Of a program that a host runs, that it went says it was
    /// handed to the host, whose own queue to the program can still be full.
    pub fn paste(&mut self, text: &str) -> Result<(), Unpasted> {
        self.pressed = Some(std::time::Instant::now());
        // Refused, it's no part of what stands there: not of the person's draft, nor of the
        // line the next Enter sends.
        if !self.put(text) {
            return Err(Unpasted::Unread);
        }
        self.typed.pasted(text);
        if self.agent() {
            let line = text.lines().next().unwrap_or_default();
            self.draft_line.extend(line.chars().take(PASTE_COUNTED));
        }
        Ok(())
    }

    /// The same of files' names, unless one can't be typed: a line's end in a name is Enter to a
    /// program, and sends what was written there, a tab completes, and without them it's another
    /// file's name. A chat agent's box is written in, and takes any.
    pub fn paste_names(&mut self, names: &str) -> Result<(), Unpasted> {
        if self.acp.is_none() && names.chars().any(char::is_control) {
            return Err(Unpasted::Control);
        }
        self.paste(names)
    }

    /// Text as a paste: bracketed where the program asked for that. It goes in one write, whole
    /// or not at all: of three, the marks at its end could be refused alone, and the program
    /// would take every key after it for more of the paste. Says whether it went.
    fn put(&mut self, text: &str) -> bool {
        if let Some(tab) = &mut self.acp {
            tab.paste(text);
            return true;
        }
        self.term.scroll_display(Scroll::Bottom);
        let text = &pasteable(text);
        let went = if self.term.mode().contains(TermMode::BRACKETED_PASTE) {
            self.sends(format!("\x1b[200~{text}\x1b[201~").as_bytes())
        } else {
            self.sends(text.replace('\n', "\r").as_bytes())
        };
        if went {
            self.note_typing();
        }
        went
    }

    /// Sends a whole message, as if typed and entered. Where its text was refused there's no
    /// Enter either: that would send what the person had begun there.
    pub fn send_line(&mut self, text: &str) -> Result<(), Unpasted> {
        if let Some(tab) = &mut self.acp {
            tab.paste(text);
            tab.submit();
            return Ok(());
        }
        self.deliver(text)?;
        self.enter()
    }

    /// Types a message from an agent in, as a paste, for `submit` to enter a moment later, so
    /// the program sees the two apart. Where it's refused, there's nothing to enter.
    pub fn deliver(&mut self, text: &str) -> Result<(), Unpasted> {
        match self.put(text) {
            true => Ok(()),
            false => Err(Unpasted::Unread),
        }
    }

    /// Enters what `deliver` typed, and whatever the person had begun with it.
    pub fn submit(&mut self) -> Result<(), Unpasted> {
        if let Some(tab) = &mut self.acp {
            tab.submit();
        } else {
            self.enter()?;
            self.typed.draft = 0;
        }
        self.prompted = Some(std::time::Instant::now());
        Ok(())
    }

    /// Enter, behind text of Cellix's own that went.
    fn enter(&mut self) -> Result<(), Unpasted> {
        if !self.sends(b"\r") {
            return Err(Unpasted::Unentered);
        }
        self.note_entered();
        Ok(())
    }

    /// What its row says while it's kept only because the agent that started it can't be
    /// reached, and how to stop it (#137, A2).
    pub fn unreached_line(&self) -> Option<String> {
        if !self.parent_unreached {
            return None;
        }
        let parent = self.member.as_ref()?.parent.as_deref()?;
        Some(format!(
            "{parent}, which started it, can't be reached: close its tab to stop it"
        ))
    }

    /// The process its program runs as, where that can be known: what a hook's report names
    /// to say which session it's about.
    pub fn program_pid(&self) -> Option<u32> {
        match &self.link {
            Link::Own { pid, .. } => *pid,
            Link::Held(_) => {
                let text = std::fs::read_to_string(self.socket()?.with_extension("pid")).ok()?;
                text.trim().parse().ok()
            }
            Link::Gone => None,
        }
    }

    /// The folders a path its output names may be from, in the order to look: the one its
    /// agent (or the program in front of its shell, or the shell) is in now, then the one it
    /// was started in. The project's own folder comes after these, and is the caller's.
    pub fn folders(&self) -> Vec<std::path::PathBuf> {
        let now = (self.agent_pid().or_else(|| self.program_pid()))
            .and_then(crate::hold::folder_of_process);
        let mut folders: Vec<std::path::PathBuf> = now.into_iter().collect();
        if let Some(folder) = &self.folder
            && !folders.contains(folder)
        {
            folders.push(folder.clone());
        }
        folders
    }

    /// The name other agents reach it by.
    pub fn called(&self) -> Option<&str> {
        self.member.as_ref().map(|m| m.name.as_str())
    }

    fn wants_mouse(&self) -> bool {
        self.term.mode().intersects(TermMode::MOUSE_MODE)
    }

    /// Reports the mouse to a program that asked, in the SGR form they all read: in cells,
    /// or in the terminal's pixels when the program asked for those (mode 1016).
    fn report_mouse(&mut self, button: u8, spot: Spot, fine: (f32, f32), press: bool) {
        let report = mouse_report(
            button,
            spot,
            fine,
            self.cell,
            self.pixel_mouse.on,
            self.size,
            press,
        );
        self.write(report.as_bytes());
    }

    pub fn wheel(&mut self, up: bool, spot: Spot, fine: (f32, f32)) {
        if self.wants_mouse() {
            self.report_mouse(if up { 64 } else { 65 }, spot, fine, true);
        } else if self.term.mode().contains(TermMode::ALT_SCREEN) {
            let key = KeyEvent::plain(if up { Key::Up } else { Key::Down });
            for _ in 0..WHEEL_LINES {
                self.key(key);
            }
        } else {
            let lines = if up { WHEEL_LINES } else { -WHEEL_LINES };
            self.term.scroll_display(Scroll::Delta(lines));
        }
    }

    /// A press, drag or release at `spot`. Text selected here is returned on release, so
    /// the pane copies the way a terminal does. A Shift+click ends the selection where it
    /// lands, from where it started or the last click, however far it has scrolled since. With
    /// Shift held a press selects even where the program takes the mouse, as in any terminal.
    pub fn mouse(
        &mut self,
        kind: MouseKind,
        spot: Spot,
        fine: (f32, f32),
        shift: bool,
    ) -> Option<String> {
        if kind != MouseKind::Move {
            self.pressed = Some(std::time::Instant::now());
        }
        let own = match kind {
            MouseKind::Left => {
                self.selecting = shift || !self.wants_mouse();
                self.selecting
            }
            MouseKind::Drag | MouseKind::Up => self.selecting || !self.wants_mouse(),
            _ => !self.wants_mouse(),
        };
        if !own {
            match kind {
                MouseKind::Left => self.report_mouse(0, spot, fine, true),
                MouseKind::Up => self.report_mouse(0, spot, fine, false),
                MouseKind::Drag => self.report_mouse(32, spot, fine, true),
                MouseKind::Right => {
                    self.report_mouse(2, spot, fine, true);
                    self.report_mouse(2, spot, fine, false);
                }
                MouseKind::Move if self.term.mode().contains(TermMode::MOUSE_MOTION) => {
                    self.report_mouse(35, spot, fine, true);
                }
                _ => {}
            }
            return None;
        }
        let at = self.place_at(spot);
        match kind {
            MouseKind::Left => {
                let anchor = self
                    .selection
                    .filter(|_| shift)
                    .map_or(at, |(from, _)| from);
                self.selection = Some((anchor, at));
            }
            MouseKind::Drag => {
                if let Some(selection) = &mut self.selection {
                    selection.1 = at;
                }
            }
            MouseKind::Up => {
                self.selecting = false;
                return self.selected_text();
            }
            _ => {}
        }
        None
    }

    /// Shows its live screen, where an agent asks what it asks, wherever the scrollback was.
    pub fn show_live(&mut self) {
        self.term.scroll_display(Scroll::Bottom);
    }

    /// Moves what's shown down the scrollback by `lines`, up it when negative, as a selection
    /// held past the screen's edge does.
    pub fn scroll_lines(&mut self, lines: isize) {
        let lines = i32::try_from(-lines).unwrap_or(0);
        self.term.scroll_display(Scroll::Delta(lines));
    }

    /// Takes the end of a selection being dragged here to what's at `spot` now, after what's
    /// shown has moved under the pointer.
    pub fn drag_to(&mut self, spot: Spot) {
        if !self.selecting {
            return;
        }
        let at = self.place_at(spot);
        if let Some(selection) = &mut self.selection {
            selection.1 = at;
        }
    }

    /// The line at the top of the screen, counting from the top of the scrollback.
    fn top(&self) -> usize {
        let grid = self.term.grid();
        grid.history_size().saturating_sub(grid.display_offset())
    }

    /// The place in the text shown at a spot on the screen.
    fn place_at(&self, (x, y): Spot) -> Place {
        (x, self.top() + usize::from(y))
    }

    /// A line of the text, counting from the top of the scrollback, while it's kept.
    fn line_text(&self, line: usize) -> Option<String> {
        let grid = self.term.grid();
        let history = grid.history_size();
        let y = i32::try_from(line).ok()? - history as i32;
        if line >= history + self.term.screen_lines() {
            return None;
        }
        let row = &grid[Line(y)];
        let text: String = (0..self.term.columns()).map(|x| row[Column(x)].c).collect();
        Some(text.trim_end().to_string())
    }

    /// The selection in reading order.
    fn ordered(&self) -> Option<(Place, Place)> {
        let (a, b) = self.selection?;
        Some(if (a.1, a.0) <= (b.1, b.0) {
            (a, b)
        } else {
            (b, a)
        })
    }

    fn selected_text(&self) -> Option<String> {
        let (from, to) = self.ordered()?;
        if from == to {
            return None;
        }
        let mut lines = Vec::new();
        for line in from.1..=to.1 {
            let chars: Vec<char> = self.line_text(line)?.chars().collect();
            let start = if line == from.1 { from.0 as usize } else { 0 };
            let end = if line == to.1 {
                (to.0 as usize + 1).min(chars.len())
            } else {
                chars.len()
            };
            let line: String = chars.get(start..end).unwrap_or_default().iter().collect();
            lines.push(line.trim_end().to_string());
        }
        Some(lines.join("\n"))
    }

    /// What's selected, while something is, and where it is on the screen: its first and
    /// last places in reading order, held to the screen's edges where it runs past them.
    pub fn selection(&self) -> Option<(String, Spot, Spot)> {
        let (from, to) = self.ordered()?;
        let text = self.selected_text().filter(|t| !t.trim().is_empty())?;
        let (top, lines) = (self.top(), self.term.screen_lines());
        let last = lines.saturating_sub(1) as u16;
        let right = self.term.columns().saturating_sub(1) as u16;
        let shown = |(x, line): Place| -> Spot {
            match line.checked_sub(top) {
                None => (0, 0),
                Some(y) if y >= lines => (right, last),
                Some(y) => (x, y as u16),
            }
        };
        Some((text, shown(from), shown(to)))
    }

    /// Whether any of the selection is on the screen.
    pub fn selection_shows(&self) -> bool {
        let (top, lines) = (self.top(), self.term.screen_lines());
        self.ordered()
            .is_some_and(|(from, to)| from.1 < top + lines && to.1 >= top)
    }

    /// The command that printed where the selection starts, as `command_at` says.
    pub fn selection_command(&self) -> Option<String> {
        let (from, _) = self.ordered()?;
        self.command_at(from.1)
    }

    pub fn clear_selection(&mut self) {
        self.selection = None;
    }

    /// The command entered at the shell's prompt that printed a line, counting from the top
    /// of the scrollback, when the shell was at its prompt as it was typed.
    fn command_at(&self, line: usize) -> Option<String> {
        let &(start, column) = self.commands.iter().rev().find(|(at, _)| *at <= line)?;
        let command = self.logical_line(start, column);
        let command = command.trim();
        (!command.is_empty()).then(|| command.to_string())
    }

    /// The text from a place to the end of its line, following it across rows it wrapped to.
    fn logical_line(&self, start: usize, column: u16) -> String {
        let grid = self.term.grid();
        let history = grid.history_size() as i32;
        let columns = self.term.columns();
        let last = self.term.screen_lines() as i32 - 1;
        let mut text = String::new();
        let mut line = start as i32 - history;
        let mut from = column as usize;
        while line <= last && line >= -history {
            let row = &grid[Line(line)];
            for x in from.min(columns)..columns {
                let cell = &row[Column(x)];
                if !cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                    text.push(cell.c);
                }
            }
            let wrapped = row[Column(columns - 1)].flags.contains(Flags::WRAPLINE);
            if !wrapped {
                break;
            }
            line += 1;
            from = 0;
        }
        text.trim_end().to_string()
    }

    /// The `file:line` or file under a column of a visible row, as tracebacks and compilers
    /// print them, whole where a long one ran on past the row's end onto the rows under it.
    pub fn path_at(&self, (x, y): Spot) -> Option<(String, Option<usize>)> {
        let rows = self.rows();
        let (y, x) = (y as usize, x as usize);
        rows.get(y)?;
        let columns = self.term.columns();
        let offset = self.term.grid().display_offset() as i32;
        let wraps = |row: usize| {
            let line = Line(row as i32 - offset);
            let last = &self.term.grid()[line][Column(columns - 1)];
            last.flags.contains(Flags::WRAPLINE)
        };
        let (mut first, mut last) = (y, y);
        while first > 0 && wraps(first - 1) {
            first -= 1;
        }
        while last + 1 < rows.len() && wraps(last) {
            last += 1;
        }
        // The rows as the one line they were printed as, each wrapped row its whole width.
        let mut text = String::new();
        let mut at = 0;
        for (row, line) in rows.iter().enumerate().take(last + 1).skip(first) {
            let mut chars: Vec<char> = line.chars().collect();
            if row < last {
                chars.resize(columns, ' ');
            }
            if row == y {
                let before = chars.get(..x).filter(|_| x < chars.len())?;
                at = text.len() + before.iter().map(|c| c.len_utf8()).sum::<usize>();
            }
            text.extend(chars);
        }
        place_in(&text, text[..at].chars().count())
    }

    /// The web address under `spot`, found as a comment's are, and whole where a long one ran
    /// on past the row's end onto the rows under it.
    pub fn link_at(&self, (x, y): Spot) -> Option<String> {
        let rows = self.rows();
        let (y, x) = (y as usize, x as usize);
        rows.get(y)?;
        let columns = self.term.columns();
        let offset = self.term.grid().display_offset() as i32;
        let wraps = |row: usize| {
            let line = Line(row as i32 - offset);
            let last = &self.term.grid()[line][Column(columns - 1)];
            last.flags.contains(Flags::WRAPLINE)
        };
        let (mut first, mut last) = (y, y);
        while first > 0 && wraps(first - 1) {
            first -= 1;
        }
        while last + 1 < rows.len() && wraps(last) {
            last += 1;
        }
        // The rows as the one line they were printed as, each wrapped row its whole width.
        let mut text = String::new();
        let mut at = 0;
        for (row, line) in rows.iter().enumerate().take(last + 1).skip(first) {
            let mut chars: Vec<char> = line.chars().collect();
            if row < last {
                chars.resize(columns, ' ');
            }
            if row == y {
                let before = chars.get(..x).filter(|_| x < chars.len())?;
                at = text.len() + before.iter().map(|c| c.len_utf8()).sum::<usize>();
            }
            text.extend(chars);
        }
        let spans = crate::threads::web_spans(&text);
        let (start, end) = spans.into_iter().find(|(s, e)| (*s..*e).contains(&at))?;
        Some(text[start..end].to_string())
    }

    /// The comment a mention under `spot` names, as an agent writes one: "#33", "comment 33".
    pub fn comment_at(&self, (x, y): Spot) -> Option<u32> {
        let rows = self.rows();
        let row = rows.get(y as usize)?;
        let chars: Vec<char> = row.chars().collect();
        let at: usize = chars.get(..x as usize)?.iter().map(|c| c.len_utf8()).sum();
        let refs = crate::threads::comment_refs(row);
        refs.into_iter()
            .find(|(start, end, _)| (*start..*end).contains(&at))
            .map(|(.., id)| id)
    }

    /// The word under `spot` that could be an agent's name: its letters, digits, `-` and `_`.
    pub fn word_at(&self, (x, y): Spot) -> Option<String> {
        let rows = self.rows();
        let chars: Vec<char> = rows.get(y as usize)?.chars().collect();
        let x = x as usize;
        let part = |c: &char| c.is_ascii_alphanumeric() || *c == '-' || *c == '_';
        if !chars.get(x).is_some_and(part) {
            return None;
        }
        let start = chars[..x]
            .iter()
            .rposition(|c| !part(c))
            .map_or(0, |i| i + 1);
        let end = (chars[x..].iter())
            .position(|c| !part(c))
            .map_or(chars.len(), |i| x + i);
        Some(chars[start..end].iter().collect())
    }

    /// Every line it holds as text, the scrollback's first and the screen's after them.
    pub fn lines(&self) -> Vec<String> {
        // An ACP agent's tab has no terminal: its conversation, as words.
        if let Some(tab) = &self.acp {
            return tab.acp.session.as_text();
        }
        let grid = self.term.grid();
        let history = grid.history_size() as i32;
        let (columns, screen) = (self.term.columns(), self.term.screen_lines() as i32);
        (-history..screen)
            .map(|y| {
                let line = (0..columns)
                    .map(|x| grid[Point::new(Line(y), Column(x))].c)
                    .collect::<String>();
                line.trim_end().to_string()
            })
            .collect()
    }

    /// Whether the program keeps a screen of its own, as Claude Code does: then there's no
    /// scrollback here, only what it shows now.
    pub fn keeps_own_screen(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    /// Marks what Find found, and scrolls so the one it's on is in view.
    pub fn show_found(&mut self, found: Vec<(usize, u16, u16)>, at: Option<usize>) {
        self.found = found;
        self.found_at = at;
        let Some(&(line, ..)) = at.and_then(|at| self.found.get(at)) else {
            return;
        };
        let grid = self.term.grid();
        let history = grid.history_size() as i32;
        let top = history - grid.display_offset() as i32;
        let screen = self.term.screen_lines() as i32;
        let line = line as i32;
        if line < top || line >= top + screen {
            // A third of the way down, so what led to it shows too.
            let wanted = (line - screen / 3).clamp(0, history);
            self.term.scroll_display(Scroll::Delta(top - wanted));
        }
    }

    /// The row of its screen the match Find is on stands in, counted from the top; above or
    /// below the screen, a row before 0 or past its last.
    pub fn found_row(&self) -> Option<i32> {
        let &(line, ..) = self.found_at.and_then(|at| self.found.get(at))?;
        let grid = self.term.grid();
        let top = grid.history_size() as i32 - grid.display_offset() as i32;
        Some(line as i32 - top)
    }

    /// Lets go of what Find marked.
    pub fn clear_found(&mut self) {
        self.found.clear();
        self.found_at = None;
    }

    /// The screen as text, one string a row.
    pub fn rows(&self) -> Vec<String> {
        let offset = self.term.grid().display_offset() as i32;
        let (columns, lines) = (self.term.columns(), self.term.screen_lines());
        (0..lines as i32)
            .map(|y| {
                let line = (0..columns)
                    .map(|x| {
                        let point = Point::new(Line(y - offset), Column(x));
                        self.term.grid()[point].c
                    })
                    .collect::<String>();
                line.trim_end().to_string()
            })
            .collect()
    }

    /// Draws what it shows on `area`. `keys` says whether the person's keys come to it: its
    /// cursor shows only then, as its program is told (`tell_keys`), so the block a shell
    /// shows and the one Claude Code draws for itself come and go together.
    pub fn draw(&self, grid: &mut Grid, area: Rect, theme: &Theme, keys: bool) {
        self.draw_on(grid, area, theme, (keys, theme.sidebar.bg));
    }

    /// The cell its cursor is drawn in on `area`, where `draw` shows one.
    pub fn cursor_in(&self, area: Rect, keys: bool) -> Option<(u16, u16)> {
        let content = self.term.renderable_content();
        let cursor = content.cursor;
        let shown = keys
            && content.mode.contains(TermMode::SHOW_CURSOR)
            && cursor.shape != CursorShape::Hidden
            && content.display_offset == 0;
        let (x, y) = (cursor.point.column.0, cursor.point.line.0);
        let x = u16::try_from(x).ok().filter(|x| *x < area.w)?;
        let y = u16::try_from(y).ok().filter(|y| *y < area.h)?;
        shown.then_some((area.x + x, area.y + y))
    }

    /// Whether it's drawn as an agent's chat, whose neutral panels take the theme's colours.
    pub fn drawn_as_agent(&self) -> bool {
        self.agent() || self.agent_session.is_some() || self.agent_in_front().is_some()
    }

    /// Starts or stops numbering its lines, as windows on the state route start and stop
    /// watching it. Started, the numbers begin again.
    pub fn count_lines(&mut self, on: bool) {
        if on && !self.counting.on {
            self.counting.on = true;
            self.renumber();
        }
        self.counting.on = on;
    }

    pub fn numbering(&self) -> Numbering {
        self.counting.numbering
    }

    /// A new epoch: the lines are numbered again from the start of the history there is.
    fn renumber(&mut self) {
        let history = self.history();
        let numbering = &mut self.counting.numbering;
        numbering.epoch = numbering.epoch.wrapping_add(1);
        numbering.base = history;
    }

    /// Lines in its history: none on the alternate screen.
    pub fn history(&self) -> u32 {
        u32::try_from(self.term.grid().history_size()).unwrap_or(u32::MAX)
    }

    /// Passes what the program wrote to the terminal, counting the lines that scroll into its
    /// history.
    fn advance(&mut self, bytes: &[u8]) {
        self.counted(bytes, |session| {
            session.parser.advance(&mut session.term, bytes)
        });
    }

    /// Runs `flush`, which puts what the program wrote, `bytes`, or text the parser held, on
    /// the screen, counting the lines that scroll into its history. The main screen's history
    /// may hold `COUNT_ROOM` lines past its limit while counted, so every line that goes in
    /// adds one to it; the oldest go in a batch.
    fn counted(&mut self, bytes: &[u8], flush: impl FnOnce(&mut Self)) {
        let alternate = |term: &Term<Events>| term.mode().contains(TermMode::ALT_SCREEN);
        let main = !alternate(&self.term);
        let (limit, on) = (self.counting.limit, self.counting.on);
        if main && (on || self.counting.lifted) {
            let grid = self.term.grid_mut();
            if !on || grid.history_size() > limit + COUNT_ROOM / 2 {
                grid.update_history(limit);
            }
            if on {
                grid.update_history(limit + COUNT_ROOM);
            }
            self.counting.lifted = on;
        }
        let seen = self.unfollowable_in(bytes);
        let before = self.term.grid().history_size();
        flush(self);
        if !on {
            return;
        }
        self.counting.unfollowable |= seen;
        let after = self.term.grid().history_size();
        // Gone to the other screen and maybe back: the main one's history may have moved
        // while it wasn't the one to count.
        let switched = main == alternate(&self.term);
        if self.counting.unfollowable {
            // Until the parser lets go of what it holds, the clear may be yet to come.
            if !self.updating() {
                self.counting.unfollowable = false;
                self.renumber();
            } else if after != before {
                self.renumber();
            }
            return;
        }
        if !main && !switched {
            return;
        }
        let base = after
            .checked_sub(before)
            // At the room's end lines may have gone uncounted.
            .filter(|_| !switched && after < limit + COUNT_ROOM)
            .and_then(|grown| u32::try_from(grown).ok())
            .and_then(|grown| self.counting.numbering.base.checked_add(grown))
            .filter(|base| *base < u32::MAX / 2);
        match base {
            Some(base) => self.counting.numbering.base = base,
            None => self.renumber(),
        }
    }

    /// Whether `bytes`, after what came before them, hold what leaves lines that can't be
    /// followed, a sequence split across reads included. Keeps their end for the next.
    fn unfollowable_in(&mut self, bytes: &[u8]) -> bool {
        const KEEP: usize = 6;
        let tail = &mut self.counting.tail;
        let mut seam = std::mem::take(tail);
        seam.extend_from_slice(&bytes[..bytes.len().min(KEEP)]);
        let seen = (UNFOLLOWABLE.iter()).any(|s| contains(bytes, s) || contains(&seam, s));
        let kept = if bytes.len() >= KEEP {
            &bytes[bytes.len() - KEEP..]
        } else {
            &seam[seam.len().saturating_sub(KEEP)..]
        };
        *tail = kept.to_vec();
        seen
    }

    /// Line `line` as the state route numbers it, as data: in the history or on the screen.
    pub fn row(&self, line: u32) -> Option<program::Row> {
        let grid = self.term.grid();
        let at = i64::from(line) - i64::from(self.counting.numbering.base);
        let history = grid.history_size() as i64;
        if at < -history || at >= grid.screen_lines() as i64 {
            return None;
        }
        let row = &grid[Line(at as i32)];
        let cells = (0..grid.columns())
            .filter_map(|column| shown_cell(&row[Column(column)]))
            .collect();
        Some(row_of(cells))
    }

    /// The pictures it shows on the screen it's on now, by line number in its numbering
    /// (1.30), each with its bitmap, under-the-text first, as `draw_pictures` draws them.
    pub fn numbered_pictures(&self) -> Vec<(program::Placed, Bitmap)> {
        let alternate = self.term.mode().contains(TermMode::ALT_SCREEN);
        // A picture's line counts from the top of the history, as Find's lines do.
        let first = i64::from(self.counting.numbering.base) - i64::from(self.history());
        let mut pictures: Vec<&Picture> = (self.pictures.iter())
            .filter(|p| p.alternate == alternate)
            .collect();
        pictures.sort_by_key(|p| p.layer);
        (pictures.into_iter())
            .filter_map(|p| {
                let line = u32::try_from(first + p.line as i64).ok()?;
                let placed = program::Placed {
                    bitmap: p.bitmap.id,
                    line,
                    column: p.column,
                    columns: p.columns,
                    rows: p.rows,
                    offset: p.offset,
                    layer: p.layer,
                    withheld: None,
                };
                Some((placed, p.bitmap.clone()))
            })
            .collect()
    }

    /// Its head on the state route (1.30): how its lines are numbered and all else a window
    /// draws besides them.
    pub fn program_head(&self) -> program::Head {
        let grid = self.term.grid();
        let mode = *self.term.mode();
        let asked = self.term.cursor_style();
        let point = grid.cursor.point;
        let shown = mode.contains(TermMode::SHOW_CURSOR) && asked.shape != CursorShape::Hidden;
        let cursor = (shown.then(|| {
            Some(program::Cursor {
                column: u16::try_from(point.column.0).ok()?,
                row: u16::try_from(point.line.0).ok()?,
                shape: match asked.shape {
                    CursorShape::Underline => program::Shape::Underline,
                    CursorShape::Beam => program::Shape::Bar,
                    _ => program::Shape::Block,
                },
                blinks: asked.blinking,
            })
        }))
        .flatten();
        let numbering = self.counting.numbering;
        program::Head {
            columns: u16::try_from(grid.columns()).unwrap_or(u16::MAX),
            rows: u16::try_from(grid.screen_lines()).unwrap_or(u16::MAX),
            epoch: numbering.epoch,
            base: numbering.base,
            history: self.history().min(numbering.base),
            alternate: mode.contains(TermMode::ALT_SCREEN),
            cursor,
            mouse: mode.intersects(TermMode::MOUSE_MODE),
            title: self.title.clone(),
            bells: self.bells,
            exited: self.exited,
            conversation: None,
        }
    }

    /// The rows it shows now, top first, as data: what the state route sends and what both
    /// routes draw (`cellix_components::terminal`).
    pub fn shown_rows(&self) -> Vec<program::Row> {
        let content = self.term.renderable_content();
        let offset = content.display_offset as i32;
        let lines = self.term.screen_lines();
        let mut rows: Vec<Vec<ShownCell>> = vec![Vec::new(); lines];
        for indexed in content.display_iter {
            let (point, cell) = (indexed.point, indexed.cell);
            let Some(row) = usize::try_from(point.line.0 + offset)
                .ok()
                .and_then(|y| rows.get_mut(y))
            else {
                continue;
            };
            row.extend(shown_cell(cell));
        }
        rows.into_iter().map(row_of).collect()
    }

    /// `draw`, on `ground` where the program leaves its own background, as on a card.
    pub fn draw_on(&self, grid: &mut Grid, area: Rect, theme: &Theme, (keys, ground): (bool, Rgb)) {
        grid.fill(
            area,
            Style {
                bg: ground,
                ..terminal::pane_of(theme)
            },
        );
        let selection = self.ordered().filter(|(a, b)| a != b);
        let content = self.term.renderable_content();
        let offset = content.display_offset as i32;
        // What Find found on a cell: whether it's the one Find is on.
        let top = self.term.grid().history_size() as i32 - offset;
        let picked = |x: u16, y: u16| {
            let line = (top + i32::from(y)) as usize;
            selection.is_some_and(|(from, to)| {
                (line, x) >= (from.1, from.0) && (line, x) <= (to.1, to.0)
            })
        };
        let found = |x: u16, y: u16| {
            let line = (top + i32::from(y)) as usize;
            let on = |(at, column, columns): &(usize, u16, u16)| {
                *at == line && x >= *column && x < column + columns
            };
            let index = self.found.iter().position(on)?;
            Some(Some(index) == self.found_at)
        };
        let mark = |x: u16, y: u16| match found(x, y) {
            Some(true) => Some(theme.current_match()),
            Some(false) => Some(theme.found),
            None => picked(x, y).then_some(theme.selection),
        };
        let cursor = content.cursor;
        let show_cursor = keys
            && content.mode.contains(TermMode::SHOW_CURSOR)
            && cursor.shape != CursorShape::Hidden
            && offset == 0;
        let asked = self.term.cursor_style();
        let cursor = show_cursor
            .then(|| {
                let x = u16::try_from(cursor.point.column.0).ok()?;
                let y = u16::try_from(cursor.point.line.0).ok()?;
                Some(terminal::Cursor {
                    at: (x, y),
                    shape: match asked.shape {
                        CursorShape::Underline => cellix_render::CursorShape::Underline,
                        CursorShape::Beam => cellix_render::CursorShape::Bar,
                        _ => cellix_render::CursorShape::Block,
                    },
                    blinks: asked.blinking,
                })
            })
            .flatten();
        let look = terminal::Look {
            theme,
            ground,
            agent: self.drawn_as_agent(),
        };
        let columns = u16::try_from(self.term.columns()).unwrap_or(u16::MAX);
        terminal::draw_rows(grid, area, columns, &self.shown_rows(), &look, mark, cursor);
        // The match Find is on is ringed too where there are pixels, as in a file.
        let current = self.found_at.and_then(|at| self.found.get(at));
        if let Some(&(line, column, columns)) = current {
            let row = line as i32 - top;
            if (0..i32::from(area.h)).contains(&row) && column < area.w {
                let wide = columns.min(area.w - column);
                // On the last row the pane's border is drawn over the row's last pixel, and
                // took the ring's foot with it (ui-expert, 108-terminal-find-first-short).
                let last = row == i32::from(area.h) - 1;
                let shape = Bounds::cells(
                    f32::from(area.x + column),
                    f32::from(area.y) + row as f32,
                    f32::from(wide),
                    if last { 15.0 / 16.0 } else { 1.0 },
                );
                grid.panel(shape, 4, None, Some(theme.focus));
            }
        }
        self.draw_pictures(grid, area, theme);
    }

    /// Says a finished agent is finished, on the row under what it last showed.
    /// `plus` says whether the pane's + shows: out of room, it's in the tab's list instead.
    pub fn draw_ended(
        &self,
        grid: &mut Grid,
        area: Rect,
        another: &str,
        (theme, measure): (&Theme, &dyn cellix_render::Measure),
    ) {
        let row = Rect::new(area.x, area.bottom().saturating_sub(1), area.w, 1);
        let note = Style {
            fg: theme.gutter.fg,
            ..theme.tab
        };
        grid.fill(row, theme.tab);
        let whole = format!("{} has ended. Close this tab, or {another}.", self.name);
        // In a pane too narrow for all of it, what to do next is the part that stays.
        let room = f32::from(row.w.saturating_sub(2));
        let text = if measure.width(&whole, cellix_render::Font::default()) <= room {
            whole
        } else {
            let (first, rest) = another.split_at(1);
            format!("{} ended. {}{rest}.", self.name, first.to_uppercase())
        };
        grid.label(row.x + 1, row.y, &text, note, row.right());
    }

    /// Stops what it runs, and says whether it did: what runs on (`runs_on`) isn't, and is
    /// marked to be said.
    pub fn stop(&mut self) -> bool {
        if self.runs_on() {
            self.ran_on = true;
            return false;
        }
        if let Some(tab) = &mut self.acp {
            tab.acp.stop();
        }
        match &mut self.link {
            Link::Own { killer, .. } => killer.kill(),
            Link::Held(held) => held.stop(&self.name),
            Link::Gone => {}
        }
        true
    }

    /// Waits up to `most` for a stopped program to end, as a discard does before it looks
    /// again at what the program's folder holds (#194). Whether it ended.
    pub fn wait_ended(&mut self, most: std::time::Duration) -> bool {
        if !self.exited && self.finished.recv_timeout(most).is_ok() {
            self.exited = true;
        }
        self.exited
    }
}

#[cfg(test)]
thread_local! {
    /// Has this thread's next `Session::join` fail, as where no thread is to be had.
    pub(crate) static JOIN_FAILS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl Drop for Session {
    fn drop(&mut self) {
        if !self.keep {
            let _ = self.stop();
        }
    }
}

/// What's said of `name` when something here would have stopped it, though an earlier Cellix
/// left it running and only the person stops that (`Session::runs_on`).
pub fn runs_on_said(name: &str) -> String {
    format!("{name} runs on: an earlier Cellix left it running, so only closing its tab stops it")
}

/// A colour as the program named it, for the window to draw in its theme.
fn colour_of(color: Color) -> program::Colour {
    match color {
        Color::Spec(c) => program::Colour::Rgb(c.r, c.g, c.b),
        Color::Indexed(index) => program::Colour::Indexed(index),
        Color::Named(NamedColor::DimForeground) => program::Colour::Dim,
        Color::Named(named) if (named as usize) < 16 => program::Colour::Indexed(named as u8),
        Color::Named(_) => program::Colour::Default,
    }
}

/// A cell's look, as data.
fn cell_style(cell: &alacritty_terminal::term::cell::Cell) -> program::CellStyle {
    use program::flags as f;
    let pairs = [
        (Flags::BOLD, f::BOLD),
        (Flags::DIM, f::DIM),
        (Flags::ITALIC, f::ITALIC),
        (Flags::UNDERLINE, f::UNDERLINE),
        (Flags::DOUBLE_UNDERLINE, f::DOUBLE_UNDERLINE),
        (Flags::UNDERCURL, f::UNDERCURL),
        (Flags::DOTTED_UNDERLINE, f::DOTTED_UNDERLINE),
        (Flags::DASHED_UNDERLINE, f::DASHED_UNDERLINE),
        (Flags::STRIKEOUT, f::STRIKE),
        (Flags::INVERSE, f::INVERSE),
        (Flags::HIDDEN, f::HIDDEN),
    ];
    program::CellStyle {
        fg: colour_of(cell.fg),
        bg: colour_of(cell.bg),
        flags: pairs
            .iter()
            .filter(|(flag, _)| cell.flags.contains(*flag))
            .fold(0, |all, (_, bit)| all | bit),
        underline: cell.underline_color().map(colour_of),
        link: cell.hyperlink().map(|link| link.uri().to_string()),
    }
}

/// A cell as the screen shows it: its char, look, whether it's wide, and the marks on it.
type ShownCell = (char, program::CellStyle, bool, Vec<char>);

/// A cell as data, unless it's a wide char's right half.
fn shown_cell(cell: &alacritty_terminal::term::cell::Cell) -> Option<ShownCell> {
    if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
        return None;
    }
    let marks = cell.zerowidth().map(<[char]>::to_vec).unwrap_or_default();
    Some((
        cell.c,
        cell_style(cell),
        cell.flags.contains(Flags::WIDE_CHAR),
        marks,
    ))
}

/// Cells of a row as runs of one look and width, without the blank ones at its end.
fn row_of(mut cells: Vec<ShownCell>) -> program::Row {
    while cells.last().is_some_and(|(c, style, wide, marks)| {
        matches!(c, ' ' | '\0') && !wide && marks.is_empty() && *style == Default::default()
    }) {
        cells.pop();
    }
    let mut spans: Vec<program::Span> = Vec::new();
    for (c, style, wide, marks) in cells {
        let joins = spans
            .last()
            .is_some_and(|span| span.style == style && span.wide == wide);
        if !joins {
            spans.push(program::Span {
                text: String::new(),
                style,
                wide,
                marks: Vec::new(),
            });
        }
        let span = spans.last_mut().expect("pushed above");
        if !marks.is_empty() {
            let at = span.text.chars().count() as u16;
            span.marks.push((at, marks.into_iter().collect()));
        }
        span.text.push(c);
    }
    program::Row { spans }
}

/// The colour a program asks for. Programs read the background to choose their own look, so
/// these are the pane's, and a palette entry is what the pane really draws for that number.
fn asked_colour(index: usize, theme: &Theme) -> Rgb {
    match index {
        _ if index == NamedColor::Background as usize => theme.sidebar.bg,
        _ if index == NamedColor::Foreground as usize => theme.text.fg,
        _ if index == NamedColor::Cursor as usize => theme.text.fg,
        _ => terminal::indexed(index.min(255) as u8, terminal::palette_of(theme)),
    }
}

fn contains(text: &[u8], wanted: &[u8]) -> bool {
    text.windows(wanted.len()).any(|w| w == wanted)
}

fn failed(error: impl std::fmt::Display) -> io::Error {
    io::Error::other(error.to_string())
}

/// The bytes a terminal sends for a key.
fn key_bytes(key: KeyEvent, application: bool) -> Vec<u8> {
    let KeyEvent { key, mods } = key;
    let number = 1 + u8::from(mods.shift) + 2 * u8::from(mods.alt) + 4 * u8::from(mods.ctrl);
    let csi = |end: char| {
        if number > 1 {
            format!("\x1b[1;{number}{end}")
        } else if application {
            format!("\x1bO{end}")
        } else {
            format!("\x1b[{end}")
        }
    };
    let tilde = |code: u8| {
        if number > 1 {
            format!("\x1b[{code};{number}~")
        } else {
            format!("\x1b[{code}~")
        }
    };
    let text = match key {
        Key::Char(c) if mods.ctrl && c.is_ascii() => {
            let code = (c.to_ascii_uppercase() as u8) & 0x1f;
            let mut bytes = if mods.alt { vec![0x1b] } else { Vec::new() };
            bytes.push(code);
            return bytes;
        }
        Key::Char(c) if mods.alt => format!("\x1b{c}"),
        Key::Char(c) => c.to_string(),
        // A numbered tab's key, where it wasn't taken as one: the digit it is.
        Key::Number(n) => n.to_string(),
        Key::Enter if mods.alt || mods.shift => "\x1b\r".to_string(),
        Key::Enter => "\r".to_string(),
        Key::Tab => "\t".to_string(),
        Key::BackTab => "\x1b[Z".to_string(),
        Key::Backspace if mods.alt => "\x1b\x7f".to_string(),
        Key::Backspace => "\x7f".to_string(),
        Key::Esc => "\x1b".to_string(),
        Key::Up => csi('A'),
        Key::Down => csi('B'),
        Key::Right => csi('C'),
        Key::Left => csi('D'),
        Key::Home | Key::LineStart => csi('H'),
        Key::End => csi('F'),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::F(n @ 1..=4) => format!("\x1bO{}", (b'P' + n - 1) as char),
        Key::F(n) => {
            let codes = [15, 17, 18, 19, 20, 21, 23, 24];
            tilde(codes[(n.clamp(5, 12) - 5) as usize])
        }
    };
    text.into_bytes()
}

/// Where something at `index` ends up when one thing moves from `from` to `to`.
pub fn moved(index: usize, from: usize, to: usize) -> usize {
    if index == from {
        to
    } else if from < index && index <= to {
        index - 1
    } else if to <= index && index < from {
        index + 1
    } else {
        index
    }
}

/// A tab's width with a count after its name, when there's something to count.
fn counted_width(base: u16, count: usize) -> u16 {
    let digits = if count > 9 { COUNT_WIDTH } else { 1 };
    base + CLOSE_WIDTH + 1 + if count > 0 { digits + 1 } else { 0 }
}

/// What a click in the pane's title row lands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabHit {
    Tab(usize),
    Close(usize),
    New,
    /// The button that maximizes the pane, and restores it.
    Maximize,
    /// A view that comes and goes, and the × on its tab.
    View(Front),
    CloseView(Front),
    /// The pane's own close button, at the far end.
    Hide,
    /// The chevron on the tab in front, when the tabs don't all fit, which lists them all.
    Pick,
}

/// How the pane's tabs stand in their row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// Every tab whole, and the + after them.
    Whole,
    /// Every tab there: those behind the one in front cut short, and where their marks leave
    /// it too little room, its name too. The + stays.
    Cut,
    /// Only the tab in front, with a chevron that lists them all.
    Front,
}

/// The key that shows tab `number` of `total`, which a tab's hover names: Ctrl+1 to Ctrl+8 for
/// the first eight, and Ctrl+9 for the last of nine or more. None for a ninth that isn't the
/// last, which no key reaches.
pub fn tab_key(number: usize, total: usize) -> Option<String> {
    match number {
        9.. if number == total => Some("Ctrl+9".into()),
        1..=8 => Some(format!("Ctrl+{number}")),
        _ => None,
    }
}

/// A tab of the side pane, as the list of every tab names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneTab {
    View(Front),
    Session(usize),
}

/// What the pane shows besides its sessions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Front {
    #[default]
    Session,
    Comments,
    Pdf,
    /// What the last build said.
    Log,
    /// Errors and warnings across the project.
    Problems,
    /// What can be started, and what's running elsewhere.
    Agents,
    /// The ports the workspace's programs listen on, and those forwarded here.
    Ports,
}

/// How far each view of the pane has scrolled, in its own rows. They're kept in one place and
/// turned one way, so a view can't be left out of scrolling, or scroll past its end.
#[derive(Default)]
pub struct Tops([usize; 7]);

impl Tops {
    pub fn of(&self, view: Front) -> usize {
        self.0[view as usize]
    }

    pub fn set(&mut self, view: Front, top: usize) {
        self.0[view as usize] = top;
    }

    /// A notch of the wheel: `step` rows, and never past `last`, the furthest the view goes
    /// with what's in it now.
    pub fn wheel(&mut self, view: Front, up: bool, (last, step): (usize, usize)) {
        let top = self.of(view).min(last);
        let top = if up {
            top.saturating_sub(step)
        } else {
            (top + step).min(last)
        };
        self.set(view, top);
    }
}

/// What a look at the sessions found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Polled {
    /// Something on screen changed.
    pub shown: bool,
    /// Sessions out of sight printed.
    pub behind: bool,
}

/// The side pane: its tabs, and whether it's open and has the keyboard.
#[derive(Default)]
pub struct Dock {
    /// Tasks' runs whose tabs closed before their end was proven, watched out of sight until
    /// it is: closing a tab proves nothing, and a run beside one still going is never started
    /// (d810645c review). One whose end can't be seen any more stays until the person says to
    /// run its task anyway (claude-review of c743ea6c).
    pub ending: Vec<Session>,
    /// The other sessions a host holds whose tabs closed before their end was heard, listened to
    /// until it is or their connection goes: let go at once, nobody here ever knew they ended.
    #[cfg(unix)]
    leaving: Vec<Session>,
    /// The hosts of tabs closed on purpose since the ledger was last squared with this pane
    /// (`ledger::Ledger::settle`).
    #[cfg(unix)]
    pub(crate) closed: Vec<crate::ledger::Host>,
    /// Those that were gone from here with their end heard on their own connection, which has
    /// their host let go: what a watcher hears doesn't.
    #[cfg(unix)]
    pub(crate) let_go: Vec<crate::ledger::Host>,
    /// Agents the person closed while they ran, by name and what each was kept as, seen to end
    /// since their record went to the team: what they started ends with them now
    /// (`Team::ended_after_close`).
    pub ended_after_close: Vec<(String, Option<String>)>,
    pub splits: crate::app::layouts::Splits,
    pub open: bool,
    pub focused: bool,
    pub sessions: Vec<Session>,
    /// The session in front. None shows the list of what can be started.
    pub active: Option<usize>,
    /// Set by dragging the pane's edge.
    pub width: Option<u16>,
    /// What stands in front of any session.
    pub front: Front,
    /// The PDF or image in the Preview.
    pub pdf: Option<PdfView>,
    /// The place on a page last pointed at, for a comment on it.
    pub pdf_spot: Option<(usize, f32, f32)>,
    /// How far each view has scrolled.
    pub tops: Tops,
    /// How many comments are open, which the tab shows.
    pub comment_count: Cell<usize>,
    /// A comment or reply being written.
    pub draft: Option<Draft>,
    /// What the last build said, and where its paths start.
    pub log: Vec<String>,
    /// Whether the problems have a tab.
    pub problems: bool,
    /// Whether the ports have a tab.
    pub ports: bool,
    pub log_folder: std::path::PathBuf,
    /// Whether the list of agents has a tab.
    pub agents_tab: bool,
    /// Whether the comments have a tab.
    pub comments_tab: bool,
    /// The column tabs stop at, for what stands past them.
    pub tabs_end: Cell<u16>,
    /// The columns of air kept clear after `tabs_end`, before the icons at the top right. In
    /// a short row with no button after it, the + after the tabs may stand its own last column
    /// of air in them: both are air, and one column of it is enough.
    pub icons_air: Cell<u16>,
    /// Whether the tabs start flush, under the file's, with no line beside them.
    pub tabs_flush: Cell<bool>,
    /// Whether the pane is kept at the window's left (Settings' Side pane) and isn't under the
    /// file, where the button that hides it stands at the top right, not in its row.
    pub on_left: Cell<bool>,

    /// Rows the pane was dragged to, standing under the file.
    pub height: Option<u16>,
    /// When the hint on moving a page wider than the pane showed, and whether it's done
    /// with: it shows once a run.
    pub pan_hint: Option<std::time::Instant>,
    pub pan_hint_done: bool,
    /// Dragged under the file, where it stands even with room beside it. Kept while running.
    pub under: bool,
    /// The order of the views' tabs, once one has been dragged.
    pub view_order: Vec<Front>,
    /// Icons at the start of the row stand for the comments and the agents, as in a docked
    /// pane under the file, so those have no tabs of their own.
    pub icons_lead: Cell<bool>,
    /// Agents whose tabs closed as they ended, for the status bar to say.
    pub ended: Vec<String>,
    /// How the interface's text is measured, so a tab can be as wide as its name. Without
    /// one, a name is as many columns as it has letters, as on the cell tier.
    pub measure: Option<std::rc::Rc<dyn cellix_render::Measure>>,
    /// Agents whose tabs closed, with what they last showed, for the app to take.
    pub gone: Vec<Gone>,
}

/// Lines of what a closed agent showed that are kept for others to read.
const GONE_LINES: usize = 400;

/// An agent whose tab closed: who it was and what it last showed.
#[derive(Clone, Debug)]
pub struct Gone {
    pub member: crate::hold::Member,
    pub lines: Vec<String>,
    pub transcript: Option<std::path::PathBuf>,
    /// Whether its program had ended, rather than being closed.
    pub exited: bool,
    /// Whether it's ended, so what it started ends with it: its program seen to end
    /// (`Session::seen_to_end`), or its tab closed by the person while it ran, which ends it
    /// and what it started by their say, whether or not its end is then seen. A host's
    /// connection that only went says nothing of it, so what it started isn't ended with it
    /// (9502151b review, 4; Codex's 68ef337a review, 6). The person's close counts only once
    /// it reached the program (Codex's 0efc280e review, 3).
    pub ended: bool,
    /// What named its session (`Session::tab_key`), so that only its own children are ended
    /// with it.
    pub key: Option<String>,
}

/// What each session's tab says, and its whole name, told apart from any that would read
/// alike by a number.
pub fn names_of(sessions: &[Session]) -> Vec<(String, String)> {
    let named: Vec<(String, String)> = (sessions.iter())
        .map(|session| (session.label(), session.whole_label()))
        .collect();
    let numbered = |index: usize| {
        let session = &sessions[index];
        session.numbered() && session.tabbed
    };
    (0..sessions.len())
        .map(|index| {
            let (shown, whole) = &named[index];
            let serial = sessions[index].serial();
            let before = (0..sessions.len())
                .filter(|&other| numbered(other) && named[other].0 == *shown)
                .filter(|&other| sessions[other].serial() < serial)
                .count();
            // One working in a worktree of its own says which branch, after its name.
            let on = |name: String| match &sessions[index].branch {
                Some(branch) => format!("{name} · {branch}"),
                None => name,
            };
            if !numbered(index) || before == 0 {
                return (on(shown.clone()), on(whole.clone()));
            }
            let number = before + 1;
            (
                on(format!("{shown} ({number})")),
                on(format!("{whole} ({number})")),
            )
        })
        .collect()
}

/// An agent that ends this soon after starting didn't start: its tab stays, with what it said.
const FAILED_START: std::time::Duration = std::time::Duration::from_secs(5);

/// The views' tabs in the order they come in until one is dragged.
const VIEW_ORDER: [Front; 6] = [
    Front::Comments,
    Front::Agents,
    Front::Pdf,
    Front::Log,
    Front::Problems,
    Front::Ports,
];

impl Dock {
    /// How wide the pane is in a window `room` columns wide past the sidebar.
    pub fn width_in(&self, room: u16) -> u16 {
        if !self.open || room < MIN_MAIN + MIN_WIDTH {
            return if self.open { room } else { 0 };
        }
        match self.width {
            // Dragged there: both sides keep enough to be read, and no more is asked.
            Some(dragged) => dragged.clamp(DRAGGED_LEAST, room - DRAGGED_LEAST),
            None => (room * SHARE / 100).clamp(MIN_WIDTH, room - MIN_MAIN),
        }
    }

    /// Whether there's too little room for the pane to stand beside the file.
    pub fn too_narrow(&self, room: u16) -> bool {
        self.open && room < MIN_MAIN + MIN_WIDTH
    }

    /// Whether this view is what the pane shows.
    pub fn showing(&self, view: Front) -> bool {
        self.open && (self.front == view || (view == Front::Agents && self.listing()))
    }

    pub fn session(&self) -> Option<&Session> {
        self.sessions.get(self.active?)
    }

    pub fn session_mut(&mut self) -> Option<&mut Session> {
        self.sessions.get_mut(self.active?)
    }

    /// The agent comments go to: the one in front, or the first still running. A shell would
    /// run a comment's words as commands, so it never counts.
    pub fn agent_mut(&mut self) -> Option<&mut Session> {
        let index = self.agent_index()?;
        self.sessions.get_mut(index)
    }

    /// The agent what's sent goes to, and so the one an answer is waited on from: the one in
    /// front, or else the first. Cards named the first while the one in front was sent to.
    pub fn agent_session(&self) -> Option<&Session> {
        self.sessions.get(self.agent_index()?)
    }

    fn agent_index(&self) -> Option<usize> {
        let front = self
            .active
            .filter(|i| self.sessions.get(*i).is_some_and(Session::agent));
        front.or_else(|| self.sessions.iter().position(Session::agent))
    }

    pub fn running(&self) -> bool {
        self.sessions.iter().any(Session::running)
    }

    /// The names of what would stop if the pane closed.
    /// What a program here last put on the clipboard, once, with the program's identity on
    /// the state route.
    pub fn take_copied(&mut self) -> Option<(cellix_wire::state::ObjectId, String)> {
        (self.sessions.iter_mut()).find_map(|s| Some((s.object, s.copied.take()?)))
    }

    pub fn busy(&self) -> Vec<String> {
        let busy = self.sessions.iter().filter(|s| s.busy());
        busy.map(|s| s.name.clone()).collect()
    }

    /// Takes in what every session wrote. Says whether anything on screen changed, and
    /// whether only sessions out of sight did: `shown` is the one the pane shows, if any.
    /// What a session behind another prints is parsed as it comes, but draws nothing until
    /// the tick, which brings what's drawn from it (its tab, the workspaces' tiles) up to
    /// date; its ending closes its tab, which is seen at once.
    pub fn poll(&mut self, theme: &Theme, shown: &[Option<usize>]) -> Polled {
        #[cfg(unix)]
        self.leaving.retain_mut(|session| {
            session.poll(theme);
            if session.seen_to_end() {
                self.let_go.extend(session.host());
            }
            !session.exited
        });
        let mut late = Vec::new();
        self.ending.retain_mut(|session| {
            session.poll(theme);
            let ended = session.seen_to_end();
            #[cfg(unix)]
            if ended {
                self.let_go.extend(session.host());
            }
            if ended && let Some(member) = &session.member {
                late.push((member.name.clone(), Some(session.tab_key())));
            }
            // An agent's whose connection went can't be seen to end any more.
            !ended && !(session.exited && !session.task())
        });
        for (name, key) in late {
            let record = (self.gone.iter_mut()).find(|g| g.member.name == name && g.key == key);
            match record {
                Some(record) => record.ended = true,
                None => self.ended_after_close.push((name, key)),
            }
        }
        let mut changed = self.pdf.as_mut().is_some_and(PdfView::poll);
        let mut behind = false;
        for (index, session) in self.sessions.iter_mut().enumerate() {
            // What's on screen wakes the loop as it prints; what isn't waits for it.
            session.output.shown.store(
                shown.contains(&Some(index)),
                std::sync::atomic::Ordering::Relaxed,
            );
            let ended = session.exited;
            let printed = session.poll(theme);
            if shown.contains(&Some(index)) {
                changed |= printed;
            } else {
                behind |= printed;
                changed |= session.exited != ended || session.copied.is_some();
            }
        }
        // A session that's finished has nothing left to show, so its tab closes, as when an
        // agent is told /exit. One that ended as it started failed to, and what it printed
        // says why, and one that stopped with the machine waits to be resumed.
        // A task's tab stays, whatever it took: its output is where its errors are read
        // from, and it's what the user looks at to see how the build went.
        let done = |s: &Session| {
            let agent = !s.shell && !s.browser && !s.task();
            let failed = (agent && s.born.elapsed() < FAILED_START) || s.browser_failure.is_some();
            // A task's tab stays whatever it's called: one called Terminal is no shell's
            // (7c26929d review, 3).
            s.exited
                && s.stopped.is_none()
                && !failed
                && !s.task()
                && (agent || s.shell || s.browser)
        };
        while let Some(index) = self.sessions.iter().position(done) {
            let session = &self.sessions[index];
            if !session.shell && !session.browser {
                self.ended.push(session.name.clone());
            }
            self.take_out(index, false);
            changed = true;
        }
        Polled {
            shown: changed,
            behind,
        }
    }

    /// Stops everything here, even what could have outlived Cellix.
    /// The soonest a synchronized update a program here left open runs out of time, for
    /// the loop to wake then and end it.
    pub fn update_deadline(&self) -> Option<std::time::Instant> {
        self.sessions
            .iter()
            .filter_map(Session::update_deadline)
            .min()
    }

    /// Stops everything here that may be stopped: what runs on (`Session::runs_on`) is left,
    /// and said.
    pub fn stop_all(&mut self) {
        for session in &mut self.sessions {
            let _ = session.stop();
        }
    }

    /// The names of what ran on as something here would have stopped it, each said once.
    pub fn take_ran_on(&mut self) -> Vec<String> {
        (self.sessions.iter_mut())
            .filter_map(|s| std::mem::take(&mut s.ran_on).then(|| s.name.clone()))
            .collect()
    }

    /// Closes the tab `index` and stops what it runs. Says whether it did: what runs on
    /// (`Session::runs_on`) keeps its tab, and is said.
    pub fn close(&mut self, index: usize) -> bool {
        self.take_out(index, true)
    }

    /// `close`, by the person or what they asked for where it's `on_purpose`; else as what it
    /// showed is over, which may be only its host's connection.
    fn take_out(&mut self, index: usize, on_purpose: bool) -> bool {
        if index >= self.sessions.len() {
            return false;
        }
        if self.sessions[index].runs_on() {
            self.sessions[index].ran_on = true;
            return false;
        }
        let mut session = self.sessions.remove(index);
        #[cfg(unix)]
        if session.seen_to_end() {
            self.let_go.extend(session.host());
        } else if on_purpose {
            self.closed.extend(session.host());
        }
        #[cfg(not(unix))]
        let _ = on_purpose;
        self.splits.remove(&session);
        // One running as it's closed is watched until its end is seen: only then are its
        // children ended with it, by the person's say (`ended_after_close`).
        let running = !session.exited && session.member.is_some();
        // Other agents may still ask what it said, and its children end with it.
        if let Some(member) = session.member.clone() {
            let mut lines = session.lines();
            while lines.last().is_some_and(|l| l.trim().is_empty()) {
                lines.pop();
            }
            lines.drain(..lines.len().saturating_sub(GONE_LINES));
            self.gone.push(Gone {
                member,
                lines,
                transcript: session.transcript.as_ref().map(|(_, path)| path.clone()),
                exited: session.exited,
                // Closed on purpose, it's ended by the person, and what it started with it:
                // that's their say, not a proof its program ended, which a parent whose
                // connection only went still needs (Codex's 68ef337a review, 6). Only once
                // their stop is seen to have ended it: a host that takes the word and never
                // answers ends nothing (Codex's 0efc280e review, 3).
                ended: session.seen_to_end(),
                key: Some(session.tab_key()),
            });
        }
        let _ = session.stop();
        if (session.task() || running) && !session.seen_to_end() {
            self.ending.push(session);
        } else {
            #[cfg(unix)]
            if !session.exited && session.host().is_some() {
                self.leaving.push(session);
            }
        }
        self.active = match self.active {
            _ if self.sessions.is_empty() => None,
            Some(active) if active >= index => Some(active.saturating_sub(1)),
            other => other,
        };
        // Never one with no tab of its own: the nearest that has one, before it first.
        if let Some(active) = self.active.filter(|a| !self.sessions[*a].tabbed) {
            let before = (0..active).rev().find(|i| self.sessions[*i].tabbed);
            let after = (active..self.sessions.len()).find(|i| self.sessions[*i].tabbed);
            self.active = before.or(after);
        }
        self.focused &= self.active.is_some();
        if self.front == Front::Session && self.active.is_none() && !self.splits.keeps_slots() {
            self.next_tab();
        }
        true
    }

    /// Goes to what's left in the pane, which closes when that's nothing.
    fn next_tab(&mut self) {
        let standing = [
            (self.comments_tab, Front::Comments),
            (self.agents_tab, Front::Agents),
            (self.pdf.is_some(), Front::Pdf),
            (!self.log.is_empty(), Front::Log),
            (self.problems, Front::Problems),
            (self.ports, Front::Ports),
        ];
        let left = standing.into_iter().find(|(open, _)| *open);
        self.front = match (self.active, left) {
            (Some(_), _) | (None, None) => Front::Session,
            (None, Some((_, view))) => view,
        };
        if self.active.is_none() && left.is_none() {
            self.open = false;
            self.focused = false;
        }
    }

    fn comments_width(&self) -> u16 {
        counted_width(COMMENTS_WIDTH, self.comment_count.get())
    }

    /// Whether the list of what can be started is showing. With nothing running, it's what
    /// the pane has to show.
    pub fn listing(&self) -> bool {
        self.front == Front::Agents || (self.active.is_none() && self.front == Front::Session)
    }

    /// Brings the comments forward, in a tab of their own.
    pub fn show_comments(&mut self) {
        self.comments_tab = true;
        self.front = Front::Comments;
    }

    /// Brings the list of agents forward, in a tab that stays until it's closed or used.
    pub fn show_list(&mut self) {
        self.agents_tab = true;
        self.front = Front::Agents;
        self.focused = false;
    }

    /// The views with a tab just now, in order, each with its name and width.
    fn views(&self) -> Vec<(Front, &'static str, u16)> {
        let mut views = Vec::new();
        let tabbed = !self.icons_lead.get();
        if tabbed && (self.comments_tab || self.front == Front::Comments) {
            views.push((Front::Comments, "Comments", self.comments_width()));
        }
        if tabbed && (self.agents_tab || self.listing()) {
            views.push((Front::Agents, "Agents", AGENTS_WIDTH));
        }
        if self.pdf.is_some() {
            views.push((Front::Pdf, "Preview", PREVIEW_WIDTH));
        }
        if !self.log.is_empty() {
            views.push((Front::Log, "Log", LOG_WIDTH));
        }
        if self.problems {
            views.push((Front::Problems, "Problems", PROBLEMS_WIDTH));
        }
        if self.ports {
            views.push((Front::Ports, "Ports", PORTS_WIDTH));
        }
        // A sort that keeps ties in place, so views never dragged keep their own order.
        let rank = |front: &Front| self.view_order.iter().position(|v| v == front);
        views.sort_by_key(|view| rank(&view.0).unwrap_or(usize::MAX));
        views
    }

    /// Where a tab dragged along the row would go, among the views' tabs or the sessions':
    /// the index it would take, and the column between tabs where it would stand.
    pub fn slot(&self, area: Rect, x: u16, views: bool) -> (usize, u16) {
        let spans: Vec<(u16, u16)> = if views {
            let tabs = self.view_tabs(area);
            tabs.iter().map(|t| (t.2.x, t.2.right())).collect()
        } else {
            self.tabs(area)
        };
        for (index, (start, end)) in spans.iter().enumerate() {
            if x < (start + end) / 2 {
                return (index, *start);
            }
        }
        let end = spans.last().map_or(self.first_tab(area), |t| t.1);
        (spans.len(), end)
    }

    /// Moves a view's tab to `to` among the views' tabs, counted before it moves.
    pub fn move_view(&mut self, view: Front, to: usize) {
        let mut order: Vec<Front> = self.views().iter().map(|v| v.0).collect();
        let Some(from) = order.iter().position(|v| *v == view) else {
            return;
        };
        order.remove(from);
        let to = if to > from { to - 1 } else { to };
        order.insert(to.min(order.len()), view);
        let rest = VIEW_ORDER
            .into_iter()
            .filter(|v| !order.contains(v))
            .collect::<Vec<_>>();
        order.extend(rest);
        self.view_order = order;
    }

    /// Moves a session's tab to `to` among the sessions' tabs, counted before it moves.
    pub fn move_session(&mut self, from: usize, to: usize) {
        if from >= self.sessions.len() {
            return;
        }
        let to = if to > from { to - 1 } else { to }.min(self.sessions.len() - 1);
        let session = self.sessions.remove(from);
        self.sessions.insert(to, session);
        self.active = self.active.map(|active| moved(active, from, to));
    }

    /// What each session's tab says, in order, and its name whole, for its tip. Where two
    /// agents' tabs would read alike, the later one to start has " (2)" after its name, the
    /// next " (3)", so tabs with no title and nothing asked yet are told apart.
    pub fn session_names(&self) -> Vec<(String, String)> {
        names_of(&self.sessions)
    }

    /// What session `index`'s tab says, told apart from any that would read alike.
    pub fn session_label(&self, index: usize) -> String {
        let names = self.session_names();
        names
            .into_iter()
            .nth(index)
            .map(|(shown, _)| shown)
            .unwrap_or_default()
    }

    /// What a view's tab is called.
    pub fn view_name(&self, view: Front) -> &'static str {
        let views = self.views();
        views.iter().find(|v| v.0 == view).map_or("", |v| v.1)
    }

    /// What each tab shows, views and then sessions: its words, its mark, how full its agent's
    /// context is, and what it's doing.
    fn faces(&self) -> Vec<Face> {
        let pictures = !self.in_cells();
        let views = self.views().into_iter().map(|(view, name, _)| {
            let counted = match view {
                Front::Comments => self.comment_count.get(),
                _ => 0,
            };
            let text = if counted > 0 {
                format!("{name} {counted}")
            } else {
                name.to_string()
            };
            // Every view's tab has a mark, as every session's has: the Agents tab the one its
            // icon at the top right has, Comments its bubble, so a narrow pane cuts each short
            // as it does an agent's, its mark kept.
            // On cells each is its name, as it was, until it's cut to its mark: the letter its
            // icon has at the top right.
            let icon = pictures.then(|| view_icon(view));
            Face {
                text,
                icon,
                mark: view_icon(view),
                context: None,
                state: None,
            }
        });
        let names = self.session_names();
        let sessions = self
            .sessions
            .iter()
            .zip(names)
            .map(|(session, (text, _))| Face {
                text,
                icon: session.has_icon(pictures).then(|| session.icon()),
                mark: session.icon(),
                context: session.context(),
                state: session.mark(),
            });
        views.chain(sessions).collect()
    }

    /// Columns a tab has besides its name on cells: its mark's, and its state's while it shows
    /// one. A tab whose program is idle has no room kept for a state it isn't showing.
    fn cell_extra(face: &Face) -> u16 {
        let icon = if face.icon.is_some() { ICON_ROOM } else { 0 };
        icon + if face.state.is_some() { MARK_ROOM } else { 0 }
    }

    /// How wide what a whole tab paints is, in cells: the lead, its mark and its words, how full
    /// its agent's context is where `context`, what it's doing half a cell after them, and the
    /// 12 px, × and 10 px after that.
    fn painted(&self, face: &Face, context: bool) -> f32 {
        let mark = if face.icon.is_some() { ICON_SHIFT } else { 0.0 };
        let said = (face.context.as_deref())
            .filter(|_| context)
            .map_or(0.0, |text| CONTEXT_AIR + self.small_width(text));
        let state = if face.state.is_some() {
            STATE_AIR + MARK_WIDE
        } else {
            0.0
        };
        TAB_TEXT + mark + self.text_width(&face.text) + said + state + TAIL
    }

    /// Columns a tab takes where there are pictures: what it paints with nothing to say, and
    /// two whole columns for what its agent is doing while it shows that, so the tab's slack,
    /// shared at its ends, is the same whether it shows it or not, and its name doesn't move
    /// as its agent starts and stops. Rounded with the state in it, a working tab had 9 px
    /// after its × and an idle one 25 (0.11.0's final review, P12).
    fn tab_columns(&self, face: &Face, context: bool) -> u16 {
        let state = if face.state.is_some() {
            STATE_AIR + MARK_WIDE
        } else {
            0.0
        };
        let room = if face.state.is_some() {
            STATE_COLUMNS
        } else {
            0
        };
        columns(self.painted(face, context) - state) + room
    }

    /// Columns a tab takes whole: where there are pictures, what it paints; on cells, its
    /// letters and the columns round them, and a view's own width.
    fn whole_width(&self, face: &Face, view: Option<u16>) -> u16 {
        if !self.in_cells() {
            return self.tab_columns(face, true);
        }
        if let Some(width) = view {
            return width;
        }
        let context = (face.context.as_ref()).map_or(0, |c| c.chars().count() as u16 + CONTEXT_GAP);
        let letters = face.text.chars().count() as u16;
        letters + TAB_PADDING * 2 + CLOSE_WIDTH + context + Self::cell_extra(face)
    }

    /// How wide `text` is at the size an agent's context is set, in cells.
    fn small_width(&self, text: &str) -> f32 {
        let small = cellix_render::Font {
            size: CONTEXT_SIZE,
            ..cellix_render::Font::default()
        };
        match &self.measure {
            Some(measure) => measure.width(text, small),
            None => text.chars().count() as f32,
        }
    }

    pub fn tabs_start(&self, area: Rect) -> u16 {
        // Flush with the pane, as a file's first tab is with its sheet.
        area.x
    }

    /// The column the + after the tabs starts at, which its menu drops from.
    pub fn plus_x(&self, area: Rect) -> u16 {
        self.tabs(area).last().map_or(self.first_tab(area), |t| t.1)
    }

    /// How wide each tab would like to be, views and then sessions.
    fn wanted_widths(&self) -> Vec<u16> {
        let views = self.views().into_iter().map(|view| Some(view.2));
        let fixed = views.chain(self.sessions.iter().map(|_| None));
        let tabbed =
            (self.views().into_iter().map(|_| true)).chain(self.sessions.iter().map(|s| s.tabbed));
        (self.faces().iter().zip(fixed).zip(tabbed))
            .map(|((face, view), tabbed)| {
                if tabbed {
                    self.whole_width(face, view)
                } else {
                    0
                }
            })
            .collect()
    }

    /// Whether only the tab in front shows, with a chevron that lists every tab: the row
    /// before the icons at the top right is too short even for tabs cut to a few letters.
    pub fn picking(&self, area: Rect) -> bool {
        self.fit(area) == Fit::Front
    }

    /// How the tabs stand in the row they have before the icons at the top right.
    pub fn fit(&self, area: Rect) -> Fit {
        self.fitted(area).1
    }

    /// What starts another agent or terminal as the tabs stand now, for the note under one
    /// that has ended: it never points at a + or a chevron that isn't drawn.
    pub fn another(&self, area: Rect) -> &'static str {
        match self.fit(area) {
            Fit::Whole | Fit::Cut => "press + for another",
            Fit::Front => "use ⌄ for another",
        }
    }

    /// How wide `text` is in the interface's font, in cells.
    fn text_width(&self, text: &str) -> f32 {
        match &self.measure {
            Some(measure) => measure.width(text, cellix_render::Font::default()),
            None => text.chars().count() as f32,
        }
    }

    fn in_cells(&self) -> bool {
        self.measure.as_ref().is_none_or(|m| m.in_cells())
    }

    /// Columns the tab in front takes when the row is short: its mark, its name, what its
    /// agent is doing and its ×, with the air a chip has around them and none to spare.
    fn hugging(&self, face: &Face) -> u16 {
        if self.in_cells() {
            // A column either side, and one between the name and the ×.
            face.text.chars().count() as u16 + 4 + Self::cell_extra(face)
        } else {
            self.tab_columns(face, false)
        }
    }

    /// The fewest columns the tab in front is cut to: its name cut to `CUT_LETTERS` and the
    /// "…", its " (2)" kept, and what it has beside them while it hugs them. Its name is cut,
    /// as far as this, before the button that maximizes the pane gives way, and that before
    /// any tab goes into the chevron's list: kept whole, a name taken from what was asked
    /// ("Fix the login redirect… (2)") sent both tabs behind it and the + into the list with
    /// 141 px empty, and "Claude Code" beside a terminal left no room for the button (the
    /// release review of 0.12.0, m1-agent-names, w0-infra).
    fn front_least(&self, face: &Face) -> u16 {
        let head = numbered_name(&face.text).map_or(face.text.as_str(), |(head, _)| head);
        if head.chars().count() <= CUT_LETTERS {
            return self.hugging(face);
        }
        let cut = Face {
            text: cut_to(&face.text, CUT_LETTERS),
            context: None,
            ..*face
        };
        self.hugging(&cut).min(self.hugging(face))
    }

    /// Columns a tab behind the one in front takes to show its whole name, with no × and
    /// half a column of air either side, and an agent's mark and state either end of it.
    fn stub(&self, face: &Face) -> u16 {
        self.stub_of(&face.text, face)
    }

    /// Columns a tab behind takes to show `text` of its name. On cells a mark or a state
    /// keeps a column clear between it and the name, which the name's own column of air
    /// doesn't count: one short, a whole name came out cut ("Term…").
    fn stub_of(&self, text: &str, face: &Face) -> u16 {
        if self.in_cells() {
            let marked = face.icon.is_some() || face.state.is_some();
            let extra = Self::cell_extra(face) + u16::from(marked);
            return text.chars().count() as u16 + 1 + extra;
        }
        let cells = cellix_render::CellMeasure;
        let measure: &dyn cellix_render::Measure = self.measure.as_deref().unwrap_or(&cells);
        // Its name where it stands in front, and half a column after it, or its state's side.
        let lead = if face.icon.is_some() {
            self.cut_lead(face, measure).1
        } else {
            CUT_AIR
        };
        let end = CUT_AIR + if face.state.is_some() { CUT_SIDE } else { 0.0 };
        (lead + self.text_width(text) + end).ceil() as u16
    }

    /// Where a tab's mark's middle and its name stand from its start while it's in front and
    /// hugs them, which a tab behind cut short keeps, so neither moves as it's brought forward:
    /// cut short, the first tab's mark stood 5 px nearer the pane's edge than in front, and
    /// jumped on a click (0.11.0's release check, A7). On cells, a column for the mark's letter
    /// and one after it.
    fn cut_lead(&self, face: &Face, measure: &dyn cellix_render::Measure) -> (f32, f32) {
        if measure.in_cells() {
            return (CUT_ICON, CUT_AIR + CUT_SIDE);
        }
        let tab = Rect::new(0, 0, self.hugging(face), 1);
        let parts = self.parts(face, tab, (true, false), measure);
        (parts.icon.0, parts.name.0)
    }

    /// Columns a tab behind takes to show `letters` of its name and the "…", or the whole
    /// name where that's no longer.
    fn letters_wide(&self, face: &Face, letters: usize) -> u16 {
        let head = numbered_name(&face.text).map_or(face.text.as_str(), |(head, _)| head);
        if letters >= head.chars().count() {
            return self.stub(face);
        }
        let cut = cut_to(&face.text, letters);
        self.stub_of(&cut, face).min(self.stub(face))
    }

    /// How many letters of its name a tab behind `width` columns wide shows, as `cut_tab`
    /// cuts it: all of them, or those before its "…".
    fn letters_shown(&self, face: &Face, width: u16) -> usize {
        let cells = cellix_render::CellMeasure;
        let measure: &dyn cellix_render::Measure = self.measure.as_deref().unwrap_or(&cells);
        let (icon, marked) = (face.icon.is_some(), face.state.is_some());
        let room = if !icon && !marked {
            f32::from(width) - CUT_AIR * 2.0
        } else if measure.in_cells() {
            f32::from(width) - if icon { 3.0 } else { 1.0 } - if marked { 3.0 } else { 1.0 }
        } else {
            let lead = if icon {
                self.cut_lead(face, measure).1
            } else {
                CUT_AIR
            };
            let end = CUT_AIR + if marked { CUT_SIDE } else { 0.0 };
            f32::from(width) - lead - end
        };
        let text = elide_name(&face.text, room, measure);
        shown_letters(&face.text, &text)
    }

    /// What each tab behind the one in front gets in a row too short for them whole, `rest`
    /// columns, as VS Code's shrink mode shares a row: each shows the same number of letters,
    /// as many as fit, and one whose whole name is shorter keeps it and leaves the rest to the
    /// others; what the columns leave over goes a column at a time to the name cut shortest,
    /// so no room stands empty while a name is cut. Where even one letter each has no room,
    /// they go to their marks together (`least`). It was the widest giving a column at a
    /// time, one short of three letters going to its mark: Gemini CLI stood at its mark while
    /// Claude Code kept "pricing p…", and then "pri…" with the room it freed left after the +
    /// (0.11.0's release check, R3, m1-agent-tabs; the user's choice, 2026-11-19).
    fn shared(
        &self,
        (faces, behind): (&[Face], &[usize]),
        least: impl Fn(usize) -> u16,
        rest: u16,
    ) -> Vec<(usize, u16)> {
        let most = (behind.iter())
            .map(|index| faces[*index].text.chars().count())
            .max()
            .unwrap_or(0);
        let wide = |letters: usize| -> Vec<(usize, u16)> {
            (behind.iter())
                .map(|index| (*index, self.letters_wide(&faces[*index], letters)))
                .collect()
        };
        let total = |widths: &[(usize, u16)]| widths.iter().map(|w| w.1).sum::<u16>();
        let level = (CUT_LETTERS..=most)
            .rev()
            .find(|letters| total(&wide(*letters)) <= rest);
        let Some(level) = level else {
            return behind.iter().map(|index| (*index, least(*index))).collect();
        };
        let mut widths = wide(level);
        let mut spare = rest.saturating_sub(total(&widths));
        // To the one that a column leaves showing fewest letters: a column can hold two narrow
        // letters, and given to the shortest as it stood, it left one name two letters longer.
        while spare > 0 {
            let whole = |at: usize| self.stub(&faces[widths[at].0]);
            let shown = |at: usize, more: u16| {
                self.letters_shown(&faces[widths[at].0], widths[at].1 + more)
            };
            let cut = (0..widths.len())
                .filter(|at| widths[*at].1 < whole(*at))
                .min_by_key(|at| (shown(*at, 1), shown(*at, 0), *at));
            let Some(at) = cut else { break };
            widths[at].1 += 1;
            spare -= 1;
        }
        widths
    }

    /// Columns a tab behind takes cut to its mark: the mark, and what its program is doing
    /// beside it, with `MARK_AIR` either side. It's the least any tab behind is cut to, and
    /// the + after the tabs keeps its place while every tab behind has it.
    fn least(&self, face: &Face) -> u16 {
        if self.in_cells() {
            // A column either side of the letter, and the state's after another.
            return if face.state.is_some() { 5 } else { 3 };
        }
        // A sliver over a whole column is the float's, not the mark's.
        (marks_wide(face.state) + MARK_AIR * 2.0 - 0.01).ceil() as u16
    }

    /// Whether the tab at `index`, views first, is a session's with no tab of its own.
    fn untabbed(&self, index: usize) -> bool {
        let session = index.checked_sub(self.views().len());
        session
            .and_then(|at| self.sessions.get(at))
            .is_some_and(|s| !s.tabbed)
    }

    /// What each tab gets, views and then sessions, and how they stand. When they don't all
    /// fit with the + after them, the one in front keeps its whole name, in a chip that
    /// hugs it, and those behind it stand as names alone: whole while there's room, and
    /// then cut short with a "…", sharing the room evenly, and short of three letters, cut
    /// to their marks. Then the one in front has its name cut short too, down to three
    /// letters and the "…". The + stays after them all the while, and the button that
    /// maximizes the pane until only that last cut leaves it room. Only when the marks and
    /// the name in front cut short don't fit does the one in front show alone, with a
    /// chevron that lists every tab.
    fn fitted(&self, area: Rect) -> (Vec<u16>, Fit) {
        let mut widths = self.wanted_widths();
        let end = self.tabs_end.get();
        // The button that maximizes the pane keeps its columns at the row's end: the tabs
        // and the + have what's before them. It used to go when the row was short, which is
        // every row of a pane 40 columns wide, as Cellix's is inside Claude Code.
        let start = self.tabs_start(area);
        let room = end.saturating_sub(start + MAXIMIZE_ROOM);
        if end == 0 || widths.iter().sum::<u16>() + NEW_WIDTH <= room {
            return (widths, Fit::Whole);
        }
        // Cut short, the + stands after the tabs and the button right at the row's end, with
        // no column before it, and the names have what's between. Neither gives way to a name:
        // a + that went whenever a name was cut left a row of agents with nothing to start
        // another from (m1-agent-tabs, 131, 132, 167), so a tab behind is cut to its mark
        // first, as herdr's are. Where even the marks fit only without the button, it goes,
        // since every tab staying in sight comes first; the + stays while any tab does.
        let front = self.front_index().unwrap_or(0);
        let faces = self.faces();
        let behind: Vec<usize> = (0..faces.len())
            .filter(|index| *index != front && !self.untabbed(*index))
            .collect();
        // The tab in front keeps its whole name while the row has it besides the marks of
        // those behind; past that its name is cut, down to `front_least`, before the button
        // gives way or any tab goes into the list.
        let room = self.cut_fits(area).then(|| self.cut_room(area));
        let Some(room) = room else {
            let room = end.saturating_sub(start + MAXIMIZE_SHORT);
            for (index, width) in widths.iter_mut().enumerate() {
                *width = if index == front {
                    (*width + PICK_WIDTH).min(room)
                } else {
                    0
                };
            }
            return (widths, Fit::Front);
        };
        let (whole, floor) =
            (faces.get(front)).map_or((0, 0), |face| (self.hugging(face), self.front_least(face)));
        // The name in front comes before a first tab's column to stand its mark in the middle
        // of: taken from the name, it cut "og tags" to "og ta…" (m1-agent-tabs-narrow).
        let marks = (behind.iter())
            .map(|index| self.least(&faces[*index]))
            .sum::<u16>();
        let kept = whole.min(room.saturating_sub(marks)).max(floor);
        let rest = room.saturating_sub(kept);
        let stubs: Vec<u16> = faces.iter().map(|face| self.stub(face)).collect();
        for (index, width) in widths.iter_mut().enumerate() {
            *width = if index == front {
                kept
            } else if self.untabbed(index) {
                // A session with no tab of its own takes no columns, cut or whole.
                0
            } else {
                stubs[index]
            };
        }
        // The first tab's room to stand its mark in the middle of, where the row has it: where
        // it hasn't, every tab staying in the row comes first, as it did before (three agents
        // in the tour's narrow window, m1-agent-tabs-narrow).
        let widened = |index: usize| self.least_at(index, &faces[index]);
        let roomy = behind.iter().map(|index| widened(*index)).sum::<u16>() <= rest;
        let least = |index: usize| {
            if roomy {
                widened(index)
            } else {
                self.least(&faces[index])
            }
        };
        let taken = behind.iter().map(|index| widths[*index]).sum::<u16>();
        if taken > rest {
            for (index, width) in self.shared((&faces, &behind), least, rest) {
                widths[index] = width;
            }
        }
        (widths, Fit::Cut)
    }

    /// Where a side pane's tabs start, the sheet's line ends, in columns from the first tab's
    /// start: beside the file, its sheet starts half way into the column before the tabs; under
    /// it, at the first tab's own edge.
    fn sheet_line_end(&self, measure: &dyn cellix_render::Measure) -> f32 {
        let line = crate::measures::columns(crate::measures::line_pixels(measure), measure);
        let line = line.unwrap_or(0.0);
        if self.tabs_flush.get() {
            line
        } else {
            line - 0.5
        }
    }

    /// The first tab in the row, views and then sessions: the one beside the sheet's line.
    fn first_index(&self) -> Option<usize> {
        let views = self.views().len();
        if views > 0 {
            return Some(0);
        }
        self.sessions.iter().position(|session| session.tabbed)
    }

    /// Columns the tab at `index` takes cut to its mark. The first in the row has the sheet's
    /// line just before it, so it takes what it needs for its mark, and what its program is
    /// doing, to stand in the middle between that line and its end with its chip `LINE_AIR`
    /// from the line: in three columns, the first tab's mark stood 22 px from the line and 14
    /// from its end, and its chip, centred, would have come 4 px from the line (0.11.0's
    /// release review, A4, 131, 173-peek-narrow; the user's choice, a wider tab).
    fn least_at(&self, index: usize, face: &Face) -> u16 {
        let least = self.least(face);
        if self.in_cells() || Some(index) != self.first_index() {
            return least;
        }
        let cells = cellix_render::CellMeasure;
        let measure: &dyn cellix_render::Measure = self.measure.as_deref().unwrap_or(&cells);
        let air = crate::measures::columns(crate::measures::LINE_AIR, measure).unwrap_or(0.5);
        let wide = marks_wide(face.state) + (MARK_AIR + air) * 2.0 + self.sheet_line_end(measure);
        ((wide - 0.01).ceil() as u16).max(least)
    }

    /// The columns tabs cut short have between them: the row up to the button that maximizes
    /// the pane, or where they fit only without it, up to the icons, less the + after them.
    fn cut_room(&self, area: Rect) -> u16 {
        if self.cut_keeps_the_button(area) {
            return (self.row_room(area)).saturating_sub(MAXIMIZE_SHORT + NEW_WIDTH);
        }
        (self.row_room(area) + self.icons_air.get()).saturating_sub(NEW_WIDTH)
    }

    /// The columns the pane's part of the row has before the icons at the top right.
    fn row_room(&self, area: Rect) -> u16 {
        (self.tabs_end.get()).saturating_sub(self.tabs_start(area))
    }

    /// Columns the tabs take cut as far as they go: the one in front hugging its name cut
    /// short and its ×, and each behind it cut to its mark.
    fn cut_least(&self) -> u16 {
        let front = self.front_index().unwrap_or(0);
        let faces = self.faces();
        let kept = (faces.get(front)).map_or(0, |face| self.front_least(face));
        let behind = (faces.iter().enumerate())
            .filter(|(index, _)| *index != front && !self.untabbed(*index))
            .map(|(_, face)| self.least(face));
        kept + behind.sum::<u16>()
    }

    /// Whether the tabs, each cut to its mark, leave room for the + after them, whose last
    /// column of air may be the one kept clear before the icons. Three agents in a pane of 44
    /// columns were a column short of it, and showed the tab in front alone with its chevron
    /// and 154 px empty (m1-agent-tabs-narrow).
    fn cut_fits(&self, area: Rect) -> bool {
        self.cut_least() + NEW_WIDTH <= self.row_room(area) + self.icons_air.get()
    }

    /// Whether they leave room for the button that maximizes the pane as well.
    fn cut_keeps_the_button(&self, area: Rect) -> bool {
        self.cut_least() + NEW_WIDTH + MAXIMIZE_SHORT <= self.row_room(area)
    }

    /// Whether the + after the tabs is drawn: whenever the row has tabs, whole or cut short,
    /// and not where the tab in front shows alone with its chevron, whose list starts the
    /// same things.
    pub fn plus_shows(&self, area: Rect) -> bool {
        self.fit(area) != Fit::Front
    }

    /// Which tabs stand as names alone, views and then sessions: every one behind the tab
    /// in front, when the row is too short for them all. One shows no ×, and a click
    /// anywhere on it brings it forward.
    fn cut_short(&self, area: Rect) -> Vec<bool> {
        let fit = self.fit(area);
        let front = self.front_index().unwrap_or(0);
        let count = self.wanted_widths().len();
        (0..count)
            .map(|index| fit == Fit::Cut && index != front)
            .collect()
    }

    /// Where the tab in front comes among them all, views and then sessions.
    fn front_index(&self) -> Option<usize> {
        let views = self.views();
        let shown = |view: &(Front, &str, u16)| {
            self.front == view.0 || (view.0 == Front::Agents && self.listing())
        };
        views.iter().position(shown).or_else(|| {
            let session = self.active.filter(|_| self.front == Front::Session)?;
            Some(views.len() + session)
        })
    }

    /// What each tab gets, views and then sessions.
    fn tab_widths(&self, area: Rect) -> Vec<u16> {
        self.fitted(area).0
    }

    /// Every tab, views and then sessions, with what it's called and whether it's in front,
    /// for the list the chevron opens.
    pub fn every_tab(&self) -> Vec<(PaneTab, String, bool)> {
        let front = self.front_index();
        let views = self.views().into_iter().map(|(view, name, _)| {
            let counted = match view {
                Front::Comments => self.comment_count.get(),
                _ => 0,
            };
            let name = if counted > 0 {
                format!("{name} {counted}")
            } else {
                name.to_string()
            };
            (PaneTab::View(view), name)
        });
        let names = self.session_names();
        let sessions = (self.sessions.iter().zip(names).enumerate())
            .filter(|(_, (session, _))| session.tabbed)
            .map(|(index, (_, (shown, _)))| (PaneTab::Session(index), shown));
        let all = views.chain(sessions).enumerate();
        all.map(|(index, (tab, name))| (tab, name, Some(index) == front))
            .collect()
    }

    /// What an agent's tab says of its context, for a tooltip, with the pointer at `x`.
    pub fn context_tip(&self, area: Rect, x: u16) -> Option<String> {
        let (index, _) = self
            .tabs(area)
            .into_iter()
            .enumerate()
            .find(|(_, (start, end))| x >= *start && x < *end)?;
        let session = self.sessions.get(index)?;
        let usage = (session.usage.as_ref())
            .filter(|u| u.percent().is_some())
            .map(crate::transcript::Usage::describe);
        // What it's doing, in a word, first.
        match (session.state_word(), usage) {
            (Some(word), Some(usage)) => Some(format!("{word} · {usage}")),
            (Some(word), None) => Some(word.to_string()),
            (None, usage) => usage,
        }
    }

    /// The column the tab under `x` starts at, a view's or a session's, which its tip
    /// stands from.
    pub fn tab_start_at(&self, area: Rect, x: u16) -> Option<u16> {
        let tabs = self.tab_rects(area);
        let under = tabs.into_iter().find(|tab| x >= tab.x && x < tab.right());
        under.map(|tab| tab.x)
    }

    /// The place among the sessions of the one whose tab is under `x`: none over a view's tab.
    pub fn session_at(&self, area: Rect, x: u16) -> Option<usize> {
        let mut tabs = self.tabs(area).into_iter();
        let index = tabs.position(|(start, end)| x >= start && x < end)?;
        (index < self.sessions.len()).then_some(index)
    }

    /// The number of the tab under `x`, counting from 1 as Ctrl+number does.
    pub fn tab_number_at(&self, area: Rect, x: u16) -> Option<usize> {
        let tabs = self.tab_rects(area);
        let at = tabs.iter().position(|tab| x >= tab.x && x < tab.right())?;
        Some(at + 1)
    }

    /// How many tabs the pane has, which Ctrl+9's last is counted among.
    pub fn tab_count(&self) -> usize {
        self.every_tab().len()
    }

    /// The full name of a tab that shows less of it, for a tooltip: one too narrow to show it,
    /// or an agent's named by its topic or what was first asked, cut short.
    pub fn cut_name(&self, area: Rect, x: u16) -> Option<String> {
        let wanted = self.wanted_widths();
        let widths = self.tab_widths(area);
        let views = self.views();
        // A view's name is whole on its tab, with its count; a session's may be cut short.
        let names = (views.iter().map(|view| (view.1.to_string(), false))).chain(
            self.session_names()
                .into_iter()
                .map(|(_, whole)| (whole, true)),
        );
        let mut at = self.tabs_start(area);
        let pick = if self.picking(area) { PICK_WIDTH } else { 0 };
        let cutting = self.fit(area) == Fit::Cut;
        let cuts = self.cut_short(area);
        let faces = self.faces();
        let tabs = names.zip(widths).zip(wanted).zip(cuts).zip(faces);
        for (((((name, session), width), full), cut), face) in tabs {
            if x >= at && x < at + width {
                // Standing as a name alone, it's cut when that name has no room.
                let short = cut && self.stub(&face) > width;
                let stub = pick > 0 && width < full + pick;
                // In front of tabs cut short, it's cut when its chip can't hug it whole.
                let squeezed = cutting && !cut && width < self.hugging(&face);
                let shortened = session && name != face.text;
                return (short || stub || squeezed || shortened).then_some(name);
            }
            at += width;
        }
        None
    }

    /// Each view's tab, where it stands.
    fn view_tabs(&self, area: Rect) -> Vec<(Front, &'static str, Rect)> {
        let mut x = self.tabs_start(area);
        let widths = self.tab_widths(area);
        let views = self.views().into_iter().zip(widths);
        let tabs = views.map(|((front, name, _), width)| {
            let tab = Rect::new(x, area.y, width, 1);
            x += width;
            (front, name, tab)
        });
        tabs.collect()
    }

    /// Where the button that maximizes the pane starts: a column after the +, and where the
    /// row is too short for every tab and the +, no further than the end of the pane's own
    /// part of it, so the + always stands in the middle between the last tab and it, and any
    /// room the tabs leave falls after it. Kept at the row's end while tabs cut to their marks
    /// left room, it stood 70 px after the + and 39 before it (the release review of 0.12.0,
    /// m2-agents-urgency, 71-sample-changes-row-narrow). With only the tab in front and its
    /// chevron, at the row's end.
    pub fn maximize_button(&self, area: Rect) -> u16 {
        let (widths, fit) = self.fitted(area);
        self.maximize_at(self.tabs_start(area) + widths.iter().sum::<u16>(), fit)
    }

    fn maximize_at(&self, plus: u16, fit: Fit) -> u16 {
        let end = self.tabs_end.get();
        let after = plus + NEW_WIDTH + MAXIMIZE_GAP;
        match fit {
            _ if end == 0 => after,
            Fit::Whole => after,
            Fit::Cut => after.min(end.saturating_sub(MAXIMIZE_SHORT)),
            Fit::Front => end.saturating_sub(MAXIMIZE_SHORT),
        }
    }

    /// Whether that button shows. It does but where the tabs, each behind cut to its mark and
    /// the one in front to three letters of its name, fit with the + only without it: tabs
    /// are cut that far before it gives way, and it gives way before any tab goes into the
    /// chevron's list. There a double click on a tab still maximizes the pane, and dragging
    /// the pane a little wider brings the button back.
    pub fn maximize_shows(&self, area: Rect) -> bool {
        self.shows_maximize(area, self.fit(area))
    }

    fn shows_maximize(&self, area: Rect, fit: Fit) -> bool {
        let end = self.tabs_end.get();
        if end == 0 {
            return true;
        }
        match fit {
            Fit::Whole => true,
            Fit::Cut => self.cut_keeps_the_button(area),
            // One tab and its chevron: the rest of the row is free.
            Fit::Front => end >= self.tabs_start(area) + MAXIMIZE_SHORT,
        }
    }

    #[cfg(test)]
    pub fn new_button_for_test(&self, area: Rect) -> u16 {
        self.tabs(area).last().map_or(self.first_tab(area), |t| t.1)
    }

    #[cfg(test)]
    pub fn view_tabs_for_test(&self, area: Rect) -> Vec<(Front, &'static str, Rect)> {
        self.view_tabs(area)
    }

    /// Where sessions' tabs start, after the fixed ones.
    fn first_tab(&self, area: Rect) -> u16 {
        let views = self
            .view_tabs(area)
            .iter()
            .map(|view| view.2.w)
            .sum::<u16>();
        self.tabs_start(area) + views
    }

    /// Takes a view's tab away, and what it shows.
    pub fn close_view(&mut self, view: Front) {
        let showing = self.front == view || (view == Front::Agents && self.listing());
        match view {
            Front::Pdf => {
                self.pdf = None;
                self.pdf_spot = None;
            }
            Front::Log => self.log.clear(),
            Front::Problems => self.problems = false,
            Front::Ports => self.ports = false,
            Front::Agents => self.agents_tab = false,
            Front::Comments => self.comments_tab = false,
            Front::Session => {}
        }
        if showing {
            self.next_tab();
        }
    }

    /// The furthest the log scrolls in a screen `height` rows tall: its last line at the bottom.
    pub fn log_last(&self, height: u16) -> usize {
        self.log.len().saturating_sub(height as usize)
    }

    fn log_top(&self, height: u16) -> usize {
        self.tops.of(Front::Log).min(self.log_last(height))
    }

    /// The log line at a row of the screen.
    pub fn log_line(&self, screen: Rect, y: u16) -> Option<String> {
        let row = y.checked_sub(screen.y)? as usize;
        self.log.get(self.log_top(screen.h) + row).cloned()
    }

    pub fn draw_log(
        &self,
        grid: &mut Grid,
        screen: Rect,
        hover: Option<(u16, u16)>,
        theme: &Theme,
    ) {
        grid.fill(screen, theme.sidebar);
        let palette = terminal::palette_of(theme);
        let top = self.log_top(screen.h);
        let lines = self.log.iter().skip(top).take(screen.h as usize);
        for (row, line) in lines.enumerate() {
            let y = screen.y + row as u16;
            let whole = Rect::new(screen.x, y, screen.w, 1);
            if hover.is_some_and(|h| whole.contains(h.0, h.1)) {
                grid.panel(
                    Bounds::inset(whole, 0.3, 0.06),
                    12,
                    Some(theme.row_hover),
                    None,
                );
            }
            let lowered = line.to_lowercase();
            let fg = if lowered.starts_with("error")
                || line.starts_with('!')
                || lowered.contains(": error")
            {
                palette[1]
            } else if lowered.contains("warning") || lowered.contains("overfull") {
                palette[3]
            } else {
                theme.sidebar.fg
            };
            let style = Style {
                fg,
                ..theme.sidebar
            };
            grid.put_str(screen.x + 1, y, line, style, screen.right());
        }
    }

    /// Each tab as (start, end) columns.
    fn tabs(&self, area: Rect) -> Vec<(u16, u16)> {
        let mut x = self.first_tab(area);
        let widths = self.tab_widths(area);
        self.sessions
            .iter()
            .zip(widths.into_iter().skip(self.views().len()))
            .map(|(_, width)| {
                let tab = (x, x + width);
                x += width;
                tab
            })
            .collect()
    }

    /// Every tab where it stands, views and then sessions.
    fn tab_rects(&self, area: Rect) -> Vec<Rect> {
        self.rects_for(area, self.tab_widths(area))
    }

    fn rects_for(&self, area: Rect, widths: Vec<u16>) -> Vec<Rect> {
        let mut x = self.tabs_start(area);
        let tabs = widths.into_iter().map(|width| {
            let tab = Rect::new(x, area.y, width, 1);
            x += width;
            tab
        });
        tabs.collect()
    }

    /// Where the parts of a whole tab stand, each as a place in cells and the column it has
    /// on cells. Where there are pictures they follow one another as they're painted: its mark,
    /// its words, how full its agent's context is, what it's doing half a cell after them, and
    /// 12 px on its chevron or its ×. Its words are cut short with a "…" only where the tab
    /// hasn't the width they're painted at.
    fn parts(
        &self,
        face: &Face,
        tab: Rect,
        (hugs, picking): (bool, bool),
        measure: &dyn cellix_render::Measure,
    ) -> Parts {
        let font = cellix_render::Font::default();
        let right = tab.right();
        // The cell a whole tab's name starts in: a column sooner where the chip hugs it.
        let name_cell = tab.x + if hugs { 1 } else { 2 };
        let first = name_cell + if face.icon.is_some() { ICON_ROOM } else { 0 };
        let lead = f32::from(tab.x) + TAB_TEXT;
        let (icon_x, name_x) = match face.icon {
            Some(_) => (lead + ICON_MIDDLE, lead + ICON_SHIFT),
            None => (lead, lead),
        };
        if measure.in_cells() {
            // The ×, in a chip that hugs its name, a column from its end and with a column
            // before it that the name stops short of.
            let (close, stop) = if hugs {
                (
                    (f32::from(right) - 2.0, right.saturating_sub(2)),
                    right.saturating_sub(3),
                )
            } else {
                let at = right.saturating_sub(CLOSE_WIDTH + 1);
                ((f32::from(at), at), at)
            };
            let pick = picking.then(|| close.1.saturating_sub(PICK_WIDTH));
            let end = pick.unwrap_or(stop);
            let stop = if face.state.is_some() {
                end.saturating_sub(MARK_ROOM)
            } else {
                end
            };
            let letters = |text: &str| text.chars().count() as u16;
            // In a squeezed tab borrow one leading space before letting
            // the name touch its close button. Keep the button's hit area.
            let shift = u16::from(!hugs && first + letters(&face.text) >= stop);
            let name_cell = name_cell - shift;
            let first = first - shift;
            let whole = tab.w >= self.whole_width(face, None) + pick.map_or(0, |_| PICK_WIDTH);
            let context = (face.context.as_deref()).filter(|_| whole).map(|_| {
                let x = (first + letters(&face.text) + CONTEXT_GAP).min(stop.saturating_sub(1));
                (f32::from(x), x)
            });
            let named = (first + letters(&face.text)).min(context.map_or(stop, |c| c.1));
            let after = match (&face.context, context) {
                (Some(text), Some((_, x))) => x + letters(text),
                _ => named,
            };
            let end_at = pick.map_or(close.0, f32::from);
            let state = f32::from(after + 1).min(end_at - 2.0);
            // A name with no room for all its letters ends in a "…", its " (2)" kept, as it
            // does where there are pictures: stopped at its last column, it read as whole.
            // What it says after its name runs to the room's end: stopped where it starts, as
            // the name is, it was never drawn on cells.
            let name_stop = context.map_or(stop, |c| c.1);
            let text = elide_name(
                &face.text,
                f32::from(name_stop.saturating_sub(first)),
                measure,
            );
            return Parts {
                icon: (icon_x, name_cell),
                name: (name_x, first),
                stop: name_stop,
                text,
                context: context.map(|c| (c, stop)),
                state: (state, state as u16),
                pick: pick.map(|x| (f32::from(x), x)),
                close,
                close_cell: close.0.floor() as u16,
            };
        }
        let state = if face.state.is_some() {
            STATE_AIR + MARK_WIDE
        } else {
            0.0
        };
        let chevron = if picking { f32::from(PICK_WIDTH) } else { 0.0 };
        // Its columns may have rounded away a sliver of the air after its ×.
        let room = f32::from(right) + ROUNDING - TAIL - chevron - state - name_x;
        let full = measure.width(&face.text, font);
        let said = (face.context.as_deref())
            .map(|text| (text, CONTEXT_AIR + self.small_width(text)))
            .filter(|(_, wide)| full + wide <= room);
        let text = elide_name(&face.text, room - said.map_or(0.0, |s| s.1), measure);
        let name_end = name_x + measure.width(&text, font);
        let mut after = name_end;
        let context = said.map(|(text, wide)| {
            let x = name_end + CONTEXT_AIR;
            after = name_end + wide;
            (x, text.chars().count() as u16)
        });
        let state_x = after + STATE_AIR;
        if face.state.is_some() {
            after = state_x + MARK_WIDE;
        }
        let close = after + chevron + CLOSE_AIR;
        // What its whole columns hold past what it paints is shared by its two ends, so the
        // air before its mark and after its × is the same in every tab, whatever it shows:
        // left after the ×, it made that air 9 px in one tab and 22 in the next, by how the
        // columns rounded, and shared as the tab stood with nothing to say, a working tab had
        // 9 px after its × and an idle one 25 (0.11.0's final review, P12). What it's doing
        // has its own room before the ×.
        // A third of it goes before the mark, a third between the name, or what it's doing,
        // and the ×, and a third after the ×: halved at its ends, the air before the mark ran
        // from 16 px to 24 by tab. What it's doing has its own two columns (`tab_columns`), so
        // the share is reckoned as the tab stands with nothing to say, and the name stays put.
        let slack = f32::from(right) - (close + HUG_CLOSE);
        let quiet = close + HUG_CLOSE - f32::from(tab.x) - state;
        let idle = f32::from(columns(quiet)) - quiet;
        let third = if text == face.text && (-1.0..1.0).contains(&slack) {
            idle / 3.0
        } else {
            0.0
        };
        // A name cut short leaves less than a letter over: half of it goes before the mark, so
        // the tab's two ends have the same air, as a whole tab's do. All of it after the ×, a
        // name cut in front had 17 px before its mark and 25 after its × (m1-agent-names).
        let (third, after_name) = if text != face.text && slack > 0.0 {
            (slack / 2.0, slack / 2.0)
        } else {
            (third, third * 2.0)
        };
        let (icon_x, name_x, name_end) = (icon_x + third, name_x + third, name_end + third);
        let context = context.map(|(x, letters)| (x + third, letters));
        let (state_x, after) = (state_x + third, after + third);
        let close = close + after_name;
        // What the cell tier's letters say, which the screen's text is: painted words are
        // narrower than their letters, so the parts' letters stand from the tab's end, its ×
        // in its last column, its chevron and what it's doing before that, its context before
        // those, and its name from where it's painted up to them. The cells keep what they can
        // of the name; a click goes by what's painted.
        let close_cell = right.saturating_sub(1);
        let pick_cell = close_cell.saturating_sub(1);
        let pick = picking.then_some((after + CLOSE_AIR, pick_cell));
        let state_cell = if picking { pick_cell } else { close_cell }.saturating_sub(1);
        let next = match (face.state, picking) {
            (Some(_), _) => state_cell,
            (None, true) => pick_cell,
            (None, false) => close_cell,
        };
        let first = tab.x + if face.icon.is_some() { 3 } else { 1 };
        let context = context.map(|(x, letters)| (x, next.saturating_sub(letters).max(first)));
        let named = context.map_or(next, |c| c.1);
        Parts {
            icon: (icon_x, tab.x + 1),
            name: (name_x, first),
            // What's painted runs to its own end, whatever its letters have.
            stop: named.max(name_end.ceil() as u16).max(first),
            text,
            context: context.map(|c| (c, next)),
            state: (state_x, state_cell),
            pick,
            close: (close, close.floor() as u16),
            close_cell,
        }
    }

    pub fn hit(&self, area: Rect, x: u16) -> Option<TabHit> {
        if x + HIDE_WIDTH >= area.right() {
            return Some(TabHit::Hide);
        }
        let fit = self.fit(area);
        let picking = fit == Fit::Front;
        let cuts = self.cut_short(area);
        let views = self.views();
        let faces = self.faces();
        let cells = cellix_render::CellMeasure;
        let measure: &dyn cellix_render::Measure = self.measure.as_deref().unwrap_or(&cells);
        for (index, tab) in self.tab_rects(area).into_iter().enumerate() {
            if tab.w == 0 || x < tab.x || x >= tab.right() {
                continue;
            }
            let pick = |close: bool| match views.get(index) {
                Some(view) if close => TabHit::CloseView(view.0),
                Some(view) => TabHit::View(view.0),
                None if close => TabHit::Close(index - views.len()),
                None => TabHit::Tab(index - views.len()),
            };
            // Behind the one in front, a tab has no × to miss: all of it brings it forward.
            if cuts[index] {
                return Some(pick(false));
            }
            let parts = self.parts(&faces[index], tab, (fit == Fit::Cut, picking), measure);
            let close = parts.close.1;
            if picking && x + PICK_WIDTH >= close && x < close {
                return Some(TabHit::Pick);
            }
            return Some(pick(x >= close));
        }
        let end = self.plus_x(area);
        // Out of room, the + gives way: the icons at the top right start the same things.
        if self.plus_shows(area) && x >= end && x < end + NEW_WIDTH {
            return Some(TabHit::New);
        }
        let maximize = self.maximize_button(area);
        let on_it = x >= maximize && x < maximize + MAXIMIZE_WIDTH;
        (on_it && self.maximize_shows(area)).then_some(TabHit::Maximize)
    }

    /// Where each tab at its marks starts what it paints, where two or more stand side by side
    /// behind the one in front: their ink with the same air from each to the next, and half of
    /// it at either end of them, so the line between two stands as far from both on every one.
    /// Each centred in its own whole columns, they had 14 to 21 px between their ink and the
    /// line beside it, by how their columns rounded (the release review of 0.12.0,
    /// m2-agents-urgency). The first tab in the row keeps its own middle from the sheet's line
    /// (`least_at`). None on cells, or for a tab that isn't at its marks.
    fn even_marks(
        &self,
        rects: &[Rect],
        (faces, cuts, letters): (&[Face], &[bool], Option<usize>),
        measure: &dyn cellix_render::Measure,
    ) -> Vec<Option<f32>> {
        let mut slots = vec![None; faces.len()];
        if measure.in_cells() {
            return slots;
        }
        let first = self.first_index();
        let at_marks = |index: usize| {
            let (tab, face) = (rects[index], &faces[index]);
            let lead = self.cut_lead(face, measure);
            cuts[index]
                && Some(index) != first
                && cut_words((tab, lead, letters), face, measure).is_none()
        };
        // The tabs in the row, without a session's that has no tab of its own.
        let shown: Vec<usize> = (0..faces.len().min(rects.len()))
            .filter(|index| rects[*index].w > 0)
            .collect();
        let mut at = 0;
        while at < shown.len() {
            if !at_marks(shown[at]) {
                at += 1;
                continue;
            }
            let mut end = at + 1;
            while end < shown.len() && at_marks(shown[end]) {
                end += 1;
            }
            let run = &shown[at..end];
            if run.len() > 1 {
                let inks: Vec<(f32, f32)> = (run.iter())
                    .map(|index| marks_ink(faces[*index].state, measure))
                    .collect();
                let from = f32::from(rects[run[0]].x);
                let to = f32::from(rects[run[run.len() - 1]].right());
                let inked: f32 = inks.iter().map(|(start, end)| end - start).sum();
                let gap = (to - from - inked) / run.len() as f32;
                let mut x = from + gap / 2.0;
                for (index, (start, end)) in run.iter().zip(inks) {
                    slots[*index] = Some(x - start);
                    x += end - start + gap;
                }
            }
            at = end;
        }
        slots
    }

    /// The title row, in the frame's colour, with tabs like the editor's.
    pub fn draw_tabs(
        &self,
        grid: &mut Grid,
        area: Rect,
        (hover, maximized): (Option<(u16, u16)>, bool),
        theme: &Theme,
        measure: &dyn cellix_render::Measure,
    ) {
        let row = Rect::new(area.x, area.y, area.w, 1);
        grid.fill(row, theme.tab);
        // Fitting measures every tab. Use the same layout for their marks,
        // the names, the + and the maximize button throughout this frame.
        let (widths, fit) = self.fitted(area);
        let hugs = fit == Fit::Cut;
        let front = self.front_index().unwrap_or(0);
        let cuts: Vec<bool> = (0..widths.len()).map(|i| hugs && i != front).collect();
        let faces = self.faces();
        let views = self.views();
        // As many letters as the name cut shortest shows, which every name cut short shows,
        // so the tabs behind show the same number: what a column's rounding gives one more
        // than another stands as air (the user's choice after 0.11.0's release check, R3).
        let letters = (0..faces.len())
            .filter(|index| cuts[*index] && widths[*index] > 0)
            .filter_map(|index| {
                let shown = self.letters_shown(&faces[index], widths[index]);
                (shown < faces[index].text.chars().count()).then_some(shown)
            })
            .min()
            .filter(|letters| *letters >= CUT_LETTERS);
        let rects = self.rects_for(area, widths);
        let plus = rects
            .last()
            .map_or(self.tabs_start(area), |tab| tab.right());
        let slots = self.even_marks(&rects, (&faces, &cuts, letters), measure);
        let chevron = |grid: &mut Grid, at: (f32, u16), style: Style| {
            let quiet = Style {
                bold: false,
                ..style
            };
            grid.glyph_in(at, area.y, (Icon::ChevronDown, quiet.fg), "▾", quiet);
        };
        // The tab before, where it ended, and where its last ink ended unless it was in front
        // or under the pointer, for the line between two behind it side by side.
        let mut before: Option<(u16, Option<f32>)> = None;
        // Where the last tab's ink ends, its × where it keeps room for one, for the +.
        let mut last_ink: Option<f32> = None;
        let run_on = crate::measures::words_run_on(measure);
        for (index, (face, tab)) in faces.iter().zip(rects).enumerate() {
            // Out of room, only the tab in front has columns; the rest are in its list.
            if tab.w == 0 {
                continue;
            }
            use cellix_render::{RegionKind, region};
            let start = grid.painted_so_far();
            let session = index
                .checked_sub(views.len())
                .and_then(|at| self.sessions.get(at));
            let on = match (session, views.get(index)) {
                (Some(_), _) => {
                    self.active == Some(index - views.len()) && self.front == Front::Session
                }
                (None, Some(view)) => {
                    self.front == view.0 || (view.0 == Front::Agents && self.listing())
                }
                (None, None) => false,
            };
            let hovered = hover.is_some_and(|h| tab.contains(h.0, h.1));
            // A tab in front, or under the pointer, has its words in the text's own colour,
            // whatever its program is doing: one that ended says so by its mark.
            let style = Style {
                fg: if on || hovered {
                    theme.text.fg
                } else {
                    theme.tab_behind()
                },
                bg: if on { theme.sidebar.bg } else { theme.tab.bg },
                ..theme.tab
            };
            let style = if on && measure.in_cells() {
                cellix_components::console::selected(style, theme.accent)
            } else {
                style
            };
            let describe = |grid: &mut Grid| {
                let mut state = 0;
                if hovered {
                    state |= region::HOVER;
                }
                if on {
                    state |= region::SELECTED;
                }
                grid.tag(
                    start,
                    RegionKind::Tab {
                        closable: session.is_some(),
                    },
                    cellix_render::Bounds::inset(tab, 0., 0.),
                    region::key(("side", session.map(|s| s.serial()), &face.text)),
                    state,
                    Some(&face.text),
                );
            };
            let marked = |icon: Icon| {
                let colour = match session {
                    Some(session) if session.exited => theme.disabled,
                    Some(_) => icon_colour(icon, theme),
                    None => style.fg,
                };
                (icon, colour, initial(icon, &face.text))
            };
            let mark = face.icon.map(marked);
            let cut = cuts[index];
            // A helper's tab starts with its lead's colour, as in the agents layout.
            let slot = (index.checked_sub(views.len()))
                .and_then(|at| crate::team_core::lead_over(&self.sessions, at));
            let bar = |grid: &mut Grid| {
                if let Some(slot) = slot {
                    let at = (f32::from(tab.x) + 0.3, tab.x);
                    crate::agents::lead_bar(grid, at, area.y, slot, (measure, theme), style);
                }
            };
            // Two tabs behind the one in front, side by side, have a hairline between them, so
            // the state at the end of one is never read as the next one's, and the room a tab
            // keeps for its × reads as its own: whole, an unselected tab's 54 px after its
            // dot stood with nothing to say where it ended. The tab in front is its own shape,
            // and one under the pointer has its chip there. The line stands in the middle of
            // the air between the ink of the two, as between two files' tabs: at their edge,
            // it stood nearer the next one's mark by as much as that tab's mark is set in.
            let after = before.filter(|(end, _)| *end == tab.x).and_then(|b| b.1);
            let quiet = !on && !hovered && !measure.in_cells();
            let line = |grid: &mut Grid, first: f32| {
                if let Some(last) = after.filter(|_| quiet) {
                    let x = (last + first) / 2.0;
                    let line = Bounds::cells(x, f32::from(area.y) + 0.28, 0.0, 0.44);
                    grid.hairline(line, theme.border);
                }
            };
            if cut {
                let marks = (mark, marked(face.mark));
                let lead = self.cut_lead(face, measure);
                // The first tab's room starts at the sheet's line just before it, where the
                // row gave it the room to stand in the middle of.
                let first = Some(index) == self.first_index();
                let edge = if first && tab.w >= self.least_at(index, face) {
                    f32::from(tab.x) + self.sheet_line_end(measure)
                } else {
                    f32::from(tab.x)
                };
                let ink = cut_tab(
                    grid,
                    (tab, lead, (edge, slots[index]), letters),
                    face,
                    (style, hovered, marks),
                    (measure, theme),
                );
                if let Some(ink) = ink {
                    line(grid, ink.0);
                }
                before = Some((tab.right(), ink.filter(|_| quiet).map(|ink| ink.1)));
                last_ink = ink.map(|ink| ink.1);
                bar(grid);
                describe(grid);
                continue;
            }
            // Where the views are icons, the one showing has a column and no tab to draw.
            if on && tab.w > CLOSE_WIDTH + 1 {
                front_tab(grid, tab, theme, measure.in_cells());
            }
            bar(grid);
            let parts = self.parts(face, tab, (hugs, fit == Fit::Front), measure);
            if let Some(mark) = mark {
                tab_icon(grid, mark, parts.icon, area.y, style);
            }
            grid.label_at(
                parts.name.0,
                parts.name.1,
                area.y,
                &parts.text,
                style,
                parts.stop,
                100,
            );
            if let (Some(text), Some(((px, cell), stop))) = (&face.context, parts.context) {
                let percent = session
                    .and_then(|s| s.usage.as_ref())
                    .and_then(|u| u.percent());
                let fg = match percent {
                    Some(p) if p >= crate::transcript::FULL => theme.error,
                    Some(p) if p >= crate::transcript::WARN => theme.attention,
                    _ => theme.gutter.fg,
                };
                let quiet = Style { fg, ..style };
                grid.label_at(px, cell, area.y, text, quiet, stop, CONTEXT_SIZE);
            }
            // What its agent is doing stands in the room a spinner has before the ×, a dot in
            // its middle: at its start, a needs-you dot stood 24 to 28 px from the × against a
            // spinner's 19 (0.11.0's release check, m1-agent-tab-asking, 170).
            if let Some(state) = face.state {
                draw_mark_in(grid, (parts.state, area.y), state, style, theme);
            }
            // Where its ink starts and ends, for the line between it and a tab beside it.
            let first = match face.icon {
                Some(_) => parts.icon.0 - ICON_SIZE + mark_ink(measure),
                None => parts.name.0,
            };
            let last = match (face.state, &face.context, parts.context) {
                (Some(state), ..) => state_ink(state, parts.state.0, measure).1,
                (None, Some(text), Some(((px, _), _))) => px + self.small_width(text),
                _ => {
                    parts.name.0 + measure.width(&parts.text, cellix_render::Font::default())
                        - run_on
                }
            };
            line(grid, first);
            before = Some((tab.right(), quiet.then_some(last)));
            // Where its ink ends for the + after it: its × in front, where it's drawn; behind,
            // what it draws, as the + is placed by what's drawn in every row. Its ×, shown
            // only under the pointer, has the room the tab keeps: the + stood 79 px after a
            // tab behind's spinner and 47 before the button (the release review of 0.12.0, 172).
            let close = parts.close.0 - cellix_render::GLYPH_LEAD;
            last_ink = Some(if on {
                close + square(cellix_render::GLYPH, measure) * (1.0 - CLOSE_INK)
            } else {
                last
            });
            if let Some(at) = parts.pick {
                chevron(grid, at, style);
            }
            if on || hovered {
                let quiet = Style {
                    bold: false,
                    fg: if hovered {
                        theme.text.fg
                    } else {
                        theme.gutter.fg
                    },
                    ..style
                };
                let at = (parts.close.0, parts.close_cell);
                grid.glyph_in(at, area.y, (Icon::Close, quiet.fg), "×", quiet);
            }
            describe(grid);
        }
        let button = Rect::new(plus, area.y, NEW_WIDTH, 1);
        let on_it = hover.is_some_and(|h| button.contains(h.0, h.1));
        // Out of room, the + gives way: the icons at the top right start the same things.
        let plus_shows = fit != Fit::Front;
        // The plus sign has less ink than a capital. Match the nearby controls.
        let font = cellix_render::Font {
            size: 125,
            ..Default::default()
        };
        let plus_wide = measure.width("+", font);
        let maximize = self.maximize_at(plus, fit);
        let shows_maximize = maximized || self.shows_maximize(area, fit);
        // With the button that maximizes the pane right after it, the + stands in the middle
        // of the air from the last tab's ink to that button's: at the start of its columns, it
        // stood 39 px after a tab's × and 34 before the button's ink (0.11.0's release check,
        // m1-agent-tabs), and 41 and 51 with a column between them.
        let middle = match last_ink {
            Some(ink)
                if !measure.in_cells()
                    && shows_maximize
                    && maximize <= plus + NEW_WIDTH + MAXIMIZE_GAP =>
            {
                let side = square(ACTION_ICON, measure);
                let icon = f32::from(maximize) + f32::from(MAXIMIZE_WIDTH) / 2.0 - ACTION_ICON;
                (ink + icon + side * MAXIMIZE_INK) / 2.0
            }
            _ => f32::from(plus + 1) + plus_wide / 2.0,
        };
        if on_it && plus_shows {
            let wide = f32::from(NEW_WIDTH) - 0.2;
            let at = (middle - wide / 2.0, area.y, wide);
            crate::measures::bar_chip(grid, at, (16, theme.row_hover), measure);
        }
        let style = Style {
            fg: if on_it {
                theme.text.fg
            } else {
                theme.gutter.fg
            },
            ..theme.tab
        };
        if plus_shows {
            let at = middle - plus_wide / 2.0;
            grid.label_at(at, plus + 1, area.y, "+", style, area.right(), font.size);
        }
        // Maximized, it stands on the chip a selected icon has, so it's plain how to get back.
        // In a short row it keeps its place at the end of the pane's part of it, where it
        // gave way with the +: a pane that can't be maximized is stuck at its width.
        let button = Rect::new(maximize, area.y, MAXIMIZE_WIDTH, 1);
        if shows_maximize {
            let on_it = hover.is_some_and(|h| button.contains(h.0, h.1));
            if maximized || on_it {
                let fill = if maximized {
                    theme.tint
                } else {
                    theme.row_hover
                };
                // The chip the icons beside it have, around its middle.
                let wide = ACTION_PILL.0;
                let middle = button.x as f32 + button.w as f32 / 2.0;
                let at = (middle - wide / 2.0, area.y, wide);
                crate::measures::bar_chip(grid, at, (HIDE_RADIUS, fill), measure);
            }
            let icon = if maximized {
                Icon::Minimize
            } else {
                Icon::Maximize
            };
            let fg = if maximized || on_it {
                theme.text.fg
            } else {
                theme.gutter.fg
            };
            // The size of the icons at the top right, which it stands among.
            crate::toolbar::draw_icon(grid, (icon, ACTION_ICON), button, fg, theme.tab);
        }
        // With the pane at the window's left the button stands at the top right instead.
        if self.on_left.get() {
            return;
        }
        // Drawn last, over any tabs that reach this far, so it can always be found.
        let hide = Rect::new(
            area.right().saturating_sub(HIDE_WIDTH),
            area.y,
            HIDE_WIDTH,
            1,
        );
        grid.fill(hide, theme.tab);
        let on_it = hover.is_some_and(|h| hide.contains(h.0, h.1));
        // Two columns from the end of the pane's row, which is a column short of the
        // window's edge, so its chip keeps two columns clear of that.
        let middle = hide.x as f32 + 1.0;
        if on_it {
            // The chip the icons beside it have on hover.
            let wide = HIDE_PILL.0;
            let at = (middle - wide / 2.0, area.y, wide);
            crate::measures::bar_chip(grid, at, (HIDE_RADIUS, theme.row_hover), measure);
        }
        let fg = if on_it {
            theme.text.fg
        } else {
            theme.gutter.fg
        };
        // A window with its right part filled, not an ×: the pane hides, and nothing in the
        // corner reads as closing more than that. The size of the icons beside it.
        let cell = Rect::new(hide.x, area.y, 2, 1);
        debug_assert_eq!(cell.x as f32 + cell.w as f32 / 2.0, middle);
        // Standing under the file, the window's foot is the part filled, as VS Code's panel
        // button has it; beside the file, its right part.
        let icon = if self.tabs_flush.get() {
            Icon::HidePanel
        } else {
            Icon::HidePane
        };

        crate::toolbar::draw_icon(grid, (icon, ACTION_ICON), cell, fg, theme.tab);
    }
}

/// The pane's tab in front, in the shape a file's has: the colour of the pane under it, the
/// accent's line along its top, and its top corners rounded into the strip. In cells the
/// colour alone says it.
pub(crate) fn front_tab(grid: &mut Grid, tab: Rect, theme: &Theme, in_cells: bool) {
    let style = Style {
        bg: theme.sidebar.bg,
        underline: false,
        ..theme.tab
    };
    grid.fill(tab, style);
    if in_cells {
        return;
    }
    let (x, y, w) = (f32::from(tab.x), f32::from(tab.y), f32::from(tab.w));
    grid.panel(
        Bounds::cells(x, y + 1.0 - FRONT_LINE, w, FRONT_LINE),
        0,
        Some(theme.accent),
        None,
    );
}

/// What a tab of the pane shows: its words, the mark before them, how full its agent's context
/// is, and what its program is doing.
struct Face {
    text: String,
    icon: Option<Icon>,
    /// The mark it's cut to where its name has no room, on cells too, where a view's tab is
    /// otherwise its name alone.
    mark: Icon,
    context: Option<String>,
    state: Option<TabMark>,
}

/// Where the parts of a whole tab stand, each as a place in cells and its column on cells.
struct Parts {
    icon: (f32, u16),
    name: (f32, u16),
    /// The column its words stop before.
    stop: u16,
    /// Its words as they fit, cut short with a "…" only where they don't.
    text: String,
    /// How full its agent's context is, and the column that stops before.
    context: Option<((f32, u16), u16)>,
    state: (f32, u16),
    pick: Option<(f32, u16)>,
    /// Where its × is painted, and the column a click on it starts at.
    close: (f32, u16),
    /// The column its × has on the cell tier.
    close_cell: u16,
}

/// A program's mark on its tab: a shape whose middle is at `middle` where there are pictures,
/// and its letter in `cell` on cells. Any other program's square has its initial cut out of
/// it, and on cells is that letter.
pub(crate) fn tab_icon(
    grid: &mut Grid,
    (icon, color, letter): ProgramMark,
    (middle, cell): (f32, u16),
    y: u16,
    style: Style,
) {
    let across = ICON_SIZE * 2.0;
    let top = y as f32 + (1.0 - ICON_SIZE) / 2.0;
    let bounds = Bounds::cells(middle - across / 2.0, top, across, ICON_SIZE);
    paint_program_mark(grid, bounds, (icon, color, letter), style.bg);
    let shown = Style {
        fg: color,
        painted: true,
        ..style
    };
    let mut buffer = [0; 4];
    let fallback = match letter {
        Some(letter) => &*letter.encode_utf8(&mut buffer),
        None => crate::toolbar::fallback(icon),
    };
    grid.put_str(cell, y, fallback, shown, cell + 1);
}

/// A tab behind the one in front, in a row too short for every tab whole: its mark and what
/// its program is doing at either end of it, and as much of its name between as fits. Its
/// mark and name stand `lead` from its start, where they do while it's in front. Under the
/// pointer its chip is the tab's width. Where its ink starts and ends, for the line beside it.
/// What a tab behind shows of its name cut short to `tab`'s columns, with every name cut
/// short showing no more than `letters`: none where it stands at its marks, its name having
/// no room for `CUT_LETTERS` and a "…".
fn cut_words(
    (tab, lead, letters): (Rect, (f32, f32), Option<usize>),
    face: &Face,
    measure: &dyn cellix_render::Measure,
) -> Option<String> {
    let (x, right) = (f32::from(tab.x), f32::from(tab.right()));
    let (icon, marked) = (face.icon.is_some(), face.state.is_some());
    // As many letters as a name cut short shows at the least.
    let least = least_cut(&face.text).chars().count();
    let named = |text: &str| text == face.text || shown_letters(&face.text, text) + 1 >= least;
    // Cut short, no more letters than every name cut short shows.
    let alike = |text: String| match letters {
        Some(most) if text != face.text && shown_letters(&face.text, &text) > most => {
            cut_to(&face.text, most)
        }
        _ => text,
    };
    let room = if !icon && !marked {
        f32::from(tab.w) - CUT_AIR * 2.0
    } else if measure.in_cells() {
        let first = tab.x + if icon { 3 } else { 1 };
        let last = tab.right().saturating_sub(if marked { 3 } else { 1 });
        f32::from(last.saturating_sub(first))
    } else {
        let from = if icon { x + lead.1 } else { x + CUT_AIR };
        let to = right - CUT_AIR - if marked { CUT_SIDE } else { 0.0 };
        to - from
    };
    let text = alike(elide_name(&face.text, room, measure));
    named(&text).then_some(text)
}

/// Where a tab at its marks has its ink, from the start of what it paints, in cells: the
/// program's mark's ink, to the end of what its program is doing, or of the mark.
fn marks_ink(state: Option<TabMark>, measure: &dyn cellix_render::Measure) -> (f32, f32) {
    let from = mark_ink(measure);
    let to = match state {
        None => square(ICON_SIZE, measure) - mark_ink(measure),
        Some(state) => {
            let at = ICON_SIZE * 2.0 + CUT_AIR - dot_lead(state, measure);
            state_ink(state, at, measure).1
        }
    };
    (from, to)
}

/// Where a tab behind stands: its columns, where its mark and name stand from its start
/// (`cut_lead`), where its room starts and, at its marks beside others, where they start
/// (`even_marks`), and how many letters every name cut short shows.
type CutPlace = (Rect, (f32, f32), (f32, Option<f32>), Option<usize>);

fn cut_tab(
    grid: &mut Grid,
    (tab, lead, (edge, slot), letters): CutPlace,
    face: &Face,
    (style, hovered, (mark, cut_mark)): (Style, bool, (Option<ProgramMark>, ProgramMark)),
    (measure, theme): (&dyn cellix_render::Measure, &Theme),
) -> Option<(f32, f32)> {
    let (x, right) = (f32::from(tab.x), f32::from(tab.right()));
    let font = cellix_render::Font::default();
    let run_on = crate::measures::words_run_on(measure);
    let icon = mark.is_some();
    let marked = face.state.is_some();
    let chip = |grid: &mut Grid, from: f32, wide: f32| {
        let look = (TAB_CHIP_RADIUS, theme.row_hover);
        crate::measures::bar_chip(grid, (from, tab.y, wide), look, measure);
    };
    let Some(text) = cut_words((tab, lead, letters), face, measure) else {
        return Some(marks_alone(
            grid,
            (tab, edge, slot),
            face,
            (style, hovered, cut_mark),
            (measure, theme),
        ));
    };
    // A name alone, as a view's is on cells: as much of it as the stub holds, with half a
    // column of air either side, and under the pointer a chip that's that name and the air
    // around it.
    if !icon && !marked {
        let wide = measure.width(&text, font);
        if hovered {
            chip(grid, x, wide + CUT_AIR * 2.0);
        }
        let (from, cell) = (x + CUT_AIR, tab.x + 1);
        grid.label_at(from, cell, tab.y, &text, style, tab.right(), 100);
        return Some((from, from + wide - run_on));
    }
    // The name, between the mark and the state, where a letter and a "…" have room.
    let from = if icon { x + lead.1 } else { x + CUT_AIR };
    let to = if marked {
        right - CUT_AIR - CUT_SIDE
    } else {
        right - CUT_AIR
    };
    let first = tab.x + if icon { 3 } else { 1 };
    let last = tab.right().saturating_sub(if marked { 3 } else { 1 });
    if hovered {
        chip(grid, x, f32::from(tab.w));
    }
    // Painted, it runs to where its room ends, which isn't on a cell: stopped at the cell
    // before, the "…" lost its last dot.
    let end = if measure.in_cells() {
        last
    } else {
        last.max(to.ceil() as u16)
    };
    grid.label_at(from, first, tab.y, &text, style, end, 100);
    let name_end = from + measure.width(&text, font).min(to - from);
    // Either end of the name.
    let ink = match mark {
        Some(mark) => {
            tab_icon(grid, mark, (x + lead.0, tab.x + 1), tab.y, style);
            x + lead.0 - ICON_SIZE + mark_ink(measure)
        }
        None => from,
    };
    let Some(state) = face.state else {
        return Some((ink, name_end - run_on));
    };
    // On cells, its letter in the column before the last.
    let cell = tab.right().saturating_sub(2);
    if state == TabMark::Working || measure.in_cells() {
        // A spinner is the tab's last ink, as far from its end as its mark is from its start.
        let at = right - CUT_MARK;
        draw_mark_in(grid, ((at, cell), tab.y), state, style, theme);
        return Some((ink, state_ink(state, at, measure).1));
    }
    // A dot follows the name in the room a spinner would have there, in its middle, as on a
    // whole tab, so it doesn't move as the tab comes forward; the column's room the name
    // didn't need is after it. Put at the tab's end, the dot stood 33 px after "pricing page"
    // and 17 px before the next tab, and read as that one's (0.11.0's release check, R1).
    let at = name_end + STATE_AIR;
    draw_mark_in(grid, ((at, cell), tab.y), state, style, theme);
    Some((ink, state_ink(state, at, measure).1))
}

/// A tab behind cut to its mark, its name having no room for three letters: the mark, and
/// what its program is doing beside it, in the tab's middle with the same air either side,
/// and under the pointer a chip that's exactly them and that air. The mark stood at the left
/// of a chip five columns wide, 16 px before it and 47 after (0.11.0's final review, 166).
/// Where tabs side by side are all at their marks, `slot` is where this one's start, set so
/// the air between one's ink and the next one's is the same all along them (`even_marks`).
fn marks_alone(
    grid: &mut Grid,
    (tab, edge, slot): (Rect, f32, Option<f32>),
    face: &Face,
    (style, hovered, mark): (Style, bool, ProgramMark),
    (measure, theme): (&dyn cellix_render::Measure, &Theme),
) -> (f32, f32) {
    let x = f32::from(tab.x);
    if measure.in_cells() {
        // A column before the letter, and the state's a column after it.
        tab_icon(grid, mark, (x + CUT_ICON, tab.x + 1), tab.y, style);
        if let Some(state) = face.state {
            draw_mark_in(grid, ((x + 3.0, tab.x + 3), tab.y), state, style, theme);
        }
        return (x, f32::from(tab.right()));
    }
    let wide = marks_wide(face.state);
    // In the middle of its room, from `edge`: the first tab's starts at the sheet's line.
    let start = slot.unwrap_or(edge + (f32::from(tab.right()) - edge - wide) / 2.0);
    if hovered {
        // Inside its own columns, where a slot set its marks a pixel or two off their middle.
        let chip = wide + MARK_AIR * 2.0;
        let from = (start - MARK_AIR)
            .min(f32::from(tab.right()) - chip)
            .max(f32::from(tab.x));
        let at = (from, tab.y, chip);
        let look = (TAB_CHIP_RADIUS, theme.row_hover);
        crate::measures::bar_chip(grid, at, look, measure);
    }
    tab_icon(grid, mark, (start + ICON_SIZE, tab.x + 1), tab.y, style);
    let ink = start + mark_ink(measure);
    let Some(state) = face.state else {
        return (ink, start + square(ICON_SIZE, measure) - mark_ink(measure));
    };
    let at = start + ICON_SIZE * 2.0 + CUT_AIR - dot_lead(state, measure);
    draw_mark_in(grid, ((at, at.floor() as u16), tab.y), state, style, theme);
    (ink, state_ink(state, at, measure).1)
}

/// The least of a name a tab cut short shows: `CUT_LETTERS` and the "…".
/// A name a number tells apart from another that reads alike: what's before its " (2)", and
/// the number.
fn numbered_name(text: &str) -> Option<(&str, &str)> {
    let (head, number) = text.strip_suffix(')')?.rsplit_once(" (")?;
    let digits = !number.is_empty() && number.chars().all(|c| c.is_ascii_digit());
    (digits && !head.is_empty()).then_some((head, number))
}

/// `letters` of a tab's name and the "…", with its number after them where it has one.
fn cut_to(text: &str, letters: usize) -> String {
    let (head, number) = numbered_name(text).map_or((text, None), |(h, n)| (h, Some(n)));
    let kept: String = head.chars().take(letters).collect();
    match number {
        Some(number) => format!("{}… ({number})", kept.trim_end()),
        None => format!("{}…", kept.trim_end()),
    }
}

/// A tab's name cut with "…" until it fits `room`. One told apart by a number keeps its
/// " (2)" after the "…": cut at its end, two tabs read alike again ("Claude Co…").
pub(crate) fn elide_name(text: &str, room: f32, measure: &dyn cellix_render::Measure) -> String {
    let cut = crate::context::elide(text, room, measure);
    let Some((head, _)) = numbered_name(text).filter(|_| cut != text) else {
        return cut;
    };
    let font = cellix_render::Font::default();
    for letters in (1..head.chars().count()).rev() {
        let tried = cut_to(text, letters);
        if measure.width(&tried, font) <= room {
            return tried;
        }
    }
    cut
}

/// How many letters of `text` its cut form `shown` has, before its "…".
fn shown_letters(text: &str, shown: &str) -> usize {
    if shown == text {
        return text.chars().count();
    }
    shown
        .split('…')
        .next()
        .map_or(0, |kept| kept.chars().count())
}

fn least_cut(text: &str) -> String {
    let letters: String = text.chars().take(CUT_LETTERS).collect();
    format!("{}…", letters.trim_end())
}

/// How wide a tab's mark is painted, with what its program is doing beside it, in cells: a
/// spinner the width of its square, a dot about half of that, from where a ring's ink would
/// start to as far past its own ink.
fn marks_wide(state: Option<TabMark>) -> f32 {
    let state = match state {
        None => 0.0,
        Some(TabMark::Working) => CUT_AIR + MARK_WIDE,
        Some(_) => CUT_AIR + MARK_WIDE * DOT_SHARE,
    };
    ICON_SIZE * 2.0 + state
}

/// How much of a spinner's square a dot's ink and the air either side of it take: the ring's
/// ink starts 1.4 of its 24 parts in, and a dot's is 12 parts across from there.
const DOT_SHARE: f32 = (1.4 + 12.0 + 1.4) / 24.0;

/// How much sooner a dot starts than a spinner would, in cells, so its ink stands where the
/// spinner's ring would begin: a dot is half the ring's width in the same square, and stood
/// 5 px further from the name than a spinner.
fn dot_lead(state: TabMark, measure: &dyn cellix_render::Measure) -> f32 {
    if state == TabMark::Working || measure.in_cells() {
        return 0.0;
    }
    // The ring's ink starts 1.4 of the square's 24 parts in, the dot's 6.
    square(MARK_SIZE, measure) * (6.0 - 1.4) / 24.0
}

/// How wide a mark `size` rows tall is painted, in cells: a square on the terminal's line,
/// whatever the row it stands in.
fn square(size: f32, measure: &dyn cellix_render::Measure) -> f32 {
    size * crate::measures::rows_to_columns(measure) / measure.row_air()
}

/// How far into a program's mark's square its ink starts, in cells: about 2 of its 24.
fn mark_ink(measure: &dyn cellix_render::Measure) -> f32 {
    square(ICON_SIZE, measure) * 2.2 / 24.0
}

/// Where what an agent is doing has its ink, drawn at `at`, in cells: a spinner's ring from
/// 1.4 of its square's 24 parts to as far from its end, a dot from 6.
fn state_ink(state: TabMark, at: f32, measure: &dyn cellix_render::Measure) -> (f32, f32) {
    let side = square(MARK_SIZE, measure);
    let parts = if state == TabMark::Working { 1.4 } else { 6.0 };
    (at + side * parts / 24.0, at + side * (24.0 - parts) / 24.0)
}

/// What an agent is doing, at `x`: turning while it works, a dot when it asks or is done. Its
/// letter on the cell tier is in a column of its own.
pub(crate) fn draw_mark_in(
    grid: &mut Grid,
    (at, y): ((f32, u16), u16),
    mark: TabMark,
    style: Style,
    theme: &Theme,
) {
    let color = mark_colour(mark, theme);
    match mark.want() {
        None => grid.spinner_in(at, y, MARK_SIZE, color, style),
        // The shape of what it wants, where the dot was: a ring round a dot, a question mark,
        // a tick, a cross (#127).
        Some(want) => {
            let (x, cell) = at;
            let style = Style {
                fg: color,
                painted: true,
                ..style
            };
            grid.glyph_in((x, cell), y, (want.mark_icon(), color), want.mark(), style);
            if let Some(cellix_render::Paint::Icon { bounds, .. }) = grid.paint.last_mut() {
                let size = MARK_SIZE;
                // The dot's own square: the mark is no wider than the dot it stands in for.
                *bounds = cellix_render::Bounds::cells(x, y as f32 + (1.0 - size) / 2.0, 2.0, size);
            }
        }
    }
}

/// How tall the accent's line on the tab in front is, in rows: the file tabs' own.
const FRONT_LINE: f32 = 0.06;

const TAB_CHIP_RADIUS: u8 = 22;

/// Text as it's pasted into a program: what Cellix sends an agent holds file text, terminal
/// output and agents' replies, any of which can carry control characters. An escape could end
/// the paste early (`ESC[201~`) and type the rest as keys, a carriage return send the prompt
/// half written, and Ctrl+C stop the agent, so none of them go: line breaks stay as `\n`,
/// tabs stay, and the rest are dropped.
pub fn pasteable(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    text.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

/// A program's end that takes so many bytes and then no more, as one that has stopped reading:
/// each write whole or not at all, as `outbox.rs` does.
#[cfg(test)]
#[derive(Clone, Default)]
pub(crate) struct Budget(Arc<Mutex<Spent>>);

#[cfg(test)]
#[derive(Default)]
struct Spent {
    room: usize,
    got: Vec<u8>,
    refused: usize,
    /// The next Enter that comes alone is refused, whatever room there is.
    no_enter: bool,
    /// The writer it stands in for: a terminal's says the input has ended as it's dropped.
    _before: Option<Box<dyn Write + Send>>,
}

#[cfg(test)]
impl Budget {
    /// What's sent to `session` goes here from now on.
    pub(crate) fn of(session: &mut Session) -> Self {
        let budget = Self::default();
        let before = std::mem::replace(&mut session.writer, Box::new(budget.clone()));
        budget.0.lock().unwrap()._before = Some(before);
        budget
    }

    /// There's room for so many bytes from now on.
    pub(crate) fn room(&self, bytes: usize) {
        self.0.lock().unwrap().room = bytes;
    }

    /// Refuses the next Enter that comes alone, and no more than that one.
    pub(crate) fn refuse_enter(&self) {
        self.0.lock().unwrap().no_enter = true;
    }

    /// What it has got and how many writes it has refused, since this was last asked.
    pub(crate) fn took(&self) -> (String, usize) {
        let mut spent = self.0.lock().unwrap();
        let got = std::mem::take(&mut spent.got);
        let refused = std::mem::take(&mut spent.refused);
        (String::from_utf8(got).unwrap(), refused)
    }
}

#[cfg(test)]
impl Write for Budget {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut spent = self.0.lock().unwrap();
        let refuses = bytes == b"\r" && std::mem::take(&mut spent.no_enter);
        if refuses || bytes.len() > spent.room {
            spent.refused += 1;
            return Err(io::ErrorKind::WouldBlock.into());
        }
        spent.room -= bytes.len();
        spent.got.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    /// The Ports view has an icon of its own, not the browser's globe the pane's toolbar has
    /// for the browser tab (#156).
    #[test]
    fn the_ports_view_has_an_icon_of_its_own() {
        assert_ne!(view_icon(Front::Ports), Icon::Globe);
        assert_eq!(view_icon(Front::Ports), Icon::Ports);
    }

    /// A program that has ended, whose number may be another's by now, and that says whether
    /// it was signalled since.
    #[derive(Debug)]
    struct Ended {
        signalled: std::sync::Arc<std::sync::atomic::AtomicBool>,
        ended: bool,
    }

    impl portable_pty::ChildKiller for Ended {
        fn kill(&mut self) -> std::io::Result<()> {
            // As a program's own handle does once it's reaped: nothing goes out.
            if !self.ended {
                self.signalled
                    .store(true, std::sync::atomic::Ordering::SeqCst);
            }
            Ok(())
        }

        fn clone_killer(&self) -> Box<dyn portable_pty::ChildKiller + Send + Sync> {
            // As portable-pty's does: a signal to the number, whatever has it now.
            Box::new(Self {
                signalled: self.signalled.clone(),
                ended: false,
            })
        }
    }

    impl portable_pty::Child for Ended {
        fn try_wait(&mut self) -> std::io::Result<Option<portable_pty::ExitStatus>> {
            self.ended = true;
            Ok(Some(portable_pty::ExitStatus::with_exit_code(0)))
        }

        fn wait(&mut self) -> std::io::Result<portable_pty::ExitStatus> {
            self.ended = true;
            Ok(portable_pty::ExitStatus::with_exit_code(0))
        }

        fn process_id(&self) -> Option<u32> {
            Some(1)
        }

        // portable-pty asks for it on Windows only; a stand-in has no handle.
        #[cfg(windows)]
        fn as_raw_handle(&self) -> Option<std::os::windows::io::RawHandle> {
            None
        }
    }

    /// A stop of a program Cellix started itself, once it has ended and been reaped, sends
    /// nothing: its number may be another program's by then (noend final review, 4).
    #[test]
    fn a_program_of_cellix_own_is_never_signalled_once_it_ended() {
        let signalled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (done, finished) = std::sync::mpsc::channel();
        let mut owned = super::Owned::watch(
            Box::new(Ended {
                signalled: signalled.clone(),
                ended: false,
            }),
            move |code| {
                let _ = done.send(code);
            },
        );
        assert_eq!(
            finished.recv_timeout(std::time::Duration::from_secs(5)),
            Ok(Some(0))
        );
        owned.kill();
        assert!(
            !signalled.load(std::sync::atomic::Ordering::SeqCst),
            "a program that had ended was signalled by its number"
        );
    }

    use super::*;
    use cellix_components::terminal::{DARK, LIGHT, indexed};

    /// An agent's title, as Claude Code and Codex set it, is its name once the glyph that
    /// says it's busy is off the front: one of them, and the spaces after it, and no more.
    #[test]
    fn an_agents_title_is_its_name_without_its_busy_glyph() {
        assert_eq!(own_name("✳ pricing page").as_deref(), Some("pricing page"));
        assert_eq!(own_name("⠙  og tags").as_deref(), Some("og tags"));
        assert_eq!(own_name("· docs nav ").as_deref(), Some("docs nav"));
        assert_eq!(
            own_name("◐ ✳ both").as_deref(),
            Some("✳ both"),
            "one glyph only"
        );
        assert_eq!(own_name("refunds").as_deref(), Some("refunds"));
        assert_eq!(own_name("✶ ").as_deref(), None, "nothing left is no name");
        assert_eq!(own_name("").as_deref(), None);
    }

    /// A topic or a prompt naming a tab is cut at a word's end, not on a word that leads into
    /// the next nor on a comma; a name that fits is whole. Only a program's name is no name.
    #[test]
    fn a_name_cut_short_ends_on_a_word_that_says_something() {
        assert_eq!(
            short_name("Refund route and its tests"),
            "Refund route and its tests"
        );
        assert_eq!(
            short_name("Fix the login redirect after a password reset"),
            "Fix the login redirect…"
        );
        assert_eq!(
            short_name("Rename every handler, then the routes and docs"),
            "Rename every handler, then…"
        );
        assert_eq!(
            short_name("Supercalifragilisticexpialidocious-and-more-words"),
            "Supercalifragilisticexpialidoci…"
        );
        // Cut on a tab, a name told apart by a number keeps it.
        let cells = cellix_render::CellMeasure;
        assert_eq!(elide_name("Claude Code (2)", 8.0, &cells), "Cla… (2)");
        assert_eq!(elide_name("Claude Code", 8.0, &cells), "Claude…");
        assert_eq!(
            elide_name("Claude Code (2)", 20.0, &cells),
            "Claude Code (2)"
        );
        assert_eq!(shown_letters("Claude Code (2)", "Cla… (2)"), 3);
        assert_eq!(cut_to("Claude Code (12)", 2), "Cl… (12)");
        assert_eq!(
            numbered_name("Notes (draft)"),
            None,
            "words in brackets aren't a number"
        );
        assert!(only_program("Claude Code", "Claude Code"));
        assert!(only_program("claude", "Claude Code"));
        assert!(only_program("Gemini", "Gemini CLI"));
        assert!(!only_program("pricing page", "Claude Code"));
    }

    /// An agent in front of a shell, known by its command or by what Claude Code says of its
    /// process, names the shell's tab as an agent's tab is named: its display name, its own
    /// title when it has one, though not the shell's title, and its mark; two alike are told
    /// apart. Anything else in front is named by its command, and once the agent goes, what it
    /// held goes with it.
    #[test]
    #[cfg(unix)]
    fn an_agent_in_front_of_a_shell_names_its_tab() {
        let dir = tempfile::tempdir().unwrap();
        let argv = ["sh".to_string(), "-c".to_string(), "sleep 5".to_string()];
        let mut shell =
            Session::start("Terminal", &argv, &[], dir.path(), (80, 24), (10, 20)).unwrap();
        assert!(shell.shell);
        let a_while = std::time::Instant::now() - std::time::Duration::from_secs(2);
        let front = |shell: &mut Session, program: &str| {
            shell.running = Some((program.to_string(), a_while));
        };
        front(&mut shell, "vim");
        assert_eq!(shell.label(), "vim");
        assert_eq!(shell.icon(), Icon::Terminal);
        assert!(!shell.numbered());

        front(&mut shell, "codex");
        assert_eq!(shell.agent_in_front(), Some("Codex"));
        assert_eq!(shell.label(), "Codex", "its display name, not its command");
        assert_eq!(shell.icon(), Icon::AgentCodex);
        assert!(shell.numbered(), "told apart from another Codex");
        // The shell's own title, as one that names what it runs, isn't the agent's.
        shell.title = Some("dev@box: codex --full-auto".into());
        assert_eq!(shell.label(), "Codex");
        shell.title = Some("⠙ og tags".into());
        assert_eq!(shell.label(), "og tags", "the agent's own title");
        // What it was first asked, in the conversation it holds.
        shell.title = None;
        shell.hold_conversation("c1");
        shell.asked = Some(("c1".into(), "Add og tags to every page".into()));
        assert_eq!(shell.label(), "Add og tags to every page");
        shell.hold_conversation("c2");
        assert_eq!(
            shell.label(),
            "Codex",
            "a new conversation isn't named by the last"
        );

        // `kiro-cli` typed at the prompt is Kiro CLI's tab, as is its chat's own process.
        for command in ["kiro-cli", "kiro-cli-chat"] {
            front(&mut shell, command);
            assert_eq!(shell.agent_in_front(), Some("Kiro CLI"), "{command}");
            assert_eq!(shell.label(), "Kiro CLI");
            assert_eq!(shell.icon(), Icon::AgentKiro);
        }

        // A process Claude Code says is its own is Claude Code, whatever it runs as.
        front(&mut shell, "node");
        assert_eq!(shell.label(), "node");
        shell.take_registered(Some(crate::transcript::Registered {
            session: "conv-1".into(),
            ..Default::default()
        }));
        assert_eq!(shell.label(), "Claude Code");
        assert_eq!(shell.icon(), Icon::AgentClaude);
        assert_eq!(shell.agent_session.as_deref(), Some("conv-1"));
        shell.topic = Some("Refund route".into());
        assert_eq!(shell.label(), "Refund route");

        // Gone back to its prompt: a Terminal again, holding nothing of the agent's.
        shell.forget_agent();
        shell.running = None;
        assert_eq!(shell.label(), "Terminal");
        assert!(shell.agent_session.is_none() && shell.topic.is_none());
        assert!(shell.registered.is_none() && shell.asked.is_none());
        // What Claude Code wrote of the process that led the shell's front a moment ago, read
        // as it goes, doesn't link the tab to its conversation again.
        shell.take_registered(Some(crate::transcript::Registered {
            session: "conv-1".into(),
            ..Default::default()
        }));
        assert!(
            shell.agent_session.is_none(),
            "nothing in front holds nothing"
        );
        assert_eq!(shell.label(), "Terminal");
    }
    use cellix_input::Mods;
    #[cfg(unix)]
    use cellix_render::UNIT;

    /// Runs something that writes `stream`, and waits for `count` pictures to arrive. Unix
    /// only: ConPTY keeps the graphics protocol from reaching Cellix.
    #[cfg(unix)]
    fn pictures_from(stream: &[u8], count: usize) -> (tempfile::TempDir, Session) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("stream");
        std::fs::write(&file, stream).unwrap();
        let script = format!("cat '{}'; sleep 5", file.display());
        let argv = ["sh".to_string(), "-c".to_string(), script];
        let mut session =
            Session::start("Test", &argv, &[], dir.path(), (80, 24), (10, 20)).unwrap();
        let theme = Theme::named(Some("light"));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while session.pictures.len() < count {
            assert!(
                std::time::Instant::now() < deadline,
                "the pictures never came"
            );
            session.poll(&theme);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        (dir, session)
    }

    /// A one pixel picture, as a program sends it.
    #[cfg(unix)]
    fn pixel(control: &str) -> Vec<u8> {
        format!("\x1b_Ga=T,f=24,s=1,v=1,C=1,q=2,{control};AQID\x1b\\").into_bytes()
    }

    #[test]
    #[cfg(unix)]
    fn a_picture_inside_a_synchronized_update_lands_where_the_update_moved_to() {
        let mut stream = b"\x1b[?2026h\x1b[3;5H".to_vec();
        stream.extend(pixel("i=1"));
        stream.extend(b"\x1b[7;9H");
        stream.extend(pixel("i=2"));
        stream.extend(b"\x1b[?2026l");
        let (_dir, session) = pictures_from(&stream, 2);
        let spots: Vec<_> = session
            .pictures
            .iter()
            .map(|p| (p.line, p.column))
            .collect();
        assert_eq!(spots, [(2, 4), (6, 8)]);
    }

    #[test]
    #[cfg(unix)]
    fn pictures_stand_in_their_cells_and_draw_in_their_layers() {
        let mut stream = b"\x1b[3;5H".to_vec();
        stream.extend(pixel("i=1,z=5,X=5,Y=10"));
        stream.extend(pixel("i=2,z=1"));
        let (_dir, session) = pictures_from(&stream, 2);
        let theme = Theme::named(Some("light"));
        let mut grid = Grid::new(80, 24, theme.text);
        session.draw_pictures(&mut grid, Rect::new(0, 0, 80, 24), &theme);
        let places: Vec<(f32, f32)> = grid
            .paint
            .iter()
            .filter_map(|p| match p {
                Paint::Image { bounds, .. } => Some(bounds),
                _ => None,
            })
            .map(|b| (b.x as f32 / UNIT as f32, b.y as f32 / UNIT as f32))
            .collect();
        assert_eq!(
            places,
            [(4.0, 2.0), (4.5, 2.5)],
            "the lower layer goes first"
        );
    }

    #[test]
    #[cfg(unix)]
    fn taking_one_placement_away_leaves_the_rest() {
        let mut stream = pixel("i=1,p=1");
        stream.extend(pixel("i=1,p=2"));
        stream.extend(pixel("i=2,p=1"));
        stream.extend(b"\x1b_Ga=d,d=i,i=1,p=2,q=2\x1b\\");
        stream.extend(pixel("i=3"));
        let (_dir, session) = pictures_from(&stream, 3);
        let left: Vec<_> = session
            .pictures
            .iter()
            .map(|p| (p.image, p.placement))
            .collect();
        assert_eq!(left, [(1, 1), (2, 1), (3, 0)]);
    }

    /// A session fed by the test, with nothing running.
    fn fed() -> (crate::wake::Feed, Session) {
        let (sender, output) = crate::wake::feed();
        let (_, finished) = mpsc::channel();
        let writer = Box::new(io::sink());
        let channels = (output, finished);
        let session = Session::around("Test", Link::Gone, writer, channels, ((40, 5), (10, 20)));
        (sender, session)
    }

    /// The state route numbers a program's lines so that a window keeps those it holds as they
    /// scroll into history (#115): each line keeps its number, counted exactly after the
    /// history is full and when the program scrolls only part of its screen, and a new epoch
    /// starts where lines can't be followed: a cleared history, a resize, the alternate screen.
    #[test]
    fn a_programs_lines_keep_their_numbers_as_they_scroll_into_history() {
        let theme = Theme::named(Some("dark"));
        let (program, mut session) = fed();
        session.count_lines(true);
        let feed = |session: &mut Session, out: &str| {
            assert!(program.send(out.as_bytes().to_vec()));
            session.poll(&theme);
        };
        let text = |session: &Session, line: u32| session.row(line).map(|row| row.text());
        let start = session.numbering();
        feed(&mut session, "line 1\r\nline 2\r\nline 3\r\n");
        assert_eq!(session.numbering(), start, "nothing scrolled yet");
        assert_eq!(text(&session, start.base).as_deref(), Some("line 1"));

        // Past a full history, a hundred lines at a time as a busy program writes them: the
        // screen's five rows end with the cursor's empty one, so each line after the fourth
        // pushed one into history.
        let mut written = 3;
        for _ in 0..120 {
            let lines: String = (0..100)
                .map(|n| format!("n {}\r\n", written + 1 + n))
                .collect();
            written += 100;
            feed(&mut session, &lines);
        }
        let now = session.numbering();
        assert_eq!(now.epoch, start.epoch, "every line was counted");
        assert_eq!(now.base, start.base + written - 4);
        assert_eq!(
            text(&session, now.base).as_deref(),
            Some(format!("n {}", written - 3).as_str())
        );
        assert_eq!(
            text(&session, now.base - 9000).as_deref(),
            Some(format!("n {}", written - 9003).as_str())
        );
        assert!(session.history() as usize <= 10_000 + COUNT_ROOM);

        // A program that scrolls the rows under a fixed top row moves nothing into history.
        feed(&mut session, "\x1b[2;5r\x1b[5;1Hx\r\ny\r\nz\r\n\x1b[r");
        assert_eq!(session.numbering(), now);
        assert_eq!(
            text(&session, now.base).as_deref(),
            Some(format!("n {}", written - 3).as_str()),
            "the fixed row stays"
        );
        feed(&mut session, "\x1b[5;1H\r\nlast\r\n");
        assert_eq!(session.numbering().base, now.base + 2);
        // "last" was written on the bottom row and moved up one by the line after it.
        assert_eq!(text(&session, now.base + 2 + 3).as_deref(), Some("last"));

        // Lines that can't be followed start a new epoch, numbered from the history's start.
        let epochs = |session: &Session| session.numbering().epoch;
        let before = epochs(&session);
        feed(&mut session, "\x1b[3J");
        assert_eq!(epochs(&session), before + 1, "a cleared history");
        assert_eq!(session.numbering().base, session.history());
        session.resize((30, 5), (10, 20));
        assert_eq!(epochs(&session), before + 2, "a resize");
        feed(&mut session, "\x1b[?1049h");
        assert_eq!(epochs(&session), before + 3, "onto the alternate screen");
        feed(
            &mut session,
            "one\r\ntwo\r\nthree\r\nfour\r\nfive\r\nsix\r\n",
        );
        assert_eq!(epochs(&session), before + 3, "which keeps no history");
        assert_eq!(session.history(), 0);
        feed(&mut session, "\x1b[?1049l");
        assert_eq!(epochs(&session), before + 4, "and off it");
    }

    /// Every flush of the parser is counted: a synchronized update whose time ran out numbers
    /// its lines as one that ended does, and a cleared history starts a new epoch whether its
    /// sequence came split across reads or held in an update, though as many lines follow it
    /// as were there. Only the parser's `advance` was counted, and the clear only looked for
    /// in one read (Codex's batch 2 review, 11).
    #[test]
    fn every_flush_of_the_parser_is_counted_and_a_split_clear_seen() {
        let theme = Theme::named(Some("dark"));
        let later = std::time::Instant::now() + std::time::Duration::from_secs(3600);
        let start = || {
            let (program, mut session) = fed();
            session.count_lines(true);
            (program, session)
        };
        let feed = |program: &crate::wake::Feed, session: &mut Session, out: &str| {
            assert!(program.send(out.as_bytes().to_vec()));
            session.poll(&theme);
        };
        let text = |session: &Session, line: u32| session.row(line).map(|row| row.text());
        let lines = |from: u32, to: u32, word: &str| -> String {
            (from..to).map(|n| format!("{word} {n}\r\n")).collect()
        };

        // An update that ends, and one whose time runs out: the same numbers, the same lines.
        let numbered = |ended: bool| {
            let (program, mut session) = start();
            feed(&program, &mut session, &lines(0, 3, "a"));
            let update = format!("\x1b[?2026h{}", lines(0, 20, "u"));
            feed(&program, &mut session, &update);
            if ended {
                feed(&program, &mut session, "\x1b[?2026l");
            } else {
                assert!(session.end_overdue_update(later), "its time ran out");
            }
            let n = session.numbering();
            let from = n.base.saturating_sub(session.history());
            let shown: Vec<_> = (from..n.base + 4).map(|l| text(&session, l)).collect();
            (n, shown)
        };
        let (ended, timed_out) = (numbered(true), numbered(false));
        assert!(ended.1.iter().all(Option::is_some), "{ended:?}");
        assert_eq!(timed_out, ended);

        // A clear split across reads, with as many lines after it as there were.
        let (program, mut session) = start();
        feed(&program, &mut session, &lines(0, 50, "a"));
        let before = session.numbering();
        feed(&program, &mut session, "b\r\n\x1b[3");
        let history = session.history();
        feed(
            &program,
            &mut session,
            &format!("J{}", lines(0, history + 1, "c")),
        );
        assert!(session.history() >= history);
        assert_ne!(
            session.numbering().epoch,
            before.epoch,
            "split across reads"
        );

        // A clear held in an update, flushed when its time runs out.
        let (program, mut session) = start();
        feed(&program, &mut session, &lines(0, 50, "a"));
        let before = session.numbering();
        let history = session.history();
        let update = format!("\x1b[?2026h\x1b[3J{}", lines(0, history + 5, "c"));
        feed(&program, &mut session, &update);
        assert!(session.end_overdue_update(later));
        assert!(session.history() >= history);
        assert_ne!(session.numbering().epoch, before.epoch, "held in an update");
    }

    /// What the state route sends of a program's screen draws the same, cell for cell, as the
    /// frame route draws the screen itself, after the rows went through the wire's encoding:
    /// colours by number and by RGB, bold, inverse, dim, underlines, strike, a wide char, a
    /// combining mark and a link (#115).
    #[test]
    fn a_programs_rows_as_data_draw_as_its_screen_does() {
        use program::{Colour, flags};
        let theme = Theme::named(Some("dark"));
        let (program, mut session) = fed();
        let output = concat!(
            "\x1b[31mred\x1b[0m \x1b[38;2;10;200;30;1mbold rgb\x1b[0m \x1b[7minv\x1b[0m\r\n",
            "\x1b[2mdim\x1b[0m \x1b[4:3mcurly\x1b[0m \x1b[9mstrike\x1b[0m \u{6f22}\u{5b57} e\u{301}!\r\n",
            "\x1b]8;;https://example.com/\x1b\\link\x1b]8;;\x1b\\ \x1b[48;5;236m panel \x1b[0m end",
        );
        assert!(program.send(output.as_bytes().to_vec()));
        session.poll(&theme);
        let area = Rect::new(0, 0, 40, 5);
        let mut frame = Grid::new(40, 5, Style::default());
        session.draw(&mut frame, area, &theme, false);

        let rows = session.shown_rows();
        let sent = cellix_wire::encode(&rows).unwrap();
        let rows: Vec<program::Row> = cellix_wire::decode(&sent).unwrap();
        let mut state = Grid::new(40, 5, Style::default());
        state.fill(
            area,
            Style {
                bg: theme.sidebar.bg,
                ..terminal::pane_of(&theme)
            },
        );
        let look = terminal::Look {
            theme: &theme,
            ground: theme.sidebar.bg,
            agent: session.drawn_as_agent(),
        };
        terminal::draw_rows(&mut state, area, 40, &rows, &look, |_, _| None, None);
        assert_eq!(state, frame, "{}\n---\n{}", state.text(), frame.text());

        let style_of = |row: usize, text: &str| {
            let span = rows[row].spans.iter().find(|s| s.text.contains(text));
            span.unwrap_or_else(|| panic!("{text} in {:?}", rows[row]))
                .clone()
        };
        assert_eq!(style_of(0, "red").style.fg, Colour::Indexed(1));
        let bold = style_of(0, "bold rgb").style;
        assert_eq!(bold.fg, Colour::Rgb(10, 200, 30));
        assert!(bold.has(flags::BOLD));
        assert!(style_of(0, "inv").style.has(flags::INVERSE));
        assert!(style_of(1, "dim").style.has(flags::DIM));
        assert!(style_of(1, "curly").style.has(flags::UNDERCURL));
        assert!(style_of(1, "strike").style.has(flags::STRIKE));
        let wide = style_of(1, "\u{6f22}");
        assert!(wide.wide);
        assert_eq!(wide.text, "\u{6f22}\u{5b57}");
        let accented = style_of(1, "e!");
        let e = accented.text.chars().position(|c| c == 'e').unwrap() as u16;
        assert_eq!(accented.marks, vec![(e, "\u{301}".to_string())]);
        assert_eq!(
            rows[1].text().trim_end(),
            "dim curly strike \u{6f22}\u{5b57} e\u{301}!"
        );
        let link = style_of(2, "link").style.link;
        assert_eq!(link.as_deref(), Some("https://example.com/"));
        assert_eq!(style_of(2, "panel").style.bg, Colour::Indexed(236));
        assert!(rows[3].spans.is_empty(), "a blank row is sent as nothing");
    }

    /// In an agent's chat a neutral panel the agent painted in its launch colours is drawn in
    /// the theme's, and a wide char is a run of two cells of its own background, so one alone
    /// on such a panel is a panel too, as the frame route drew it before the shared painter.
    /// A single narrow cell of that colour stays a swatch (Codex's batch 1 review, 12).
    #[test]
    fn a_wide_char_alone_on_an_agents_neutral_panel_is_drawn_as_a_panel() {
        let theme = Theme::named(Some("dark"));
        let (program, mut session) = fed();
        assert!(session.drawn_as_agent());
        let pale = "\x1b[31;48;2;230;230;230m";
        let output = format!("a{pale}\u{6f22}\x1b[0mb\r\na{pale}X\x1b[0mb");
        assert!(program.send(output.into_bytes()));
        session.poll(&theme);
        let mut grid = Grid::new(40, 5, Style::default());
        session.draw(&mut grid, Rect::new(0, 0, 40, 5), &theme, false);
        assert_eq!(grid.cell(1, 0).symbol, "\u{6f22}");
        assert_eq!(
            grid.cell(1, 0).style.bg,
            theme.row_hover,
            "the wide char's panel"
        );
        assert_eq!(grid.cell(1, 1).symbol, "X");
        assert_eq!(
            grid.cell(1, 1).style.bg,
            Rgb(230, 230, 230),
            "a swatch stays"
        );

        // A run cut by a pane narrower than the program is a panel at the pane's edge too.
        let (program, mut session) = fed();
        let output = format!("\x1b[1;20H{pale}XY\x1b[0m");
        assert!(program.send(output.into_bytes()));
        session.poll(&theme);
        let mut grid = Grid::new(40, 5, Style::default());
        session.draw(&mut grid, Rect::new(0, 0, 20, 5), &theme, false);
        assert_eq!(grid.cell(19, 0).symbol, "X");
        assert_eq!(
            grid.cell(19, 0).style.bg,
            theme.row_hover,
            "the run's first cell"
        );
    }
    /// A program that begins a synchronized update and never ends it, as one killed halfway
    /// through does: what it wrote is held, which changes nothing on screen, until the
    /// update's time is up. Then it shows, with nothing more coming.
    #[test]
    fn an_update_left_open_shows_once_its_time_is_up() {
        let theme = Theme::named(Some("light"));
        let (program, mut session) = fed();
        assert!(program.send(b"\x1b[?2026hheld back".to_vec()));
        assert!(
            !session.poll(&theme),
            "only held, so the screen is as it was"
        );
        assert!(program.send(b" and more".to_vec()));
        assert!(!session.poll(&theme));
        assert!(!session.rows().concat().contains("held back"));
        let deadline = session.update_deadline().expect("an update is under way");
        assert!(deadline <= std::time::Instant::now() + std::time::Duration::from_millis(150));
        std::thread::sleep(deadline.saturating_duration_since(std::time::Instant::now()));
        assert!(session.poll(&theme), "its time is up: it ends");
        assert!(session.rows().concat().contains("held back and more"));
        assert_eq!(session.update_deadline(), None);
        // One that ends on time shows when it ends, and text outside one shows at once.
        assert!(program.send(b"\x1b[?2026h\r\nnext".to_vec()));
        assert!(!session.poll(&theme));
        assert!(program.send(b" frame\x1b[?2026l".to_vec()));
        assert!(session.poll(&theme));
        assert!(session.rows().concat().contains("next frame"));
        assert!(program.send(b" plain".to_vec()));
        assert!(session.poll(&theme));
    }

    /// A paste far larger than a terminal's buffer into a program that isn't reading, as one
    /// busy or paused: it's queued, and the paste comes back at once, where it waited for the
    /// program and held up every frame and key meanwhile.
    #[test]
    #[cfg(unix)]
    fn a_paste_into_a_program_not_reading_doesnt_wait_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let argv = ["sh".to_string(), "-c".to_string(), "sleep 30".to_string()];
        let mut session =
            Session::start("Test", &argv, &[], dir.path(), (80, 24), (10, 20)).unwrap();
        let started = std::time::Instant::now();
        let pasted = session.paste(&"pasted text\n".repeat(90_000));
        session.key(KeyEvent::plain(Key::Char('x')));
        let took = started.elapsed();
        // The program sleeps for 30 s, so waiting for it would take that long. Two seconds
        // leaves a loaded machine room and still can't be a wait for the program.
        assert!(took < std::time::Duration::from_secs(2), "{took:?}");
        assert_eq!(pasted, Ok(()), "a megabyte is queued");
        session.stop();
    }

    /// A paste goes to a program whole or not at all. With room for the mark that opens it and
    /// a letter, those went and the closing one was refused: the program had the text, and took
    /// what was typed next for more of it.
    #[test]
    fn a_marked_paste_goes_whole_or_not_at_all() {
        let (program, mut session) = fed();
        assert!(program.send(b"\x1b[?2004h".to_vec()));
        session.poll(&Theme::default());
        let budget = Budget::of(&mut session);
        let whole = "\x1b[200~x\x1b[201~";
        for room in 0..whole.len() {
            budget.room(room);
            assert_eq!(session.paste("x"), Err(Unpasted::Unread));
            assert_eq!(budget.took(), (String::new(), 1), "room for {room}");
        }
        budget.room(whole.len());
        assert_eq!(session.paste("x"), Ok(()));
        assert_eq!(budget.took(), (whole.to_string(), 0));
    }

    /// What a program refused is no part of what stands in its box: a path dragged there and a
    /// key, both refused, then "ok" and Enter, and the message waiting for its turn is "ok".
    #[test]
    fn what_a_program_refused_is_in_no_draft_and_no_queued_message() {
        let (_program, mut session) = fed();
        assert!(session.agent());
        session.set_doing(Doing::Working);
        let budget = Budget::of(&mut session);
        assert_eq!(session.typed.draft, 0);
        assert_eq!(session.paste_names("@alpha.txt "), Err(Unpasted::Unread));
        session.key(KeyEvent::plain(Key::Char('z')));
        assert_eq!(budget.took(), (String::new(), 2));
        assert_eq!(session.typed.draft, 0, "nothing stands there");
        budget.room(1 << 10);
        for key in [Key::Char('o'), Key::Char('k')] {
            session.key(KeyEvent::plain(key));
        }
        assert_eq!(session.typed.draft, 2);
        session.key(KeyEvent::plain(Key::Enter));
        assert_eq!(budget.took(), ("ok\r".to_string(), 0));
        assert_eq!(session.queued(), ["ok"]);
        assert_eq!(session.typed.draft, 0);
        assert_eq!(session.paste_names("@alpha.txt "), Ok(()));
        assert_eq!(session.typed.draft, "@alpha.txt ".len());
        session.key(KeyEvent::plain(Key::Enter));
        assert_eq!(session.queued(), ["ok", "@alpha.txt"]);
    }

    /// Enter goes only behind a message's own text: where that was refused, it would send what
    /// the person had begun there. And whoever sent it hears which of the two it was.
    #[test]
    fn a_message_is_entered_only_where_its_text_went() {
        let (_program, mut session) = fed();
        let budget = Budget::of(&mut session);
        // Room for an Enter, and for all but one letter.
        for room in [0, 1, 4] {
            budget.room(room);
            assert_eq!(session.send_line("words"), Err(Unpasted::Unread));
            assert_eq!(budget.took(), (String::new(), 1), "room for {room}");
            assert_eq!(session.deliver("words"), Err(Unpasted::Unread));
            assert_eq!(budget.took(), (String::new(), 1), "room for {room}");
        }
        budget.room(5);
        assert_eq!(session.send_line("words"), Err(Unpasted::Unentered));
        assert_eq!(budget.took(), ("words".to_string(), 1));
        budget.room(5);
        assert_eq!(session.deliver("words"), Ok(()));
        assert_eq!(session.submit(), Err(Unpasted::Unentered));
        assert_eq!(budget.took(), ("words".to_string(), 1));
        budget.room(12);
        assert_eq!(session.send_line("words"), Ok(()));
        assert_eq!(session.deliver("words"), Ok(()));
        assert_eq!(session.submit(), Ok(()));
        assert_eq!(budget.took(), ("words\rwords\r".to_string(), 0));
    }

    #[test]
    fn a_program_is_told_the_real_background() {
        let theme = Theme::named(Some("light"));
        let background = NamedColor::Background as usize;
        assert_eq!(asked_colour(background, &theme), theme.sidebar.bg);
        let foreground = NamedColor::Foreground as usize;
        assert_eq!(asked_colour(foreground, &theme), theme.text.fg);
        assert_eq!(asked_colour(11, &theme), LIGHT[11]);
    }

    #[test]
    fn option_word_keys_follow_the_shell_and_leave_full_screen_apps_alone() {
        #[derive(Clone, Default)]
        struct Written(Arc<Mutex<Vec<u8>>>);
        impl Write for Written {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let (program, mut session) = fed();
        let written = Written::default();
        session.writer = Box::new(written.clone());
        let keys = |session: &mut Session| {
            for key in [Key::Left, Key::Right, Key::Backspace] {
                session.key(KeyEvent {
                    key,
                    mods: Mods {
                        alt: true,
                        ..Mods::default()
                    },
                });
            }
            std::mem::take(&mut *written.0.lock().unwrap())
        };
        let arrows = b"\x1b[1;3D\x1b[1;3C\x1b\x7f";
        let words = b"\x1bb\x1bf\x1b\x7f";
        assert_eq!(keys(&mut session), arrows, "agent");
        session.shell = true;
        assert_eq!(keys(&mut session), words);
        for (sequence, expected) in [(b"\x1b[?1049h", &arrows[..]), (b"\x1b[?1049l", &words[..])] {
            assert!(program.send(sequence.to_vec()));
            session.poll(&Theme::default());
            assert_eq!(keys(&mut session), expected);
        }
    }

    #[test]
    fn keys_become_what_a_terminal_sends() {
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        let plain = |key| KeyEvent::plain(key);
        assert_eq!(key_bytes(plain(Key::Char('é')), false), "é".as_bytes());
        assert_eq!(key_bytes(KeyEvent::ctrl('c'), false), [3]);
        assert_eq!(key_bytes(plain(Key::Up), false), b"\x1b[A");
        assert_eq!(key_bytes(plain(Key::Up), true), b"\x1bOA");
        assert_eq!(key_bytes(plain(Key::Backspace), false), [0x7f]);
        let word = KeyEvent {
            key: Key::Left,
            mods: ctrl,
        };
        assert_eq!(key_bytes(word, false), b"\x1b[1;5D");
        assert_eq!(key_bytes(plain(Key::F(5)), false), b"\x1b[15~");
        assert_eq!(key_bytes(plain(Key::F(1)), false), b"\x1bOP");
    }

    /// The pane opens at its share, the file keeping its 44 columns and the pane its 40.
    /// Dragged, the line goes further: each side keeps 24, where it was held to the widths
    /// the pane opens at and so, in a window of 90 columns, hardly moved.
    #[test]
    fn the_file_beside_the_pane_keeps_its_room() {
        let mut dock = Dock {
            open: true,
            ..Dock::default()
        };
        assert_eq!(dock.width_in(120), 55);
        assert_eq!(
            dock.width_in(86),
            MIN_WIDTH,
            "at its share it has its least"
        );
        assert_eq!(dock.width_in(84), 84 - MIN_MAIN);
        dock.width = Some(200);
        assert_eq!(dock.width_in(120), 120 - DRAGGED_LEAST);
        dock.width = Some(1);
        assert_eq!(dock.width_in(120), DRAGGED_LEAST);
        assert_eq!(dock.width_in(60), 60, "too narrow to share");
        dock.open = false;
        assert_eq!(dock.width_in(120), 0);
    }

    #[test]
    fn the_colour_table_has_its_three_parts() {
        assert_eq!(indexed(1, &DARK), DARK[1]);
        assert_eq!(indexed(16, &DARK), Rgb(0, 0, 0));
        assert_eq!(indexed(231, &DARK), Rgb(255, 255, 255));
        assert_eq!(indexed(232, &DARK), Rgb(8, 8, 8));
    }

    #[test]
    #[cfg(unix)]
    fn restored_agent_panels_follow_both_themes_without_rewriting_the_pty() {
        let dir = tempfile::tempdir().unwrap();
        let script = r"printf '\033[48;2;249;249;249m  status?  \033[0m\r\n\033[48;2;243;243;243;38;2;150;155;171m  Ask Codex  \033[0m\r\n\033[48;5;235;38;5;240m  Claude  \033[0m\r\n\033[48;2;22;33;49m  \033[2mClaude  \033[0m\r\n\033[48;2;190;30;20mDIFF\033[0m'; sleep 5";
        let argv = ["sh".to_string(), "-c".to_string(), script.to_string()];
        let mut session =
            Session::start("Test", &argv, &[], dir.path(), (80, 24), (10, 20)).unwrap();
        let light = Theme::named(Some("light"));
        let dark = Theme::default();
        let area = Rect::new(0, 0, 80, 24);
        let mut grid = Grid::new(80, 24, light.text);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            session.poll(&light);
            session.draw(&mut grid, area, &light, false);
            if grid.row_text(4).contains("DIFF") {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        session.agent_session = Some("restored".to_string());
        for theme in [&light, &dark, &light, &dark] {
            session.draw(&mut grid, area, theme, false);
            let rows = if theme.is_light() { 2..4 } else { 0..2 };
            for y in rows {
                for x in 0..10 {
                    let style = grid.cell(x, y).style;
                    assert_eq!(style.bg, theme.row_hover);
                    if (2..8).contains(&x) {
                        assert!(crate::theme::contrast(style.fg, style.bg) >= 4.5);
                    }
                }
            }
            assert_eq!(grid.cell(0, 4).style.bg, Rgb(190, 30, 20));
        }
        session.shell = true;
        session.agent_session = None;
        session.draw(&mut grid, area, &dark, false);
        assert_eq!(grid.cell(0, 0).style.bg, Rgb(249, 249, 249));
        session.stop();
    }

    #[test]
    #[cfg(unix)]
    fn changing_theme_keeps_agent_truecolour_text_readable() {
        let dir = tempfile::tempdir().unwrap();
        let script = "printf '\\033[38;2;240;240;240mX\\033[48;2;5;5;5mY'; sleep 5";
        let argv = ["sh".to_string(), "-c".to_string(), script.to_string()];
        let mut session =
            Session::start("Test", &argv, &[], dir.path(), (80, 24), (10, 20)).unwrap();
        session.agent_session = Some("example".to_string());
        let dark = Theme::default();
        let area = Rect::new(0, 0, 80, 24);
        let mut grid = Grid::new(80, 24, dark.text);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            session.poll(&dark);
            session.draw(&mut grid, area, &dark, false);
            if grid.row_text(0).contains("XY") {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let original = Rgb(240, 240, 240);
        assert_eq!(grid.cell(0, 0).style.fg, original);
        let light = Theme::named(Some("light"));
        session.draw(&mut grid, area, &light, false);
        let text = grid.cell(0, 0).style;
        assert!(crate::theme::contrast(text.fg, text.bg) >= 4.5);
        assert_eq!(grid.cell(1, 0).style.fg, original);
        session.draw(&mut grid, area, &dark, false);
        assert_eq!(grid.cell(0, 0).style.fg, original);
        session.stop();
    }

    /// A dark terminal has graphite's sixteen colours, as herdr's panes do: what a program
    /// prints in red and blue is drawn in graphite's, and a program that asks is told them.
    #[test]
    #[cfg(unix)]
    fn a_dark_terminal_draws_graphites_sixteen_colours() {
        let dir = tempfile::tempdir().unwrap();
        let script = "printf '\\033[31mred\\033[34mblue\\033[0m'; sleep 5".to_string();
        let argv = ["sh".to_string(), "-c".to_string(), script];
        let mut session =
            Session::start("Test", &argv, &[], dir.path(), (80, 24), (10, 20)).unwrap();
        let theme = Theme::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let grid = loop {
            session.poll(&theme);
            let mut grid = Grid::new(80, 24, theme.text);
            session.draw(&mut grid, Rect::new(0, 0, 80, 24), &theme, false);
            if grid.row_text(0).contains("redblue") {
                break grid;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the program never printed"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert_eq!(grid.cell(0, 0).style.fg, Rgb(0xdc, 0x8c, 0x95), "red");
        assert_eq!(grid.cell(3, 0).style.fg, Rgb(0x96, 0xb2, 0xd7), "blue");
        assert_eq!(asked_colour(2, &theme), Rgb(0xa6, 0xbd, 0x91), "green");
        assert_eq!(asked_colour(15, &theme), Rgb(0xf0, 0xf0, 0xf2), "white");
        session.stop();
    }
}

#[cfg(test)]
mod pixel_mouse_tests {
    use super::{PixelMouse, mouse_report};

    /// The mode is read whole across reads, and the question about it is answered as a
    /// terminal answers one.
    #[test]
    fn a_pixel_mouse_ask_is_known_whole_and_answered() {
        let mut mouse = PixelMouse::default();
        assert_eq!(mouse.feed(b"\x1b[?10"), None);
        assert_eq!(mouse.feed(b"16h"), None);
        assert!(mouse.on, "set across two reads");
        assert_eq!(
            mouse.feed(b"\x1b[?1016$p"),
            Some("\x1b[?1016;1$y".to_string()),
            "set"
        );
        assert_eq!(mouse.feed(b"\x1b[?1016l"), None, "reset and nothing asked");
        assert!(!mouse.on);
        assert_eq!(
            mouse.feed(b"\x1b[?1016$p"),
            Some("\x1b[?1016;2$y".to_string()),
            "reset but known"
        );
    }

    /// A program that asked for pixels gets its mouse in them; one that didn't gets cells.
    #[test]
    fn a_pixel_mouse_is_reported_in_pixels_and_a_cell_mouse_in_cells() {
        let cell = (10_u16, 20_u16);
        let size = (50_u16, 20_u16);
        assert_eq!(
            mouse_report(0, (5, 3), (5.0, 3.0), cell, true, size, true),
            "\x1b[<0;51;61M",
            "the cell's own pixels, 1-based"
        );
        assert_eq!(
            mouse_report(0, (5, 3), (5.0, 3.0), cell, false, size, false),
            "\x1b[<0;6;4m",
            "cells, as before"
        );
    }
}
