//! The protocol between a Cellix workspace's server and the clients attached to it: a
//! terminal window or a Desktop tab. The server holds the workspace's `App` and draws a grid
//! for each client at its own size; a client sends input and applies frames, each the change
//! from the last grid it was sent, so its grid equals the server's field for field.
//!
//! Messages are MessagePack with named fields, framed as the session hosts frame:
//! `[kind: u8][length: u32 big-endian][payload]`. See `docs/plans/server-client.md` §4.

use std::io::{self, Read, Write};

use serde::Serialize;
use serde::de::DeserializeOwned;

pub mod agent;
pub mod agents_list;
pub mod ask;
/// The first window whose server opens Notifications and Workspaces for it, as Machine (1.107).
pub const LAYER_SINCE: u16 = 107;

pub mod branches;
pub mod browser;
pub mod comments;
pub mod compass;
mod conn;
pub mod consent;
pub mod context;
pub mod explorer;
pub mod figures;
pub mod files;
pub mod folders;
mod frames;
pub mod git;
pub mod grid;
mod history;
pub mod layouts;
pub mod ledger;
pub mod machine;
pub mod map;
mod msg;
pub mod names;
pub mod notebook;
pub mod offer;
pub mod page;
pub mod paper;
pub mod ports;
pub mod preview;
pub mod problems;
pub mod profile;
pub mod remote;
pub mod review;
pub mod settings;
pub mod setup;
pub mod source;
pub mod staging;
pub mod start_page;
pub mod state;
pub mod synctex;
pub mod task;
pub mod timeline;
pub mod turns;
mod writer;

/// The MessagePack value an unknown state change carries.
pub use rmpv;
mod summary;

pub use conn::{Pipe, Receipt, Stream, StreamOptions, Went, armor};
pub use frames::{BitmapEncoding, BitmapHead, CellRun, Frame, GridMeta, PaintEdit, ScrollHint};
pub use history::{Decoder, Encoder};
pub use msg::{
    BarPlace, ByeReason, Caps, Chrome, ClientKind, ClientMsg, Display, DisplayChange, Dropped,
    FileItem, Forward, Hello, Input, Key, Keyboard, Link, ListOutcome, Mods, MouseKind, NotifyKind,
    Paste, Picture, Pointer, RefuseReason, Refused, ServerMsg, SettingsScope, StatusItems, Tier,
    ViewFacts, Welcome, WireCommand, WorkspaceAsk, key_event,
};
pub use summary::{
    AboveTab, AgentRow, Elsewhere, InboxItem, InboxKind, InboxTarget, MayRunOn, MemoryShort,
    QuitResult, QuitState, StatusRoom, Summary, TileState, Urgency, shown,
};
pub use writer::{Room, Shut, Writers};

