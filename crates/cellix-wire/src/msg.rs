//! What the server and a client say to each other: the handshake, a client's input and
//! wishes, and what the server sends back besides frames.
//!
//! Every enum a newer peer may add to ends in a `#[serde(other)] Unknown` arm, and every
//! field added after 1.0 carries `#[serde(default)]`, so a peer of the same major reads what
//! it knows and passes over the rest (see `decode`).

use cellix_render::Rgb;
use serde::{Deserialize, Serialize};

use crate::frames::{BitmapHead, Frame};
use crate::summary::{AboveTab, InboxItem, Summary};

/// Who a client is. Frozen with `Hello`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientKind {
    Terminal,
    Desktop,
    Test,
    #[serde(other)]
    Unknown,
}

/// What a client can take, so a newer server sends nothing an older client can't read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Caps {
    /// A zlib stream across grid frames on remote links, since wire 1.5.
    #[serde(default)]
    pub grid_history: bool,
    /// `Frame::regions` (#80).
    pub regions: bool,
    /// This window can open web pages in its own browser pane.
    #[serde(default)]
    pub browser: bool,
    /// Pictures as `ServerMsg::Bitmap` and paint that names them.
    pub bitmaps: bool,
    /// `ServerMsg::ReadClipboard`, answered with `ClientMsg::ClipboardAnswer`.
    pub clipboard_read: bool,
    /// `Paste::Files` and `Dropped::File`: files' bytes, for a server on another machine.
    pub files: bool,
    /// The newest state version this client reads, 0 for none: it draws its own grid from
    /// the workspace's data instead of taking frames (1.13, `state`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub state: u16,
    /// This window acknowledges a frame only once it's on the screen, so a key it sends was
    /// decided under what that frame showed, and may answer a dialog drawn there (1.27).
    /// Without it, a key answers no dialog but with Escape: its buttons still do.
    #[serde(default, skip_serializing_if = "is_false")]
    pub acks_shown: bool,
    /// This window answers requests from its own Notifications with Allow and Deny, keeping
    /// each button's time itself (`WireCommand::AnswerShown`, #172, 1.43). A server sends a
    /// row's words and offers only to such a window.
    #[serde(default, skip_serializing_if = "is_false")]
    pub list_answers: bool,
    /// This window says whether the person can see it (`ClientMsg::Covered`), and stands
    /// covered until it first says it isn't: what it acknowledges while covered is never taken
    /// as read (#185, 1.44).
    #[serde(default, skip_serializing_if = "is_false")]
    pub covers: bool,
}

fn is_zero(n: &u16) -> bool {
    *n == 0
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// The first thing a client says. Frozen: its shape never changes in any version, so any
/// two Cellixes can say who they are. `Display` and `Caps` inside it may only gain fields
/// with defaults.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub major: u16,
    pub minor: u16,
    /// Cellix's own version, `CARGO_PKG_VERSION`.
    pub version: String,
    pub client: ClientKind,
    /// 32 hex: attach to this server only, never to a replacement.
    pub runtime: Option<String>,
    pub display: Display,
    pub caps: Caps,
}

/// The server's yes. Frozen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Welcome {
    pub major: u16,
    pub minor: u16,
    pub version: String,
    /// The server's identity for its lifetime, as `--desktop-attach` names it.
    pub runtime: String,
    /// The view the server keeps for this client.
    pub view: u32,
    /// The workspace's folder.
    pub folder: String,
}

/// The server's no. Frozen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refused {
    pub reason: RefuseReason,
    pub major: u16,
    pub minor: u16,
    pub version: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RefuseReason {
    /// The client's major is older than the server's.
    TooOld,
    /// The client's major is newer than the server's.
    TooNew,
    /// The client asked for another server's identity.
    WrongRuntime,
    Busy,
    #[serde(other)]
    Unknown,
}

/// How a client's text reaches the person.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tier {
    /// Text cells only.
    #[default]
    Cells,
    /// Kitty's Unicode placeholders.
    Placeholder,
    /// Kitty graphics placed directly.
    Direct,
    /// Desktop drawing the grid itself.
    Desktop,
    #[serde(other)]
    Unknown,
}