/// The protocol's major version: a change or removal in anything sent bumps it, and peers of
/// different majors don't talk past the handshake.
pub const MAJOR: u16 = 1;
/// The protocol's minor version: an addition bumps it. 1.34 is claude-desk's #107, and 1.37 and
/// 1.38 claude-panels' (Settings and key bindings in a state window) and claude-gate's, taken
/// apart from this line of work. 1.40 is Give's menu in a state window's Compass, and where the
/// status bar's words end over a server; 1.42 the problems' count in a state window's shell (#153);
/// 1.43 a press on a Settings row checked against the list as its window painted it (#134), and a
/// research paper's figures in a state window's Compass; 1.44 a window that says when it's
/// covered (#185); 1.46 a lead's colour and its helpers' folding in the lists of agents (#250);
/// 1.47 which of what a Stop is shown for may run on after it (#347), and the Machine tab and
/// whether the machine's memory is short (#381). In 1.48 a state window asks for
/// files to be kept without pasting them into the server's view (#264).
/// 1.49 adds Review's diff pages in a state window (#134).
/// 1.50 adds Project setup and Manage harness in a state window (#269).
/// 1.51 adds the changed files and file navigation to Review (#434).
/// 1.52 lets a state window keep a hunk it has shown in full (#134).
/// 1.53 adds a checked Discard question and Undo in each Review window.
/// 1.54 lets the window answer the proposed hunks it has shown.
/// 1.55 pairs each program launch with its action so early typing reaches it.
/// 1.56 binds local plan decisions to a request and its displayed document.
/// 1.57 brings the Ports tab to state windows.
/// 1.58 lets a state window choose where a waiting plan runs.
/// 1.59 walks the language server's problems in the focused file.
/// 1.60 lets a state window ask where a symbol is defined.
/// 1.61 lets a window search and replace in its server's project.
/// 1.62 carries multiple selections per window.
/// 1.63 carries tracked documents and suggestion actions.
/// 1.64 carries the Comments pane and changes to individual threads.
/// 1.65 carries presses on a specific comment revision.
/// 1.66 acknowledges a window's own comment reply or revision.
/// 1.67 binds comment deletion and Undo to one window and one action.
/// 1.68 names the window's agent for single comments, Send and Check My Review.
/// 1.69 adds Validate and Polish for a comment, a reply or the window's listed comments.
/// 1.70 returns project-relative picture names to the state comment draft that requested them.
/// 1.71 sends a window thumbnails for pictures on its comment cards.
/// 1.72 opens one project picture from a comment at reading size.
/// 1.73 lists project pictures for a comment draft on request.
/// 1.74 resolves just the addressed comments listed in this window.
/// 1.75 lets a reviewer keep or dismiss a suggested comment.
/// 1.76 binds a rewrite to both the displayed card and document.
/// 1.77 counts pending suggestions in the Comments pane even when tracking is off.
/// 1.78 creates a linked to-do from a comment after review in one window.
/// 1.79 starts a discussion on a selection or the line under the caret.
/// 1.80 reads a remote document through a server chosen in this window.
/// 1.81 posts just the comment or reply whose card the reviewer pressed.
/// 1.82 identifies a card whose only changes were posting progress.
/// 1.83 shows unsaved comments and lets the person ask whose version to keep.
/// 1.84 preserves a draft's original anchor when the card goes away.
/// 1.85 saves a window's own runner draft and sets agent switches explicitly.
/// 1.86 offers installed reviewers to the window asking for a review.
/// 1.87 creates a worktree from a window-local branch draft.
/// 1.88 links adjacent typed characters for word-at-a-time Undo.
/// 1.89 gives a window the details of each file for its status bar.
/// 1.90 marks diagnostic locations on the lines a window watches.
/// 1.91 searches project files from a window's own Quick Open field.
/// 1.92 lists the programs and roles the side pane can start.
/// 1.93 lets a window choose a project command and answer its own rerun question.
/// 1.94 lets each window list and open the server's recent folders and files.
/// 1.95 follows the workspace's To-dos in the windows that have the list open.
/// 1.96 opens a To-do dialog and saves just the fields the person edited.
/// 1.97 gives linked tasks their Open Discussion menu item.
/// 1.98 gives a task to the agent chosen in the requesting window.
/// 1.99 follows the headings of the document in one window's Outline.
/// 1.100 keeps the To-dos badge current without subscribing to task rows.
/// 1.101 carries the conversation and draft of a watched ACP program.
/// 1.102 adds watched ACP actions for attachments, restart and sign-in.
/// 1.103 carries the exact pending ACP request and an answer to that revision.
/// 1.104 adds inline review of actual ACP writes.
/// 1.105 offers to release a specific ACP prompt waiting for a checkpoint.
/// 1.106 lets an Explorer drop name a file in an agent draft.
/// 1.107 lets a state window watch and act on Source Control and History, and shows it a
/// file an agent opened, brackets by depth and the lines changed since the last commit.
pub const MINOR: u16 = 107;
pub const ATTACH_PICTURES_SINCE: u16 = 70;
pub const STORE_PASTE_SINCE: u16 = 48;
/// A state window may paste files by their paths on the person's own computer: the server
/// fetches them over the terminal before it answers.
pub const FETCH_COPIED_SINCE: u16 = 107;
/// `ClientMsg::StorePagePicture`.
pub const PAGE_PICTURE_SINCE: u16 = 107;
/// The first minor whose window knows a line in the lists of agents that is no agent
/// (`AgentRow::heading`).
pub const LEADS_SINCE: u16 = 46;
/// The minor from which a window tells what a Stop may not reach from what it ends (#347).
pub const MAY_RUN_ON_SINCE: u16 = 47;
/// The first minor whose Desktop answers the page audits (failures, layout, axe).
pub const AUDITS_SINCE: u16 = 36;
/// The first minor whose window reports its forwards and can be told to stop one (Ports).
pub const FORWARDS_SINCE: u16 = 24;
/// The first minor that reads `Key::Number`, a digit pressed with Control (Ctrl+1 to 9 show
/// a tab). A client sends it to no older peer, which could not decode it.
pub const NUMBER_KEYS_SINCE: u16 = 28;
/// The first minor whose server checks a `Shutdown`'s `expect` against what it would end, says
/// `NotStopped` when it stays, and says `Bye` to whoever asked: a stop that names what it may
/// end goes to none older (#107).
pub const STOP_CHECKED_SINCE: u16 = 34;
/// The first minor whose window answers a request from its Notifications, and whose server
/// sends a request's words to it (#172).
pub const LIST_ANSWERS_SINCE: u16 = 43;
/// The first minor whose server reads `ClientMsg::Covered` (#185): a window sends it to no
/// older peer, which would take it for an unknown message anyway.
pub const COVERED_SINCE: u16 = 44;
/// What begins a `Shutdown`'s `expect` when the person agreed to stop whatever runs, where what
/// it would end couldn't be listed: `server stop` with `--yes`, or a yes at its question, of a
/// server with no count. The one-time key `server stop` left in the folder's own cache follows
/// it, which only this machine's CLI, run as the person, can read: never a window or an agent
/// through the workspace's socket. The server answers `ServerMsg::Ended` before its goodbye
/// (1.34; claude-1 on batch 13's Linux check). A token is a hash, never this.
pub const STOP_WHATEVER: &str = "*";
/// Keep the work a single wheel message can request within a Desktop scroll.
pub const MAX_WHEEL_STEPS: u8 = 64;
/// The first line a client writes on the folder's socket, before the binary protocol.
pub const GREETING: &str = "view 1";
/// The longest payload a frame may carry.
pub const MAX_FRAME: u32 = 64 << 20;

/// A frame's kind byte.
pub mod frame {
    /// A MessagePack message.
    pub const MSG: u8 = b'm';
    /// The same, deflated (zlib).
    pub const DEFLATED: u8 = b'z';
    /// Plain length (u32 big-endian), then one sync-flushed chunk of the
    /// connection's zlib stream of grid frames. Since 1.5, by opt-in only. Since 1.13 a
    /// state window's messages, both ways, are the stream on a connection without frames.
    pub const GRID: u8 = b'g';
    /// Raw bytes: a bitmap's, after its `ServerMsg::Bitmap` header.
    pub const BYTES: u8 = b'b';
    /// Messages at least this long are deflated where the link is remote.
    pub const DEFLATE_FROM: usize = 1024;
}

/// A frame as read: a message's payload, inflated, or raw bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Incoming {
    Msg(Vec<u8>),
    Bytes(Vec<u8>),
}

fn invalid(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

/// `msg` as MessagePack with named fields.
/// The most characters a machine's label has.
pub const MACHINE_MOST: usize = 32;

/// `raw` as a machine's label other windows may be shown (#108): one short line of letters,
/// digits, spaces and `-_.'`, as a host's name or an alias is. Anything else, such as a
/// path, `user@host`, a socket's name or several lines, is no label: `None`.
pub fn machine_label(raw: &str) -> Option<String> {
    let label = raw.trim();
    let fits = !label.is_empty()
        && label.chars().count() <= MACHINE_MOST
        && label
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '\''));
    fits.then(|| label.to_string())
}

pub fn encode<T: Serialize>(msg: &T) -> io::Result<Vec<u8>> {
    rmp_serde::to_vec_named(msg).map_err(invalid)
}

/// Reads a value that only says how something is shown: one that can't be read, as from
/// another version or a file gone wrong, is as none, and never costs what it stands in
/// (`#[serde(default, deserialize_with = "cellix_wire::or_default")]`).
pub fn or_default<'de, D, T>(from: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de> + Default,
{
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Read<T> {
        Good(T),
        Other(serde::de::IgnoredAny),
    }
    Ok(match serde::Deserialize::deserialize(from)? {
        Read::Good(value) => value,
        Read::Other(_) => T::default(),
    })
}