/// Whether a client sits on the server's machine. Over a remote link messages over 1 KiB
/// are deflated, and the budget for pictures is smaller.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Link {
    #[default]
    Local,
    Remote,
    #[serde(other)]
    Unknown,
}

/// Keyboard supplied at attach. Only the converted bindings travel, never
/// a client's VS Code files or the path to its home directory. (1.9)
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keyboard {
    pub keybindings: std::collections::HashMap<String, Vec<String>>,
    pub keymap: Option<String>,
    pub vscode_imported: Option<bool>,
    pub vscode_found: bool,
    pub mac: bool,
}

/// A client's display: what the server lays its view out for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Display {
    pub cols: u16,
    pub rows: u16,
    /// The grid's own cell in device pixels, as (column width, row height), after the client
    /// has applied Interface size and Row height; none on the cell tier. The server measures
    /// with `FontMeasure::new(cell.0, cell.1)`, its type row
    /// `(cell.1 as f32 / rows_tall).round()` (`with_type_row`).
    /// Space under the last row (Desktop's spare, a terminal's padding) is the client's own and
    /// isn't sent.
    pub cell: Option<(u16, u16)>,
    /// Device pixels per point (Desktop); 1.0 in a terminal.
    pub scale: f32,
    /// Settings' Interface size, in percent.
    pub interface_size: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor_blink: Option<bool>,
    /// A terminal supplies its own system notification preference on attach (1.10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notify: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyboard: Option<Keyboard>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smooth: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<cellix_render::CodeFont>,
    /// The exact ratio of a row to the terminal's line that the client used for `cell`, not the
    /// nominal Row height setting; 1.0 where rows are the terminal's lines.
    pub rows_tall: f32,
    pub tier: Tier,
    /// Light or dark, as the client's terminal background or Desktop's appearance says.
    pub light: Option<bool>,
    pub background: Option<Rgb>,
    /// Desktop's theme setting: dark, light or auto.
    pub theme: Option<String>,
    pub link: Link,
    /// Lines a wheel notch scrolls.
    pub wheel_lines: u8,
    /// The name of the machine the client runs on, for the other windows' note that the
    /// workspace is open here too (1.25, #108): a label as `machine_label` passes it, never a
    /// path, an account or a socket.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    /// The window, the same through its reconnects, so a window that attaches again
    /// replaces its earlier connection rather than being counted twice (1.25, #108).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<u64>,
}

impl Default for Display {
    fn default() -> Self {
        Self {
            cols: 80,
            rows: 24,
            cell: None,
            scale: 1.0,
            interface_size: 100,
            smooth: None,
            cursor_blink: None,
            notify: None,
            keyboard: None,
            motion: None,
            font: None,
            rows_tall: 1.0,
            tier: Tier::Cells,
            light: None,
            background: None,
            theme: None,
            link: Link::Local,
            wheel_lines: 3,
            machine: None,
            window: None,
        }
    }
}

/// A key, as `cellix_input::Key` has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Key {
    Char(char),
    Enter,
    Tab,
    BackTab,
    Backspace,
    Delete,
    Esc,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    F(u8),
    /// A digit 1 to 9 with Control, as the terminal or window reported it (1.28). A peer
    /// older than that cannot read it, so nothing is sent to one.
    Number(u8),
}

/// Modifiers held. `cmd` is the Mac's Command, which the server takes as Ctrl with a press.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub cmd: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MouseKind {
    Left,
    Middle,
    Right,
    /// A button let go.
    Up,
    Drag,
    /// The pointer moved with no button held.
    Move,
    ScrollUp,
    ScrollDown,
    ScrollLeft,
    ScrollRight,
}

impl Welcome {
    /// Earlier servers read each mouse message as a single event.
    pub fn wheel_steps(&self) -> bool {
        self.minor >= 4
    }
}

fn one_step() -> u8 {
    1
}
fn single_step(steps: &u8) -> bool {
    *steps == 1
}