/// A message read from `payload`. One a newer peer added, with data this side doesn't know,
/// reads as the enum's `Unknown` arm, which has `#[serde(other)]`: MessagePack carries such a
/// variant as a map of its name to its data, which serde can't pass over, so it's read again
/// as its bare name.
pub fn decode<T: DeserializeOwned>(payload: &[u8]) -> io::Result<T> {
    let error = match rmp_serde::from_slice(payload) {
        Ok(msg) => return Ok(msg),
        Err(error) => error,
    };
    let name = match rmpv::decode::read_value(&mut &payload[..]) {
        Ok(rmpv::Value::Map(entries)) if entries.len() == 1 => match &entries[0].0 {
            rmpv::Value::String(name) => name.as_str().map(str::to_string),
            _ => None,
        },
        _ => None,
    };
    let bare = name.and_then(|name| rmp_serde::to_vec(&name).ok());
    bare.and_then(|bare| rmp_serde::from_slice(&bare).ok())
        .ok_or_else(|| invalid(error))
}

/// Deflates `bytes` (zlib).
pub fn deflate(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut encoder =
        flate2::write::ZlibEncoder::new(Vec::with_capacity(bytes.len() / 2), Default::default());
    encoder.write_all(bytes)?;
    encoder.finish()
}

/// Inflates `bytes`, refusing more than `MAX_FRAME` of what they hold.
pub fn inflate(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(bytes)
        .take(u64::from(MAX_FRAME) + 1)
        .read_to_end(&mut out)?;
    if out.len() > MAX_FRAME as usize {
        return Err(invalid("a deflated frame holds more than a frame may"));
    }
    Ok(out)
}

/// Writes one frame of `kind`, and returns the bytes it took.
pub fn write_frame<W: Write>(w: &mut W, kind: u8, payload: &[u8]) -> io::Result<usize> {
    if payload.len() > MAX_FRAME as usize {
        return Err(invalid("a frame longer than a frame may be"));
    }
    let mut out = Vec::with_capacity(payload.len() + 5);
    out.push(kind);
    out.extend((payload.len() as u32).to_be_bytes());
    out.extend(payload);
    w.write_all(&out)?;
    Ok(out.len())
}

/// Writes `msg` as one frame, deflated if `deflate` and it's long enough to gain, and returns
/// the bytes it took.
pub fn write<W: Write, T: Serialize>(w: &mut W, msg: &T, deflate: bool) -> io::Result<usize> {
    let payload = encode(msg)?;
    if deflate && payload.len() >= frame::DEFLATE_FROM {
        return write_frame(w, frame::DEFLATED, &crate::deflate(&payload)?);
    }
    write_frame(w, frame::MSG, &payload)
}

/// Writes raw bytes as one frame: a bitmap's, after its header.
pub fn write_bytes<W: Write>(w: &mut W, bytes: &[u8]) -> io::Result<usize> {
    write_frame(w, frame::BYTES, bytes)
}

/// Reads the next frame a reader knows, passing over kinds it doesn't by their length.
pub fn read<R: Read>(r: &mut R) -> io::Result<Incoming> {
    read_with(r, None)
}

fn read_with<R: Read>(r: &mut R, mut decoder: Option<&mut Decoder>) -> io::Result<Incoming> {
    loop {
        let mut head = [0; 5];
        r.read_exact(&mut head)?;
        let length = u32::from_be_bytes([head[1], head[2], head[3], head[4]]);
        if length > MAX_FRAME {
            return Err(invalid("a frame longer than a frame may be"));
        }
        let mut payload = vec![0; length as usize];
        r.read_exact(&mut payload)?;
        match head[0] {
            frame::MSG => return Ok(Incoming::Msg(payload)),
            frame::DEFLATED => return Ok(Incoming::Msg(inflate(&payload)?)),
            frame::BYTES => return Ok(Incoming::Bytes(payload)),
            frame::GRID => {
                let reader = (decoder.as_deref_mut())
                    .ok_or_else(|| invalid("a grid stream needs its connection decoder"))?;
                reader.expand(&payload)?;
                if let Some(bytes) = reader.next_ready() {
                    return Ok(Incoming::Msg(bytes));
                }
            }
            _ => continue,
        }
    }
}