/// What the person did, as the client saw it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Input {
    Key {
        key: Key,
        mods: Mods,
        repeat: bool,
    },
    /// What the keyboard typed, an input method's commit included: taken as typing, one
    /// character after another, not as a paste.
    Text(String),
    Mouse {
        kind: MouseKind,
        /// Consecutive identical wheel events, up to 64 per message.
        /// Ignored on other mouse events. Since 1.4.
        #[serde(default = "one_step", skip_serializing_if = "single_step")]
        steps: u8,
        /// Columns and rows from the grid's top left, with their fractions.
        x: f32,
        y: f32,
        mods: Mods,
    },
}

/// A picture's bytes and what they are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picture {
    pub mime: String,
    #[serde(with = "serde_bytes")]
    pub bytes: Vec<u8>,
}

/// A file's name and bytes, for a server on another machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileItem {
    pub name: String,
    #[serde(with = "serde_bytes")]
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Paste {
    Text(String),
    Picture(Picture),
    /// Files copied on the client's machine, sent whole to a server elsewhere.
    Files(Vec<FileItem>),
    /// Files copied on the server's own machine, by their paths.
    Paths(Vec<String>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dropped {
    Path(String),
    File(FileItem),
    Text(String),
}

/// Where the terminal client's workspace bar stands against the server's status bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BarPlace {
    /// No bar: one workspace, or Desktop.
    #[default]
    None,
    /// A row of its own under the status bar.
    OwnRow,
    /// In the status bar's row: the server leaves these columns at its left and right.
    SharedRow { left: u16, right: u16 },
}

/// What the terminal client draws around a workspace, which the server leaves room for.
/// Desktop never sends it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chrome {
    pub bar: BarPlace,
    /// The layer above the workspaces, when it's up: the server draws only its foot.
    pub above: Option<AboveTab>,
    /// How many workspaces the client has open.
    pub workspaces: u16,
    /// Every workspace's waiting items, for the bell.
    pub inbox_shared: Vec<InboxItem>,
    /// The Agents layout's left column, drawn by the client, in columns.
    pub agents_column: Option<u16>,
    /// Whether this workspace is the one the client shows.
    pub front: bool,
}

/// Which part of Settings to show.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum SettingsScope {
    Window,
    Workspace,
    Machine,
}

impl SettingsScope {
    pub fn label(self) -> &'static str {
        match self {
            Self::Window => "This window",
            Self::Workspace => "This workspace",
            Self::Machine => "This machine",
        }
    }
}

/// What a client asks of the workspace that isn't input.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireCommand {
    /// Show or hide Compass (Desktop's control).
    ShowCompass(bool),
    /// The person took control of the browser, or handed it back.
    BrowserTaken(bool),
    BrowserAnswer {
        id: u64,
        result: Result<String, String>,
    },
    ElementComment {
        url: String,
        selector: String,
        text: String,
    },
    PageEvidence {
        url: String,
        #[serde(with = "serde_bytes")]
        png: Vec<u8>,
    },
    /// Quit was asked in the client: the server asks what it must and answers in `Summary`.
    RequestQuit,
    /// The answer to Quit's question: keep the sessions running.
    KeepRunning,
    /// The answer to Quit's question: stop the sessions and the server.
    Stop,
    /// This client goes; the workspace stays.
    Detach,
    OpenFile(String),
    /// A word on the status bar.
    Say(String),
    /// Bring forward the tab of this agent, by its name and session id.
    ShowAgent {
        agent: String,
        session: String,
    },
    /// Look at this agent's row, by its session id.
    LookAtAgent(String),
    /// Fold a lead's helpers away under it in the lists, or show them, by its row's id. (1.46)
    FoldAgent(String),
    /// Go to what waits under this key.
    Attend(String),
    /// Let go of what waits under this key.
    Dismiss(String),
    /// Answer the question that waits under this key.
    Answer {
        key: String,
        allow: bool,
    },
    /// Start again every session that stopped with the machine.
    ReviveAll,
    /// Open the project at this folder in Compass.
    OpenProjectCompass(String),
    /// Brief the harness at this revision on these to-dos.
    ScheduleBrief {
        revision: String,
        ids: Vec<String>,
    },
    SetBranch(String),
    /// The pointer left the client's window.
    Unpoint,
    /// A `cellix_input::Command`, by its name. (1.1)
    Run(String),
    /// Quit, as the client's own Quit asks it. (1.1)
    Quit,
    /// The App's Open Workspace. (1.1)
    OpenWorkspace,
    /// The project's harness: set it up, adopt an existing one, or manage it. (1.1)
    SetupProjectHarness,
    AdoptProjectHarness,
    ManageProjectHarness,
    /// Start this agent in the side pane, by its command. (1.1)
    StartAgent(String),
    /// Let go of every finished turn. (1.1)
    ClearFinished,
    /// The App's Close Workspace. (1.1)
    CloseWorkspace,
    /// The App's Keep Keys in File. (1.1)
    KeepKeysInFile,
    /// Open a particular Settings scope, even when Settings is already visible. (1.8)
    OpenSettings(SettingsScope),
    /// A named action resolved by the window. (1.9)
    Shortcut(String),
    /// Another tab in this client changed its keyboard. (1.9)
    Keyboard(Keyboard),
    /// Only preferences Cellix recognizes, converted on the client. (1.9)
    Imported(Option<String>),
    /// The answer to Quit's question: stop what it showed, named by `QuitState::stop`, and
    /// nothing else. The workspace refuses it if what runs isn't that now. (1.34, #107)
    StopShown(String),
    /// Let go of what waits under this key, only while it's the occurrence the window showed
    /// (`InboxItem::occurrence`): a bare `Dismiss` from a window before this does nothing, and
    /// says why (1.34; codex-106's review of 0.39.2, 8).
    DismissShown {
        key: String,
        occurrence: u64,
    },
    /// Clear finished, of these the window showed, by key and occurrence: a bare
    /// `ClearFinished` from a window before this does nothing, and says why (1.34).
    ClearShown(Vec<(String, u64)>),
    /// Allow or Deny pressed on a row of the window's own Notifications (#172, 1.43): taken
    /// only from a window that said `Caps::list_answers`, and answered with
    /// `ServerMsg::ListAnswered` on its connection. `occurrence` and `shown` are as the frame
    /// the person saw drew the row (`InboxItem::shown`); `ms` how long that button had stood
    /// in a presented frame, in front and quiet, when the press was read; `whole` whether the
    /// row as painted showed all the request's words.
    AnswerShown {
        press: u64,
        key: String,
        occurrence: u64,
        allow: bool,
        shown: u64,
        ms: u64,
        whole: bool,
    },
    #[serde(other)]
    Unknown,
}

/// What came of a row's Allow or Deny (#172, 1.43).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ListOutcome {
    Answered,
    /// It isn't the request the row showed now: answered, changed or gone.
    Changed,
    /// Allow, on a row that didn't show all of the request.
    NotWhole,
    /// Pressed before its button had stood long enough to be read.
    TooSoon,
    /// Not an answer this request takes from a list, or from this window.
    Refused,
    #[serde(other)]
    Unknown,
}