/// What travels on a connection: a message, and with some the bytes that follow it in a
/// frame of their own (a bitmap's).
pub trait Message: Serialize + DeserializeOwned + Send + 'static {
    /// The enum's `Unknown` arm: what a message this side can't read stands as.
    fn unknown() -> Self;

    fn is_grid(&self) -> bool {
        false
    }

    /// Bytes that go after this message, in a frame of their own.
    fn trailing(&self) -> Option<&[u8]> {
        None
    }

    /// Whether the bytes frame after this message belongs to it.
    fn wants_bytes(&self) -> bool {
        false
    }

    /// Gives it the bytes that came after it.
    fn attach(&mut self, _bytes: Vec<u8>) {}

    /// Itself, where what it holds is shared and large, as a picture: a writer keeps it so, and
    /// makes its bytes as its turn comes.
    fn later(&self) -> Option<Self> {
        None
    }

    /// The same with the bytes after it deflated, where it says that they are.
    fn packed(&self) -> Option<Self> {
        None
    }

    /// Whether it's said once, so what waits of such is all kept: not what the screen shows,
    /// which is made anew from what is then.
    fn once(&self) -> bool {
        true
    }
}

impl Message for ClientMsg {
    fn unknown() -> Self {
        Self::Unknown
    }

    /// A state window's messages share its connection's stream on a remote link (1.13).
    fn is_grid(&self) -> bool {
        matches!(
            self,
            Self::Watch(_) | Self::Act(_) | Self::Applied { .. } | Self::Resync(_)
        )
    }
}

impl Message for ServerMsg {
    /// Frames share the connection's stream, and on the state route, which has no frames,
    /// the state messages do (1.13).
    fn is_grid(&self) -> bool {
        matches!(
            self,
            Self::Frame(_)
                | Self::StateStart(_)
                | Self::Snapshot(_)
                | Self::Delta(_)
                | Self::Reply(_)
        )
    }
    fn unknown() -> Self {
        Self::Unknown
    }

    fn trailing(&self) -> Option<&[u8]> {
        match self {
            Self::Bitmap(head) => Some(&head.bytes),
            _ => None,
        }
    }

    fn later(&self) -> Option<Self> {
        matches!(self, Self::Bitmap(_)).then(|| self.clone())
    }

    fn packed(&self) -> Option<Self> {
        let Self::Bitmap(head) = self else {
            return None;
        };
        head.packed().map(Self::Bitmap)
    }

    fn once(&self) -> bool {
        !matches!(
            self,
            Self::Frame(_)
                | Self::Bitmap(_)
                | Self::ForgetBitmaps(_)
                | Self::StateStart(_)
                | Self::Snapshot(_)
                | Self::Delta(_)
                | Self::Summary(_)
        )
    }

    fn wants_bytes(&self) -> bool {
        matches!(self, Self::Bitmap(_))
    }

    fn attach(&mut self, bytes: Vec<u8>) {
        if let Self::Bitmap(head) = self {
            head.bytes = std::sync::Arc::new(bytes);
        }
    }
}

/// One end of a connection: a socket, a child's stdio, or a `Pipe`'s end.
pub trait Conn<Out, In> {
    /// Select compression for outgoing messages once the greeting identifies the link.
    fn set_deflate(&mut self, deflate: bool);
    /// The peer can read grid frames, or state messages, that continue a zlib stream.
    fn enable_grid_history(&mut self);
    /// Sends a message, and the bytes that go after it if it has any (a bitmap's).
    fn send(&mut self, msg: &Out) -> io::Result<()>;
    /// Sends raw bytes as a frame of their own.
    fn send_bytes(&mut self, bytes: &[u8]) -> io::Result<()>;
    /// What becomes of the last message sent, and so of all before it: Written only if every one
    /// of them was.
    fn receipt(&self) -> Receipt;
    /// Whether so much waits to be written that nothing is to be made for it that can be made
    /// later. Whoever sends is woken once it isn't.
    fn behind(&self) -> bool {
        false
    }
    /// Whether what's said once and waits here, with `more` bytes of it that wait elsewhere, is
    /// too much to keep for it.
    fn over(&self, _more: usize) -> bool {
        false
    }
    /// The next message that has come, if one has; never waits. A message this side can't
    /// read comes as the enum's `Unknown`.
    fn try_recv(&mut self) -> Option<In>;
    /// Whether the other end has gone and everything it sent has been taken.
    fn closed(&self) -> bool;
    /// Whether the other end has gone, though what it sent may still wait to be taken: for what's
    /// done only while whoever asked is there.
    fn gone(&self) -> bool;
}

/// The server's end of a client's connection.
pub type ServerConn = Box<dyn Conn<ServerMsg, ClientMsg>>;
/// A client's end of its connection to the server.
pub type ClientConn = Box<dyn Conn<ClientMsg, ServerMsg>>;

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../test_env.rs"]
mod test_env;