/// Client to server.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClientMsg {
    /// The first message on every connection. Frozen.
    Hello(Hello),
    Files(crate::files::Request),
    Input(Input),
    /// The client's display changed: size, cell pixels, interface size, row height, tier, link.
    Resize(Display),
    /// The client's window came to the front, or went behind another.
    Focus(bool),
    /// The client's appearance changed.
    Look {
        light: bool,
        background: Rgb,
    },
    Paste(Paste),
    /// Something dropped on the window at this place, in columns and rows.
    Drop {
        x: f32,
        y: f32,
        items: Vec<Dropped>,
    },
    /// The answer to `ServerMsg::ReadClipboard`: a picture, or none.
    ClipboardAnswer {
        id: u32,
        picture: Option<Picture>,
    },
    /// A kitty OSC 5113 message, from the terminal client only.
    Transfer(String),
    /// The terminal client's bar and layer.
    Chrome(Chrome),
    Command(WireCommand),
    /// A remote Desktop's private profile, outside the agent protocol (1.12).
    Profile(crate::profile::Request),
    /// The remote ports this client forwards to its own machine over its SSH link, sent when
    /// they change and again when it connects: the Ports list shows them and offers to stop
    /// them (1.24).
    Forwards(Vec<Forward>),
    /// The client has applied the frame of this number.
    Ack {
        seq: u64,
    },
    /// The client couldn't apply a frame: the next is to be whole, from a blank grid.
    Redraw,
    /// What a state window wants held of an object (1.13).
    Watch(crate::state::Watch),
    /// Visible figures on this window’s pages (1.107).
    WatchFigures(crate::figures::Watch),
    /// What the person did, to the workspace's data (1.13).
    Act(crate::state::Act),
    /// The state window has applied the batch of this number (1.13).
    Applied {
        seq: u64,
    },
    /// The state window lost its place: a snapshot, please (1.13).
    Resync(crate::state::Resync),
    /// Asks the server to end: writing its state, telling its other clients, and keeping its
    /// sessions running in their hosts or not. Frozen, but for `end_unheld`, which a peer from
    /// before 1.29 doesn't send: keeping sessions, the server stays while any runs that no host
    /// holds, as an ACP agent's conversation, and says which (`ServerMsg::Staying`), unless
    /// it's asked to end those; and for `expect`, left out when there's none, which an older
    /// server passes over.
    Shutdown {
        keep_sessions: bool,
        #[serde(default)]
        end_unheld: bool,
        /// Only while what it would end is still what `cellix server ls` listed under this
        /// token (1.34): else it answers `NotStopped`, changed, and stays (Codex on #107, 11).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expect: Option<String>,
    },
    /// Goes before an input: the dialog placement (`Frame::dialog`) the window had on the
    /// screen as it read the input from the person's system, and for how long it had stood
    /// there, seen, unmoved and uncovered. The server takes an answer that loses work only from
    /// an input that comes after 300 ms of it, by the window's clock, so input queued or held
    /// up on its way is never older than what it answers (1.27).
    Seen {
        dialog: u64,
        ms: u32,
    },
    /// The window is covered (true), as by something of its own over it, behind another tab,
    /// hidden or minimised, or seen again (false), sent as that changes and ahead of any `Ack`
    /// that goes with it. While covered, what its acknowledged frames show has stood for no
    /// time; uncovered, it starts with the next frame it acknowledges. Acks go on as before,
    /// for the frames' flow (#185, 1.44).
    Covered(bool),
    /// Keep a picture or uploaded files for this state window (1.48).
    /// The window alone knows where the resulting paths belong.
    StorePaste {
        number: u64,
        paste: Paste,
    },
    /// A picture paste or drop into a state comment draft (1.70).
    /// StoredPaste returns names suitable for the comment, relative to the project.
    /// For a text drop, no names and no warning means to keep the literal paste.
    AttachPictures {
        number: u64,
        paste: Paste,
    },
    /// A picture pasted on a document's page (1.107): kept in the images folder beside the
    /// document. StoredPaste names it by its path from there.
    StorePagePicture {
        number: u64,
        document: crate::state::ObjectId,
        picture: Picture,
    },
    #[serde(other)]
    Unknown,
}

/// A port on the workspace's machine that a client forwards to its own, and where it listens
/// there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Forward {
    /// The port on the machine the server runs on.
    pub remote: u16,
    /// The port the client listens on, on its own machine.
    pub local: u16,
}

/// The pointer's shape over what's under it, as CSS names them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pointer {
    #[default]
    Default,
    /// A hand, for what a press acts on.
    Pointer,
    Text,
    Grab,
    Grabbing,
    EwResize,
    NsResize,
    #[serde(other)]
    Unknown,
}

impl Pointer {
    /// The name OSC 22 and CSS give it.
    pub fn css(self) -> &'static str {
        match self {
            Self::Default | Self::Unknown => "default",
            Self::Pointer => "pointer",
            Self::Text => "text",
            Self::Grab => "grab",
            Self::Grabbing => "grabbing",
            Self::EwResize => "ew-resize",
            Self::NsResize => "ns-resize",
        }
    }

    /// The shape a CSS name stands for; an unknown name is the arrow.
    pub fn from_css(name: &str) -> Self {
        match name {
            "pointer" => Self::Pointer,
            "text" => Self::Text,
            "grab" => Self::Grab,
            "grabbing" => Self::Grabbing,
            "ew-resize" => Self::EwResize,
            "ns-resize" => Self::NsResize,
            _ => Self::Default,
        }
    }
}

/// Whether a notification waits on the person or is news.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotifyKind {
    NeedsYou,
    News,
    #[serde(other)]
    Unknown,
}

/// Why the server is going. Frozen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ByeReason {
    /// Quit's Stop: the sessions ended and the server with them.
    Stopped,
    /// Asked to step down for a newer Cellix; a new server takes the workspace on.
    Upgrading,
    /// Another server took the folder over.
    Replaced,
    /// Asked to end by `Shutdown`, or by a signal.
    Shutdown,
    #[serde(other)]
    Unknown,
}

/// What the App asks of the terminal client's workspaces, which only it can do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkspaceAsk {
    Open(String),
    /// Bring the folder to the front before starting its survey.
    SetupHarness(String),
    AdoptHarness(String),
    ManageHarness(String),
    /// A folder, a revision and to-dos' ids.
    ScheduleBrief(String, String, Vec<String>),
    /// Open the folder and start this agent in its side pane, by its command.
    OpenAndStart(String, String),
    Next,
    Previous,
    /// Go to the workspace at this folder and open what waits there under this key.
    Attend(String, String),
    /// Let go of what waits at this folder under this key.
    Dismiss(String, String),
    ClearFinished,
    /// Bring up the layer above the workspaces on this tab, or put it away.
    Above(AboveTab),
    #[serde(other)]
    Unknown,
}

/// Where the status bar's items stand, in columns, for the client's bar to meet them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusItems {
    #[serde(default)]
    pub workspaces: Option<(u16, u16)>,
    #[serde(default)]
    pub compass: Option<(u16, u16)>,
    #[serde(default)]
    pub bell: Option<(u16, u16)>,
    /// Where the trailing items start.
    #[serde(default)]
    pub tail: Option<u16>,
    /// All the bar needs with nothing cut.
    #[serde(default)]
    pub full: u16,
}

/// What the terminal client reads of the view the server drew for it, to lay its own chrome
/// around the frame. Sent just before the frame it goes with, and only when it changed. (1.1)
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewFacts {
    /// The editor can take named shortcuts. A program or prompt needs keys.
    #[serde(default)]
    pub shortcut_actions: bool,
    /// Capture even shortcuts normally reserved by the client.
    #[serde(default)]
    pub recording_shortcut: bool,
    /// The range of the frame's paint that is the status bar's.
    #[serde(default)]
    pub status_paint: (u32, u32),
    #[serde(default)]
    pub status_items: StatusItems,
    #[serde(default)]
    pub agents_layout: bool,
    #[serde(default)]
    pub agents_rail: u16,
    #[serde(default)]
    pub rail_width: u16,
    /// The session the Agents layout shows, by id.
    #[serde(default)]
    pub layout_session: Option<String>,
    /// Whether the view has an overlay open (a palette, a menu, a picker).
    #[serde(default)]
    pub overlay_open: bool,
    /// What the view has still settling, by name, as the App reports it.
    #[serde(default)]
    pub settling: Vec<String>,
    /// The client should read kitty OSC 5113 replies while a file transfer is active.
    #[serde(default)]
    pub transfer: bool,
}

/// A display setting changed in the workspace, for the client to act on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DisplayChange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notify: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyboard: Option<Keyboard>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import_vscode: Option<bool>,
    pub smooth: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion: Option<bool>,
    pub rows_tall: Option<f32>,
    pub interface_size: Option<u16>,
    /// A press on Desktop Settings in the workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_settings: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<cellix_render::CodeFont>,
}

/// Server to client.
// A frame is most of what's sent and is moved once, so it isn't boxed.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ServerMsg {
    /// The answer to `Hello`. Frozen.
    Welcome(Welcome),
    Files(crate::files::Reply),
    /// The answer to `Hello` when they can't talk. Frozen.
    Refused(Refused),
    Frame(Frame),
    /// A page requested in this view. Only sent to a browser-capable client.
    Browser {
        url: String,
        driver: Option<String>,
    },
    BrowserAction(crate::browser::Task),
    Profile(crate::profile::Reply),
    /// The person pressed Stop forwarding on this remote port: the client that forwards it
    /// cancels the forward (1.24).
    StopForward(u16),
    /// A picture's header; its bytes follow in a frame of their own.
    Bitmap(BitmapHead),
    /// Pictures the client may let go of: no frame names them any more.
    ForgetBitmaps(Vec<u64>),
    Pointer(Pointer),
    Title(String),
    /// Text for the person's clipboard, OSC 52's job in a terminal.
    Clipboard(String),
    /// Paste from Clipboard: the client answers with a picture, if one was just pressed for.
    ReadClipboard {
        id: u32,
    },
    Notify {
        title: String,
        body: String,
        kind: NotifyKind,
    },
    Summary(Summary),
    /// Kitty OSC 5113 packets, to the terminal client only.
    Transfer(String),
    /// A line for a client that shows no status bar (Desktop's banner).
    Said(String),
    Workspace(WorkspaceAsk),
    Display(DisplayChange),
    /// What the client's chrome reads of its view, just before the frame it goes with. (1.1)
    View(ViewFacts),
    /// The state route is on for this connection: no frames follow (1.13).
    StateStart(crate::state::Start),
    Snapshot(crate::state::Snapshot),
    Delta(crate::state::Delta),
    Reply(crate::state::Reply),
    /// The server isn't going, as `Shutdown` asked (1.34): what it would end changed since it
    /// was listed, or its unsaved edits couldn't be kept on disk. It says so, and stays.
    NotStopped {
        changed: bool,
        why: String,
    },
    /// The server is going. Frozen.
    Bye {
        reason: ByeReason,
    },
    /// The answer to a `Shutdown` keeping sessions, while some can't be kept: the server stays.
    /// What would end, in the person's words, such as "Claude Code's conversation in api", for
    /// the asker to put to them; `end_unheld` asks again, ending those (1.29).
    Staying {
        ending: Vec<String>,
    },
    /// Before its goodbye to a stop of whatever runs (`STOP_WHATEVER`): what it ended, by name,
    /// as it counted them once the person had agreed and before anything ended (1.34). Last but
    /// `Unknown`, so each message before it keeps its place on the wire.
    Ended {
        ended: Vec<String>,
    },
    /// What came of the window's `WireCommand::AnswerShown` numbered `press`, on the
    /// connection that sent it (#172, 1.43).
    ListAnswered {
        press: u64,
        outcome: ListOutcome,
    },
    /// The reply to this connection's StorePaste (1.48) or AttachPictures (1.70).
    StoredPaste {
        number: u64,
        paths: Vec<String>,
        warning: Option<String>,
    },
    #[serde(other)]
    Unknown,
}

fn key(key: Key) -> cellix_input::Key {
    match key {
        Key::Char(c) => cellix_input::Key::Char(c),
        Key::Enter => cellix_input::Key::Enter,
        Key::Tab => cellix_input::Key::Tab,
        Key::BackTab => cellix_input::Key::BackTab,
        Key::Backspace => cellix_input::Key::Backspace,
        Key::Delete => cellix_input::Key::Delete,
        Key::Esc => cellix_input::Key::Esc,
        Key::Left => cellix_input::Key::Left,
        Key::Right => cellix_input::Key::Right,
        Key::Up => cellix_input::Key::Up,
        Key::Down => cellix_input::Key::Down,
        Key::Home => cellix_input::Key::Home,
        Key::End => cellix_input::Key::End,
        Key::PageUp => cellix_input::Key::PageUp,
        Key::PageDown => cellix_input::Key::PageDown,
        Key::F(n) => cellix_input::Key::F(n),
        Key::Number(n) => cellix_input::Key::Number(n),
    }
}

/// Interpret Command the same way before client shortcut lookup and
/// when handling a contextual key on the server.
pub fn key_event(k: Key, mods: Mods) -> cellix_input::KeyEvent {
    let press = cellix_input::KeyEvent {
        key: key(k),
        mods: cellix_input::Mods {
            ctrl: mods.ctrl,
            alt: mods.alt,
            shift: mods.shift,
        },
    };
    if mods.cmd {
        press.with_command()
    } else {
        press
    }
}
