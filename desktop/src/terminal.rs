//! A workspace owns a server link or, like a shell, a PTY. Neither accepts
//! messages or input from a previous connection generation.
mod console;
#[cfg(all(test, unix, feature = "cli-smoke"))]
mod files_ssh_tests;
#[cfg(all(test, unix))]
mod lead;
pub(crate) mod links;
mod pictures;
#[cfg(all(test, unix, feature = "cli-smoke"))]
mod pointer_tests;
#[cfg(all(test, unix))]
mod reconnect;
#[cfg(all(test, unix, feature = "cli-smoke"))]
mod restart_tests;
#[cfg(all(test, unix, feature = "cli-smoke"))]
mod start_tests;
mod wire;
use crate::recovery::{Action, Failure, Profile, Recovery, State};
use alacritty_terminal::{
    event::{Event as Signal, EventListener, WindowSize},
    grid::Dimensions,
    grid::Scroll,
    index::{Boundary, Column, Point, Side},
    selection::{Selection, SelectionType},
    term::search::RegexSearch,
    term::{Config, Term, TermMode, cell::Flags, test::TermSize},
    vte::ansi::{Color, NamedColor, Processor, Rgb},
};
use egui::{Color32, Context, Event, Key, Modifiers, PointerButton, Rect, Ui, pos2, vec2};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::{
    io::{Read, Write},
    process::Command,
    sync::mpsc::{self, Receiver, Sender, SyncSender},
    thread,
    time::Duration,
};
use zeroize::Zeroizing;

/// Output messages held between the reader thread and the UI. A pty read is about
/// a kilobyte on macOS, so this is a megabyte or so, never the 64 KiB it was.
const OUTPUT_QUEUE: usize = 1024;
/// How long one frame may spend taking in output before it paints what it has.
const DRAIN_BUDGET: Duration = Duration::from_millis(8);
/// How long what a client writes is still read, and dropped, once its tab is gone: long enough
/// for it to write its way out of a frame and end (#174), not so long that one which never
/// ends keeps a thread reading.
const READ_OUT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 10 });

struct Events(Sender<Signal>);
impl EventListener for Events {
    fn send_event(&self, event: Signal) {
        let _ = self.0.send(event);
    }
}

enum Output {
    Data(Vec<u8>),
    Exit(i32),
}
enum Session {
    Direct(Pty),
    Shared(console::Channel),
}

impl Session {
    fn send(&self, data: Zeroizing<Vec<u8>>) -> bool {
        match self {
            Self::Direct(pty) => pty.input.try_send(data).is_ok(),
            Self::Shared(channel) => channel.send('i', &data).is_ok(),
        }
    }

    fn generation(&self) -> u64 {
        match self {
            Self::Direct(pty) => pty.generation,
            Self::Shared(channel) => channel.generation,
        }
    }

    fn resize(&self, size: PtySize) -> Result<(), String> {
        match self {
            Self::Direct(pty) => pty.master.resize(size).map_err(|e| e.to_string()),
            Self::Shared(channel) => channel.resize(size),
        }
    }
}

struct Pty {
    master: Box<dyn MasterPty + Send>,
    killer: Box<dyn portable_pty::ChildKiller + Send + Sync>,
    output: Receiver<Output>,
    input: SyncSender<Zeroizing<Vec<u8>>>,
    generation: u64,
    ended: bool,
    lease: Option<std::sync::Arc<()>>,
    wake: std::sync::Arc<std::sync::OnceLock<Context>>,
    /// Whether its reader still reads the terminal: until the client ends, or `READ_OUT` after
    /// its tab went.
    #[cfg_attr(not(test), allow(dead_code))]
    reading: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Drop for Pty {
    fn drop(&mut self) {
        if !self.ended {
            let _ = self.killer.kill();
        }
    }
}

impl Pty {
    fn start(
        command: Command,
        generation: u64,
        size: PtySize,
        pixels: bool,
    ) -> Result<Self, String> {
        let mut cmd = CommandBuilder::new(command.get_program());
        cmd.args(command.get_args());
        for (key, value) in command.get_envs() {
            if let Some(value) = value {
                cmd.env(key, value);
            } else {
                cmd.env_remove(key);
            }
        }
        if let Some(dir) = command.get_current_dir() {
            cmd.cwd(dir);
            #[cfg(any(test, feature = "visual"))]
            if cfg!(test) || std::env::args().any(|a| a.starts_with("--visual=")) {
                cmd.env("XDG_CACHE_HOME", dir.join(".cache"));
            }
        }
        for name in [
            "CELLIX_HELD",
            "CELLIX_NAME",
            "CELLIX_AGENT",
            "TMUX",
            "STY",
            "KITTY_WINDOW_ID",
            "TERM_PROGRAM",
            "WEZTERM_PANE",
        ] {
            cmd.env_remove(name);
        }
        // As over the wire (wire_link.rs): a host a test leaves running says which test.
        #[cfg(test)]
        if let Some(name) = std::thread::current().name() {
            cmd.env("CELLIX_TEST_NAME", name);
        }
        cmd.env("CELLIX_DESKTOP_PIXELS", if pixels { "1" } else { "0" });
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        let pty = native_pty_system()
            .openpty(size)
            .map_err(|e| e.to_string())?;
        let mut reader = reader_of(pty.master.as_ref())?;
        let mut writer = pty.master.take_writer().map_err(|e| e.to_string())?;
        let mut child = pty.slave.spawn_command(cmd).map_err(|e| e.to_string())?;
        drop(pty.slave);
        let killer = child.clone_killer();
        let (send, output) = mpsc::sync_channel(OUTPUT_QUEUE);
        let (input, receive) = mpsc::sync_channel::<Zeroizing<Vec<u8>>>(128);
        thread::spawn(move || {
            for data in receive {
                if writer
                    .write_all(&data)
                    .and_then(|_| writer.flush())
                    .is_err()
                {
                    break;
                }
            }
        });
        let wake = std::sync::Arc::new(std::sync::OnceLock::<Context>::new());
        let output_ready = wake.clone();
        let reading = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let still_reading = reading.clone();
        thread::spawn(move || {
            let mut buf = [0; 16384];
            let mut unshown = false;
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if send.send(Output::Data(buf[..n].to_vec())).is_err() {
                            unshown = true;
                            break;
                        }
                        if let Some(ctx) = output_ready.get() {
                            ctx.request_repaint();
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            // Its tab gone, the client is hung up, and may be in the middle of a frame: what it
            // still writes is read and dropped, so it can finish and end rather than wait on a
            // terminal that's full and still open.
            if unshown {
                read_out(&reader, READ_OUT);
            }
            still_reading.store(false, std::sync::atomic::Ordering::SeqCst);
            let status = child.wait().map(|s| s.exit_code() as i32).unwrap_or(-1);
            let _ = send.send(Output::Exit(status));
            if let Some(ctx) = output_ready.get() {
                ctx.request_repaint();
            }
        });
        Ok(Self {
            master: pty.master,
            killer,
            output,
            input,
            generation,
            ended: false,
            lease: None,
            wake,
            reading,
        })
    }
}

/// What reads a terminal's output: its own descriptor of the terminal, so what's left to read
/// once nothing shows it can be waited for with a limit (`read_out`). Closed on exec, as no
/// program the client starts may hold the terminal open.
#[cfg(unix)]
fn reader_of(master: &(dyn MasterPty + Send)) -> Result<std::fs::File, String> {
    use std::os::fd::FromRawFd;
    let fd = master.as_raw_fd().ok_or("the terminal has no descriptor")?;
    // SAFETY: a new descriptor of the terminal, which the File owns and closes.
    let copy = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 0) };
    if copy < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(unsafe { std::fs::File::from_raw_fd(copy) })
}

#[cfg(not(unix))]
fn reader_of(master: &(dyn MasterPty + Send)) -> Result<Box<dyn Read + Send>, String> {
    master.try_clone_reader().map_err(|e| e.to_string())
}

/// Reads what a client still writes once nothing shows it, and drops it, until it closes the
/// terminal or `most` has passed. A client hung up as its tab went could be in the middle of a
/// frame bigger than the terminal holds, and its stop waited on that write for as long as
/// Desktop ran (#174). One that never ends is left after `most`, as before.
#[cfg(unix)]
fn read_out(reader: &std::fs::File, most: Duration) {
    use std::os::fd::AsRawFd;
    let fd = reader.as_raw_fd();
    // A set holds only descriptors below FD_SETSIZE.
    if usize::try_from(fd).map_or(true, |fd| fd >= libc::FD_SETSIZE) {
        return;
    }
    let deadline = std::time::Instant::now() + most;
    let mut buf = [0; 16384];
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return;
        }
        // SAFETY: a set of one open descriptor below FD_SETSIZE, and a timeout, both on the
        // stack for the call.
        let ready = unsafe {
            let mut set: libc::fd_set = std::mem::zeroed();
            libc::FD_ZERO(&mut set);
            libc::FD_SET(fd, &mut set);
            let mut wait = libc::timeval {
                tv_sec: left.as_secs() as libc::time_t,
                tv_usec: left.subsec_micros() as libc::suseconds_t,
            };
            libc::select(
                fd + 1,
                &mut set,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut wait,
            )
        };
        if ready < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return;
        }
        if ready == 0 {
            return;
        }
        match (&*reader).read(&mut buf) {
            Ok(0) => return,
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

#[cfg(not(unix))]
fn read_out<R>(_reader: &R, _most: Duration) {}

fn screen(size: PtySize) -> (Term<Events>, Receiver<Signal>) {
    let (sender, receiver) = mpsc::channel();
    (
        Term::new(
            Config::default(),
            &TermSize::new(size.cols.into(), size.rows.into()),
            Events(sender),
        ),
        receiver,
    )
}

#[derive(serde::Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub(super) enum QuitResult {
    Idle,
    Pending,
    Cancelled,
    Stopped,
    Kept,
}

#[derive(serde::Deserialize, Clone, Copy, Debug)]
pub(super) struct ClientState {
    // Older clients do not advertise the Compass control channel.
    #[serde(default)]
    pub compass: Option<bool>,
    pub can_keep: bool,
    pub has_jobs: bool,
    pub dirty: bool,
    pub quit_result: QuitResult,
    /// How many other windows have the workspace open, as its server says (wire 1.25).
    #[serde(default)]
    pub others: usize,
}

#[derive(Default)]
struct Snapshot {
    state: Option<ClientState>,
    /// What Stop and Quit would end there, by name, and the token naming it, as the last
    /// summary said (wire 1.34, #107).
    stop: Option<(String, Vec<String>)>,
    /// Those of them a Stop may not reach, as that summary said (wire 1.47, #347).
    may_run_on: Vec<cellix_wire::MayRunOn>,
    /// Why its server let the last Stop go, as the last summary said (wire 1.34, #107).
    refused: Option<String>,
    /// Set while memory is short where the workspace runs, as the last summary said (1.49).
    memory_short: Option<cellix_wire::MemoryShort>,
    /// What a test's quit asked of the workspace: keep, and the token of what it may stop.
    #[cfg(test)]
    asked: Option<(bool, Option<String>)>,
    open_settings: bool,
    partial: Vec<u8>,
    items: Vec<crate::alerts::Item>,
    at: Option<std::time::Instant>,
    /// The pointer Cellix asks the terminal for (OSC 22), as Ghostty and kitty show it.
    pointer: PointerAsked,
}

#[derive(Default)]
struct PointerAsked {
    parser: alacritty_terminal::vte::Parser,
    shape: Shape,
}

#[derive(Default)]
struct Shape(Option<egui::CursorIcon>);

impl alacritty_terminal::vte::Perform for Shape {
    fn osc_dispatch(&mut self, fields: &[&[u8]], _: bool) {
        use egui::CursorIcon as C;
        if let [b"22", name, ..] = fields {
            self.0 = Some(match *name {
                b"pointer" => C::PointingHand,
                b"text" => C::Text,
                b"grab" => C::Grab,
                b"grabbing" => C::Grabbing,
                b"ew-resize" | b"col-resize" => C::ResizeHorizontal,
                b"ns-resize" | b"row-resize" => C::ResizeVertical,
                _ => C::Default,
            });
        }
    }
}

/// What a workspace's Summary says Stop and Quit would end there, with its token.
fn stop_of(summary: &cellix_wire::Summary) -> Option<(String, Vec<String>)> {
    let token = summary.quit.stop.clone()?;
    Some((token, summary.quit.ends.clone()))
}

/// The quit state a workspace's Summary carries, as Desktop's quit flow reads it.
fn client_state_of(summary: &cellix_wire::Summary) -> ClientState {
    use cellix_wire::QuitResult as Wire;
    ClientState {
        compass: Some(summary.compass),
        can_keep: summary.quit.can_keep,
        has_jobs: summary.quit.has_jobs,
        dirty: summary.quit.dirty,
        others: summary.others.len(),
        quit_result: match summary.quit.result {
            Wire::Pending => QuitResult::Pending,
            Wire::Cancelled => QuitResult::Cancelled,
            Wire::Stopped => QuitResult::Stopped,
            Wire::Kept => QuitResult::Kept,
            Wire::Idle | Wire::Unknown => QuitResult::Idle,
        },
    }
}

/// Why its server let the last Stop go, nothing stopped, as the close question says it: one
/// line, no control characters, and short. None from a server before 1.34, whose Cancelled is
/// a plain one (#107).
fn refused_of(summary: &cellix_wire::Summary) -> Option<String> {
    let why = summary.quit.refused.as_deref()?;
    Some(
        why.chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(240)
            .collect(),
    )
}

/// What a Go to Tab says where what it opens has gone, as the workspace's own list says it.
const GONE: &str = "That request is gone: it was answered or withdrawn.";
/// Said where Go to Tab on the Machine page could only open the workspace.
const UNSEEN: &str = "Its tab couldn't be brought forward from here.";

/// Whether a kind needs the person, by the rule the workspace's own bar and bell go by, not by
/// what an older Cellix's report says of it (#287).
fn needs_you(kind: &str) -> bool {
    cellix_components::want::Want::of_kind(kind).needs_you()
}

/// A Summary's waiting items as Desktop's alerts: no more than a hundred, requests before news
/// (`want::listed`), titles without control characters and cut at 160, ids that stand for the
/// item's key and never show it.
fn alerts_of(summary: &cellix_wire::Summary) -> Vec<crate::alerts::Item> {
    use cellix_wire::InboxKind as Kind;
    use std::hash::{Hash, Hasher};
    let needs = |item: &cellix_wire::InboxItem| needs_you(&format!("{:?}", item.kind));
    cellix_components::want::listed(&summary.inbox, needs)
        .into_iter()
        .map(|item| {
            let mut id = std::collections::hash_map::DefaultHasher::new();
            item.key.hash(&mut id);
            crate::alerts::Item {
                announce: summary
                    .announce
                    .as_ref()
                    .map(|keys| keys.contains(&item.key)),
                id: format!("{:016x}", id.finish()),
                title: item
                    .title
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(160)
                    .collect(),
                needs: needs_you(&format!("{:?}", item.kind)),
                kind: format!("{:?}", item.kind),
                age: item.ago_ms / 1000,
                key: Some(item.key.clone()),
                occurrence: item.occurrence,
                detail: (cellix_wire::InboxItem::is_note(&item.key) && !item.detail.is_empty())
                    .then(|| item.detail.chars().filter(|c| !c.is_control()))
                    .map(|words| words.take(200).collect()),
                unknown_tab: matches!(&item.target,
                    cellix_wire::InboxTarget::Session(name) if name.is_empty()),
                // An ask's detail is the agent's name (`square_asks`, `note_agent`), a plan's
                // its author's before its file's (`note_plan`); others' say something else.
                who: matches!(item.kind, Kind::Permission | Kind::Plan | Kind::Question)
                    .then(|| item.detail.split(" · ").next().unwrap_or_default())
                    .map(|name| name.chars().filter(|c| !c.is_control()).take(40))
                    .map(|name| name.collect::<String>())
                    .filter(|name| !name.trim().is_empty()),
            }
        })
        .collect()
}

impl Snapshot {
    // Limit both the number of items and the wire size. Preserve partial
    // reports across PTY reads, but never across a reconnect.
    fn receive(&mut self, data: &[u8]) {
        let PointerAsked { parser, shape } = &mut self.pointer;
        parser.advance(shape, data);
        const PREFIX: &[u8] = b"\x1b]777;cellix;1;";
        for &byte in data {
            if self.partial.len() < PREFIX.len() {
                if byte == PREFIX[self.partial.len()] {
                    self.partial.push(byte);
                } else {
                    self.partial.clear();
                    if byte == 27 {
                        self.partial.push(byte);
                    }
                }
            } else if self.partial.last() == Some(&27) {
                self.partial.pop();
                if byte == b'\\'
                    && let Some(data) = self.partial[PREFIX.len()..].strip_prefix(b"state;")
                    && let Ok(state) = serde_json::from_slice(data)
                {
                    self.state = Some(state);
                } else if byte == b'\\' && &self.partial[PREFIX.len()..] == b"settings" {
                    self.open_settings = true;
                } else if byte == b'\\'
                    && let Some(data) = self.partial[PREFIX.len()..].strip_prefix(b"inbox;")
                    && let Ok(mut items) = serde_json::from_slice::<Vec<crate::alerts::Item>>(data)
                    && items.len() <= 100
                    && items.iter().all(|i| {
                        i.id.len() == 16
                            && i.id.bytes().all(|c| c.is_ascii_hexdigit())
                            && i.kind.len() < 32
                            && i.title.chars().count() <= 160
                            && !i.title.chars().any(char::is_control)
                    })
                {
                    for item in &mut items {
                        item.needs = needs_you(&item.kind);
                    }
                    self.items = items;
                    self.at = Some(std::time::Instant::now());
                }
                self.partial.clear();
                if byte == b']' {
                    self.partial.extend_from_slice(&PREFIX[..2]);
                }
            } else if self.partial.len() < 96 * 1024 {
                self.partial.push(byte);
            } else {
                self.partial.clear();
            }
        }
    }
}

// Vitrine can echo the last line from an older console session. Never
// interpret that text as login success. Shell integration explicitly marks
// prompt start and end. Disarm on typed input, command execution or a newline.
#[derive(Default)]
struct ConsolePrompt {
    parser: alacritty_terminal::vte::Parser,
    prompt: Prompt,
    banner: usize,
    scanned: usize,
}

#[derive(Default)]
enum Prompt {
    #[default]
    Waiting,
    Drawing(bool),
    Ready,
}

impl alacritty_terminal::vte::Perform for Prompt {
    fn osc_dispatch(&mut self, fields: &[&[u8]], _: bool) {
        if let [protocol @ (b"133" | b"633"), marker, ..] = fields {
            let vscode = *protocol == b"633";
            *self = match *marker {
                b"A" => Self::Drawing(vscode),
                b"B" if matches!(self, Self::Drawing(kind) if *kind == vscode) => Self::Ready,
                _ => Self::Waiting,
            }
        }
    }

    fn print(&mut self, _: char) {
        if matches!(self, Self::Ready) {
            *self = Self::Waiting;
        }
    }

    fn execute(&mut self, byte: u8) {
        if matches!(byte, b'\r' | b'\n') && matches!(self, Self::Ready) {
            *self = Self::Waiting;
        }
    }
}

impl ConsolePrompt {
    // Drop Vitrine 0.4.3's standard connection hints once complete. Other
    // versions, errors and guest output must remain visible, even on a split read.
    fn observe(&mut self, bytes: &[u8]) -> Option<usize> {
        self.parser.advance(&mut self.prompt, bytes);
        const END: &[u8] = b"as in its Settings \xe2\x80\xba Users), not the full name.";
        for (i, &c) in bytes.iter().enumerate() {
            if self.scanned >= 4096 {
                break;
            }
            self.scanned += 1;
            if c == END[self.banner] {
                self.banner += 1;
                if self.banner == END.len() {
                    self.scanned = 4096;
                    return Some(i + 1);
                }
            } else {
                self.banner = usize::from(c == END[0]);
            }
        }
        None
    }
}

pub struct Terminal {
    /// Which this is, of all opened since Desktop started: a bookmark closed and opened again
    /// is another, which what was asked of this one never reaches.
    instance: u64,
    graphics: crate::graphics::Graphics,
    pixels: bool,
    inbox: Snapshot,
    fresh: bool,
    recovery: Recovery,
    console: ConsolePrompt,
    link: console::Console,
    /// A launch that needs the console while this Desktop's last connection to it is still on
    /// its way out (`Console::letting_go`).
    held_back: Option<(u64, Command)>,
    login: Option<crate::credentials::ConsoleLogin>,
    console_starting: bool,
    closing_compass: Option<(std::time::Instant, u8)>,
    opening_compass: Option<std::time::Instant>,
    session: Option<Session>,
    screen: Term<Events>,
    events: Receiver<Signal>,
    parser: Processor,
    size: PtySize,
    focus: bool,
    light: bool,
    warning: Option<String>,
    /// A Go to Tab from Desktop's Notifications, by the key of what it opens, held for the
    /// workspace to be back, with when it was pressed (`go_to_tab`).
    going: Option<(String, std::time::Instant)>,
    /// The session Go to Tab on the Machine page asked for, till the workspace is live.
    looking: Option<(String, std::time::Instant)>,
    /// Said once per connection why this machine's console can't carry pages (#179).
    told_pages: bool,
    /// What Restart Workspace Server came to, on the workspace's banner.
    pub(super) restart: Option<Restart>,
    offered: Option<String>,
    requested_copy: Option<std::time::Instant>,
    wheel: f32,
    find: Option<String>,
    found: bool,
    client: bool,
    /// Cellix runs on this computer, so a file copied here is at its path there too.
    local: bool,
    /// Pictures pasted into Cellix, as paste events (OSC 5522).
    paste_events: pictures::PasteEvents,
    sent_theme: Option<bool>,
    // Something came back on this connection since it was (re)started, so
    // the screen is its own and not the last one's.
    heard: bool,
    pub(super) exited_cleanly: bool,
    /// Reopened as Desktop started, from a Keep Running quit, and not settled yet: if its
    /// session ended meanwhile, Desktop opens the folder again rather than ask.
    pub(super) reopened: bool,
    /// The workspace drawn by Desktop itself, over the protocol, where the connection speaks
    /// it (`Recovery::wire`).
    appearance: Option<(cellix_desktop::Appearance, cellix_desktop::Theme)>,
    keyboard: cellix_wire::Keyboard,
    shell_area: Option<egui::Vec2>,
    shell_zoom: u16,
    view: Option<crate::cellix_view::CellixView>,
    /// The server said it was stepping down for another: when its link ends, the view
    /// follows the folder to the new server.
    handed_on: bool,
    /// In a plain shell, the link under the pointer while Ctrl or Cmd is held: its row and
    /// columns, end excluded, for the hand and the underline.
    link_hover: Option<(links::Link, i32, usize, usize)>,
    /// What Ctrl+click or Cmd+click in a plain shell asked to open, for the workspace.
    opened: Option<links::Link>,
    direct_console: bool,
    stream_channel: Option<console::StreamChannel>,
}

impl Terminal {
    #[cfg(any(test, feature = "visual"))]
    pub fn new(profile: Profile, identity: Option<String>) -> Self {
        Self::workspace(profile, identity, true)
    }

    #[cfg(any(test, feature = "visual"))]
    pub(super) fn workspace(profile: Profile, identity: Option<String>, direct: bool) -> Self {
        Self::configured(profile, identity, direct, None)
    }

    pub(super) fn configured(
        profile: Profile,
        identity: Option<String>,
        direct: bool,
        library: Option<&crate::Library>,
    ) -> Self {
        if !cfg!(unix) || !direct || !profile.speaks_wire() {
            let mut term = Self::with_pixels(profile, identity, cfg!(unix));
            term.direct_console = cfg!(unix) && direct;
            if let Some(library) = library {
                term.configure(library);
            }
            return term;
        }
        let mut this = Self::pending(profile, identity, true);
        this.prepare_view();
        if let Some(library) = library {
            this.configure(library);
        }
        let action = this.recovery.connect();
        this.act(action);
        this
    }

    pub(super) fn alongside(&self, profile: Profile, identity: Option<String>) -> Self {
        self.alongside_with_setting(profile, identity, self.direct_console)
    }
    pub(super) fn alongside_with_setting(
        &self,
        profile: Profile,
        identity: Option<String>,
        direct: bool,
    ) -> Self {
        let mut this = Self::pending(profile, identity, cfg!(unix));
        this.link = self.link.clone();
        this.direct_console = cfg!(unix) && direct;
        this.recovery.sharing = this.link.active();
        let action = this.recovery.connect();
        this.act(action);
        this
    }

    fn prepare_view(&mut self) {
        let theme = match &self.recovery.profile {
            Profile::Local { theme, .. } | Profile::Ssh { theme, .. } => Some(theme.clone()),
            _ => None,
        };
        let mut view = crate::cellix_view::CellixView::new(theme, !self.local);
        view.set_keyboard(&self.keyboard);
        self.view = Some(view);
        self.recovery.wire = true;
    }

    pub(super) fn with_pixels(
        profile: Profile,
        identity: Option<String>,
        use_pixels: bool,
    ) -> Self {
        let mut this = Self::pending(profile, identity, use_pixels);
        let action = this.recovery.connect();
        this.act(action);
        this
    }

    fn pending(profile: Profile, identity: Option<String>, use_pixels: bool) -> Self {
        let size = PtySize {
            rows: 32,
            cols: 100,
            pixel_width: 900,
            pixel_height: 640,
        };
        let (screen, events) = screen(size);
        let client = matches!(
            profile,
            Profile::Ssh { .. }
                | Profile::Local { .. }
                | Profile::Vitrine { .. }
                | Profile::RemoteCommand { .. }
        );
        let local = matches!(profile, Profile::Local { .. });
        let recovery = Recovery::new(profile, identity);
        let view = None;
        static OPENED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self {
            instance: OPENED.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            pixels: client && use_pixels,
            graphics: Default::default(),
            inbox: Snapshot::default(),
            fresh: false,
            recovery,
            console: Default::default(),
            link: Default::default(),
            held_back: None,
            login: None,
            console_starting: false,
            closing_compass: None,
            opening_compass: None,
            screen,
            events,
            size,
            parser: Processor::new(),
            session: None,
            focus: true,
            light: false,
            warning: None,
            going: None,
            looking: None,
            told_pages: false,
            restart: None,
            offered: None,
            requested_copy: None,
            wheel: 0.,
            find: None,
            found: true,
            client,
            local,
            paste_events: Default::default(),
            sent_theme: None,
            heard: false,
            exited_cleanly: false,
            reopened: false,
            handed_on: false,
            link_hover: None,
            opened: None,
            direct_console: false,
            stream_channel: None,
            appearance: None,
            keyboard: Default::default(),
            shell_area: None,
            shell_zoom: 100,
            view,
        }
    }

    /// Starts a connection drawn over the protocol: the command's stdin and stdout are the
    /// link, and its first words are `Hello`.
    fn launch_view(&mut self, generation: u64, command: std::process::Command) {
        let Some(view) = &mut self.view else {
            return;
        };
        self.session = None;
        self.exited_cleanly = false;
        self.fresh = false;
        self.warning = None;
        self.offered = None;
        self.requested_copy = None;
        self.paste_events.pressed = None;
        self.inbox.state = None;
        self.inbox.stop = None;
        self.inbox.memory_short = None;
        self.inbox.pointer = Default::default();
        #[cfg(target_os = "macos")]
        let command = if matches!(self.recovery.profile, Profile::Ssh { .. })
            && command.get_program() == "ssh"
        {
            let mut command = command;
            view.browser.attach_ssh(&mut command);
            command
        } else {
            command
        };
        let link =
            crate::wire_link::Link::spawn(command, generation, view.options(false), view.waker());
        match link {
            Ok(link) => view.connect(link, self.recovery.identity()),
            Err(e) => {
                self.warning = Some(format!("Could not start Cellix · {e}"));
                let a = self.recovery.exited(generation, Failure::Ended);
                self.act(a);
            }
        }
    }

    /// Acts on what the server of a connection drawn over the protocol said.
    fn hear(&mut self, ctx: &Context, generation: u64, heard: crate::cellix_view::Heard) {
        use crate::cellix_view::Heard;
        let action = match heard {
            Heard::Welcomed(welcome) if welcome.major != cellix_wire::MAJOR => {
                self.recovery.refused(generation, false)
            }
            Heard::Welcomed(welcome) => {
                self.console_starting = false;
                let a = self
                    .recovery
                    .welcomed(generation, &welcome.runtime, &welcome.folder);
                self.fresh = self.recovery.input_enabled();
                a
            }
            Heard::Refused(refused) => self.recovery.refused(
                generation,
                refused.reason == cellix_wire::RefuseReason::WrongRuntime,
            ),
            Heard::Ended { status, .. }
                if status == crate::bootstrap::NEEDS_TERMINAL
                    && self
                        .view
                        .as_ref()
                        .is_some_and(|view| view.welcome().is_none()) =>
            {
                let action = self.recovery.terminal_fallback(generation);
                if action.is_some() {
                    self.view = None;
                }
                action
            }
            Heard::Ended { status, stderr } => {
                let status = if let Some(channel) = &self.stream_channel {
                    let code = channel.status.unwrap_or(-1);
                    let failure = self.recovery.received(generation, &channel.startup);
                    self.release_channel();
                    if failure.is_some() {
                        return;
                    }
                    if !self.recovery.input_enabled() && code == 1 {
                        self.recovery.exited(generation, Failure::Startup);
                        return;
                    }
                    code
                } else {
                    status
                };
                if std::mem::take(&mut self.handed_on)
                    && status == 0
                    && let Some(follow) = self.recovery.follow_restart(generation)
                {
                    self.act(Some(follow));
                    return;
                }
                if self.reopened
                    && let Some(open) = self
                        .recovery
                        .restore_expired_ssh(generation, status, &stderr)
                {
                    self.reopened = false;
                    self.act(Some(open));
                    return;
                }
                // What the bridge or the install script said on the way is read as a
                // terminal's handshake would be: a failure's word, an SSH diagnostic.
                let said = self.recovery.received(generation, stderr.as_bytes());
                self.act(said);
                self.exited_cleanly = status == 0;
                self.recovery.terminated(generation, status)
            }
            // The view couldn't read its server's state: the same server again, on frames.
            Heard::FramesOnly => self.recovery.reattach(generation),
            Heard::Bye(reason) => {
                self.handed_on = matches!(
                    reason,
                    cellix_wire::ByeReason::Upgrading | cellix_wire::ByeReason::Replaced
                );
                None
            }
            Heard::Clipboard(text) => {
                // The server sends a copy only for a press in this view.
                if self.recovery.input_enabled() && text.len() <= 1024 * 1024 {
                    ctx.copy_text(text);
                }
                None
            }
            Heard::CommentPicture(number) => {
                if !ctx.input(|i| i.focused) {
                    self.paste_events.pressed = None;
                }
                let picture = self.read_pressed_picture();
                if let Some(view) = &mut self.view {
                    view.comment_clipboard(number, picture);
                }
                None
            }
            Heard::ReadClipboard(id) => {
                if !ctx.input(|i| i.focused) {
                    self.paste_events.pressed = None;
                }
                self.answer_clipboard(id);
                None
            }
            Heard::Notify { .. } => None,
            Heard::Said(said) => {
                self.warning = Some(said);
                None
            }
        };
        self.act(action);
    }

    /// A signed-in console with the grid protocol can open a known folder
    /// directly. Do not start a second editor via --desktop to learn a token:
    /// the first Welcome identifies the server that actually owns the files.
    fn guest_args(&self, direct: bool) -> Option<Vec<String>> {
        let Profile::Vitrine {
            picker: false,
            theme,
            directory,
            ..
        } = &self.recovery.profile
        else {
            return None;
        };
        if !self.direct_console || !direct {
            return None;
        }
        let mut args = vec!["attach", "--stdio", "--armor"];
        if let Some(id) = self.identity() {
            args.extend(["--runtime", id]);
        }
        args.extend(["--theme", theme, directory]);
        Some(args.into_iter().map(str::to_owned).collect())
    }

    fn open_guest_view(&mut self, channel: console::Channel) {
        let Profile::Vitrine { theme, machine, .. } = &self.recovery.profile else {
            unreachable!()
        };
        let machine = machine.clone();
        self.recovery.wire = true;
        self.inbox.state = None;
        self.inbox.stop = None;
        self.inbox.memory_short = None;
        self.inbox.pointer = Default::default();
        self.fresh = false;
        self.paste_events.pressed = None;
        let mut view = crate::cellix_view::CellixView::new(Some(theme.clone()), true);
        if let Some((settings, theme)) = &self.appearance {
            view.configure(settings, *theme);
        }
        view.set_keyboard(&self.keyboard);
        // A sibling workspace of the same guest heard no greeting of its own: the console says.
        let ports_of =
            (self.recovery.share_ports || self.link.carries_ports()).then_some(machine.as_str());
        self.stream_channel = Some(console::StreamChannel::connect(
            channel,
            &mut view,
            self.identity(),
            ports_of,
        ));
        self.view = Some(view);
    }

    /// Login and the folder picker use a PTY. Once the guest has named the
    /// runtime, attach to that exact server over an independent channel before
    /// dropping the old PTY. A picker or a shell cannot receive protocol input.
    fn draw_guest(&mut self, ctx: &Context) {
        if !self.direct_console
            || !self.link.direct()
            || !self.live()
            || !matches!(self.session, Some(Session::Shared(_)))
        {
            return;
        }
        let Some(id) = self.identity().map(str::to_owned) else {
            return;
        };
        let Some(args) = self.guest_args(true) else {
            return;
        };
        let generation = self.recovery.console_stream();
        match self.link.open(generation, self.size, &args) {
            Ok(channel) => {
                self.open_guest_view(channel);
                ctx.request_repaint();
            }
            Err(message) => {
                self.warning = Some(message);
                self.recovery.wire = false;
                let action = self.recovery.welcomed(generation, &id, "");
                self.act(action);
            }
        }
    }

    fn release_channel(&mut self) {
        self.view = None;
        self.stream_channel = None;
        self.session = None;
        self.recovery.wire = false;
        self.recovery.sharing = self.link.active();
        self.recovery.sibling = self.recovery.sharing;
    }

    fn act(&mut self, action: Option<Action>) {
        let Some(action) = action else {
            return;
        };
        if self.stream_channel.is_some() {
            self.release_channel();
        }
        let action = match action {
            Action::Launch {
                generation,
                command,
            } if self.view.is_some() => {
                self.launch_view(generation, command);
                return;
            }
            Action::Cancel { generation } if self.view.is_some() => {
                if let Some(view) = &mut self.view {
                    view.disconnect(generation);
                }
                Action::Cancel { generation }
            }
            action => action,
        };
        let (generation, result) = match action {
            Action::Launch {
                generation,
                mut command,
            } => {
                let mut lease = None;
                self.login = None;
                self.held_back = None;
                if let Some(alias) = self.recovery.console_target() {
                    // What this workspace had of the console goes first: it's what would be
                    // found holding it.
                    self.session = None;
                    lease = self.link.reserve();
                    if lease.is_none() && self.link.letting_go() {
                        self.held_back = Some((generation, command));
                        return;
                    }
                    if lease.is_some() {
                        self.login = crate::credentials::ConsoleLogin::arm(alias, &mut command);
                    } else {
                        // Only the console route is exclusive. A command-capable
                        // Vitrine or configured SSH connection may still work.
                        command.env("CELLIX_CONSOLE_OCCUPIED", "yes");
                        self.recovery.occupied = true;
                    }
                }
                (
                    generation,
                    Pty::start(command, generation, self.size, self.pixels).map(|mut pty| {
                        pty.lease = lease;
                        Session::Direct(pty)
                    }),
                )
            }
            Action::Share { generation, args } => {
                self.login = None;
                if let Some(direct) = self.guest_args(self.link.direct()) {
                    match self.link.open(generation, self.size, &direct) {
                        Ok(channel) => self.open_guest_view(channel),
                        Err(message) => {
                            self.warning = Some(message);
                            self.recovery.exited(generation, Failure::Ended);
                        }
                    }
                    return;
                }
                (
                    generation,
                    self.link
                        .open(generation, self.size, &args)
                        .map(Session::Shared),
                )
            }
            Action::Cancel { generation } => {
                self.held_back.take_if(|(held, _)| *held == generation);
                if self
                    .session
                    .as_ref()
                    .is_some_and(|p| p.generation() == generation)
                {
                    self.session = None;
                    self.login = None;
                }
                self.offered = None;
                self.requested_copy = None;
                return;
            }
        };
        self.session = None;
        self.heard = false;
        self.exited_cleanly = false;
        self.console = Default::default();
        self.console_starting = false;
        self.closing_compass = None;
        self.opening_compass = None;
        self.sent_theme = None;
        self.fresh = false;
        self.inbox.partial.clear();
        self.inbox.state = None;
        self.inbox.stop = None;
        self.inbox.memory_short = None;
        self.inbox.pointer = Default::default();
        self.offered = None;
        self.requested_copy = None;
        self.warning = None;
        match result {
            Ok(session) => {
                (self.screen, self.events) = screen(self.size);
                self.graphics = Default::default();
                self.parser = Processor::new();
                self.session = Some(session);
            }
            Err(e) => {
                self.warning = Some(format!("Could not open terminal · {e}"));
                self.recovery.exited(generation, Failure::Ended);
            }
        }
    }

    pub fn alerts(&self) -> &[crate::alerts::Item] {
        &self.inbox.items
    }

    /// Opens what waits under `key` in this workspace, at the tab it waits in, as its row's
    /// Go to Tab on Desktop's Notifications asks: at once where the workspace is live, else
    /// once it's back and a summary since the press says it still waits. Where it doesn't, it
    /// says so, and the workspace is what opened.
    pub(super) fn go_to_tab(&mut self, key: String) {
        self.looking = None;
        self.going = Some((key, std::time::Instant::now()));
        self.go_when_live(true);
    }

    /// Brings forward the tab of the agent or terminal `session` names, as Go to Tab on the
    /// Machine page asks: at once where the workspace is live, else as soon as it is.
    pub(super) fn look_at(&mut self, session: String) {
        self.going = None;
        self.looking = Some((session, std::time::Instant::now()));
        self.look_when_live();
    }

    fn look_when_live(&mut self) {
        let Some((_, asked)) = &self.looking else {
            return;
        };
        // A press long ago moves nothing under the person now.
        let late = asked.elapsed() > std::time::Duration::from_secs(10);
        if !late && !self.live() {
            return;
        }
        let Some((session, _)) = self.looking.take() else {
            return;
        };
        // A workspace in a terminal client has no view to send it on.
        let sent = !late
            && self.view.as_mut().is_some_and(|view| {
                let command = cellix_wire::WireCommand::LookAtAgent(session);
                view.send(&cellix_wire::ClientMsg::Command(command))
            });
        if !sent {
            self.warning = Some(UNSEEN.into());
        }
    }

    /// Dismiss on Desktop's Notifications: its server lets go of what waits under `key`, only
    /// while it's the `occurrence` shown. A server before 1.34 can't tell which was meant, and
    /// isn't asked.
    pub(super) fn dismiss(&mut self, key: &str, occurrence: u64) -> crate::alerts::Dismissed {
        use crate::alerts::Dismissed;
        let Some(view) = self.view.as_mut() else {
            return Dismissed::Failed;
        };
        let takes = (view.welcome()).is_some_and(|w| w.minor >= cellix_wire::STOP_CHECKED_SINCE);
        if !takes || occurrence == 0 {
            return Dismissed::Unknown;
        }
        let command = cellix_wire::WireCommand::DismissShown {
            key: key.to_owned(),
            occurrence,
        };
        if view.send(&cellix_wire::ClientMsg::Command(command)) {
            Dismissed::Told
        } else {
            Dismissed::Failed
        }
    }

    /// Lets go of a Go to Tab held for the workspace to be back: the person went to another
    /// tab or pressed another row, so nothing opens under them later.
    pub(super) fn drop_going(&mut self) {
        self.going = None;
        self.looking = None;
    }

    /// Sends the Go to Tab held for the workspace to be back (`go_to_tab`).
    fn go_when_live(&mut self, pressed: bool) {
        let Some((_, at)) = &self.going else {
            return;
        };
        // Pressed while it's live, its row was current a moment ago; pressed while it was
        // away, only a summary since says whether it still waits.
        if !self.live() || (!pressed && self.inbox.at.is_none_or(|seen| seen <= *at)) {
            return;
        }
        let Some((key, _)) = self.going.take() else {
            return;
        };
        let waits = (self.inbox.items.iter()).any(|item| item.key.as_deref() == Some(&key));
        let sent = waits
            && self.view.as_mut().is_some_and(|view| {
                view.send(&cellix_wire::ClientMsg::Command(
                    cellix_wire::WireCommand::Attend(key),
                ))
            });
        if !sent {
            self.warning = Some(GONE.into());
        }
    }
    pub fn alerts_at(&self) -> Option<std::time::Instant> {
        self.inbox.at
    }
    pub(super) fn client_state(&self) -> Option<ClientState> {
        self.inbox.state
    }
    /// Whether it's a Cellix workspace's window, a terminal client or Desktop's own view,
    /// rather than a plain terminal: a shell or a command.
    pub(super) fn is_workspace(&self) -> bool {
        self.client || self.view.is_some()
    }
    /// As if its server had said what Stop would end, for a picture of the question.
    #[cfg(feature = "visual")]
    pub(super) fn pretend_stop(&mut self, ends: &[&str]) {
        let ends = ends.iter().map(|end| end.to_string()).collect();
        self.inbox.stop = Some(("scene".into(), ends));
    }
    /// A workspace in `directory` drawn over the wire, its server one a test plays: linked by
    /// `fake_link`, as a connection is.
    #[cfg(all(test, unix))]
    pub(crate) fn fake_wire(directory: &std::path::Path) -> Terminal {
        let profile = Profile::Local {
            executable: "/nonexistent/cellix".into(),
            directory: directory.to_owned(),
            theme: "dark".into(),
        };
        let mut term = Terminal::pending(profile, None, true);
        term.view = Some(crate::cellix_view::CellixView::new(
            Some("dark".into()),
            false,
        ));
        term.recovery.wire = true;
        term
    }
    /// Connects it, or again once it's gone, over a link whose other end the test is: the
    /// server's side, which hears what the window sends.
    #[cfg(all(test, unix))]
    pub(crate) fn fake_link(&mut self) -> std::os::unix::net::UnixStream {
        let Some(Action::Launch { generation, .. }) = self.recovery.connect() else {
            panic!("it doesn't connect from {:?}", self.recovery.state())
        };
        let (client, server) = std::os::unix::net::UnixStream::pair().unwrap();
        server
            .set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        let view = self.view.as_mut().unwrap();
        let link = crate::wire_link::Link::over(
            client.try_clone().unwrap(),
            client,
            generation,
            view.options(false),
            view.waker(),
        );
        view.connect(link, None);
        server
    }
    /// Has it offer the state route when it connects.
    #[cfg(all(test, unix))]
    pub(crate) fn fake_state(&mut self) {
        self.view.as_mut().unwrap().offer_state();
    }
    /// When its server's last summary was read.
    #[cfg(all(test, unix))]
    pub(crate) fn summary_read_at(&self) -> Option<std::time::Instant> {
        self.inbox.at
    }
    /// Its connection goes, as when the Mac sleeps: it isn't live, its rows are last known.
    #[cfg(all(test, unix))]
    pub(crate) fn fake_away(&mut self) {
        let _ = self.recovery.disconnect();
    }
    /// The Go to Tab held for the workspace to be back, by its key, and what the window said.
    #[cfg(test)]
    pub(crate) fn going_and_said(&self) -> (Option<&str>, Option<&str>) {
        let going = self.going.as_ref().map(|(key, _)| key.as_str());
        (going, self.warning.as_deref())
    }
    /// As if it were a workspace's window whose server had just sent `summary`.
    #[cfg(test)]
    pub(super) fn pretend_workspace(&mut self, summary: &cellix_wire::Summary) {
        self.client = true;
        self.fresh = true;
        self.inbox.state = Some(client_state_of(summary));
        self.inbox.stop = stop_of(summary);
        self.inbox.may_run_on.clone_from(&summary.quit.may_run_on);
        self.inbox.refused = refused_of(summary);
        self.inbox.memory_short = summary.memory_short;
    }
    #[cfg(test)]
    pub(super) fn quit_asked(&self) -> Option<&(bool, Option<String>)> {
        self.inbox.asked.as_ref()
    }
    /// Set while memory is short on the machine this workspace runs on.
    pub(super) fn memory_short(&self) -> Option<cellix_wire::MemoryShort> {
        self.inbox.memory_short
    }
    /// What Stop and Quit would end in this workspace, and the token a Stop of it carries:
    /// None where its server doesn't say (before 1.34).
    pub(super) fn stop_shown(&self) -> Option<&(String, Vec<String>)> {
        self.inbox.stop.as_ref()
    }
    /// Those of `stop_shown` that may run on after it.
    pub(super) fn may_run_on(&self) -> &[cellix_wire::MayRunOn] {
        match &self.inbox.stop {
            Some(_) => &self.inbox.may_run_on,
            None => &[],
        }
    }
    /// Why its server let the last Stop go, nothing stopped: None from before 1.34.
    pub(super) fn stop_refused(&self) -> Option<&str> {
        self.inbox.refused.as_deref()
    }
    /// Whether Compass is open in its window, once it's known: as its server last said, or
    /// closed where the person has closed it there since.
    pub(super) fn compass_state(&self) -> Option<bool> {
        let open = self.client_state().filter(|_| self.live())?.compass?;
        Some(open && !self.view.as_ref().is_some_and(|view| view.closed_compass()))
    }
    pub(super) fn scoped_settings(&self) -> bool {
        self.view.as_ref().is_some_and(|view| {
            !view.stale() && view.welcome().is_some_and(|hello| hello.minor >= 8)
        })
    }

    pub(super) fn open_scope(&mut self, scope: cellix_wire::SettingsScope) -> bool {
        self.scoped_settings()
            && self.view.as_mut().is_some_and(|view| {
                view.send(&cellix_wire::ClientMsg::Command(
                    cellix_wire::WireCommand::OpenSettings(scope),
                ))
            })
    }

    pub(super) fn claims_search_key(&self, mac: bool) -> bool {
        let modifiers = if mac {
            egui::Modifiers::MAC_CMD
        } else {
            egui::Modifiers::CTRL | egui::Modifiers::SHIFT
        };
        self.view
            .as_ref()
            .is_some_and(|view| !view.stale() && view.claims_key(egui::Key::K, modifiers))
    }

    pub(super) fn claims_shortcut(&self, ctx: &Context) -> bool {
        self.view.as_ref().is_some_and(|view| {
            !view.stale() && ctx.input(|i| i.events.iter().any(|e| view.claims(e)))
        })
    }

    pub(super) fn open_settings(&mut self) {
        if let Some(view) = &mut self.view {
            if !view.stale() {
                if view.welcome().is_some_and(|w| w.minor >= 9) {
                    view.send(&cellix_wire::ClientMsg::Command(
                        cellix_wire::WireCommand::Run("Preferences: Open Settings".into()),
                    ));
                } else {
                    view.shortcut(',');
                }
            }
        } else {
            self.send(b"\x1b[44;5u".to_vec());
        }
    }

    pub(super) fn set_compass(&mut self, open: bool) {
        self.closing_compass = None;
        self.opening_compass = None;
        if self.compass_state().is_some() {
            if let Some(view) = &mut self.view {
                view.send(&cellix_wire::ClientMsg::Command(
                    cellix_wire::WireCommand::ShowCompass(open),
                ));
                return;
            }
            if open {
                self.opening_compass = Some(std::time::Instant::now());
            } else {
                self.closing_compass = Some((std::time::Instant::now(), 3));
            }
            let code = if open { b"\x1b[103;8u" } else { b"\x1b[117;8u" };
            self.send(code.to_vec());
        }
    }
    #[cfg(all(any(test, feature = "visual"), target_os = "macos"))]
    pub(super) fn offline_view(profile: Profile) -> Self {
        let mut this = Self::pending(profile, None, true);
        this.prepare_view();
        this
    }

    #[cfg(all(feature = "visual", target_os = "macos"))]
    pub(super) fn remote_browser(&self) -> bool {
        self.view
            .as_ref()
            .is_some_and(|view| view.browser.uses_ssh())
    }

    #[cfg(target_os = "macos")]
    pub(super) fn draining_browser(&mut self, closing: bool) -> bool {
        self.view.as_mut().is_some_and(|view| {
            view.browser.draining(closing);
            view.browser.saving_profile()
        })
    }

    /// Keep Running, or Stop: only what `shown` names, the token of what the question showed
    /// it would end. Without one, the workspace asks itself (Codex's third look at #107, 6).
    pub(super) fn request_quit(&mut self, keep: bool, shown: Option<&str>) -> bool {
        #[cfg(test)]
        {
            self.inbox.asked = Some((keep, shown.map(str::to_owned)));
        }
        if !self.live() || self.inbox.state.is_none() {
            return false;
        }
        let sent = if let Some(view) = &mut self.view {
            use cellix_wire::WireCommand;
            view.send(&cellix_wire::ClientMsg::Command(match shown {
                _ if keep => WireCommand::KeepRunning,
                // Said only by a server of 1.34 or later, which knows it.
                Some(token) => WireCommand::StopShown(token.to_string()),
                None => WireCommand::RequestQuit,
            }))
        } else {
            // The chord carries no token: the workspace asks before it stops what runs.
            let chord = if keep { b"\x1b[107;8u" } else { b"\x1b[113;8u" };
            self.session
                .as_ref()
                .is_some_and(|s| s.send(Zeroizing::new(chord.to_vec())))
        };
        if sent {
            self.inbox.state.as_mut().unwrap().quit_result = QuitResult::Idle;
            return true;
        }
        false
    }
    pub fn live(&self) -> bool {
        self.fresh
            && self.recovery.input_enabled()
            && self.view.as_ref().is_none_or(|view| !view.stale())
    }
    pub(super) fn picker(&self) -> bool {
        self.recovery.picker()
    }
    pub(super) fn take_folder(&mut self) -> Option<String> {
        self.recovery.selected_folder.take()
    }
    pub(super) fn saved_identity(&self) -> Option<&str> {
        self.recovery.saved_identity()
    }
    #[cfg(feature = "visual")]
    pub(super) fn stopped_ssh(entry: &crate::Bookmark, retried: bool) -> Self {
        let mut term = Self::pending(
            Profile::Ssh {
                alias: entry.host.clone(),
                directory: entry.directory.clone(),
                keepalive: 15,
                theme: "dark".into(),
            },
            Some("f".repeat(32)),
            true,
        );
        term.prepare_view();
        let recovery = &mut term.recovery;
        recovery.connect();
        recovery.refused(recovery.generation(), true);
        if retried {
            recovery.retry();
            recovery.refused(recovery.generation(), true);
        }
        term
    }

    pub(super) fn ssh_server_stopped(&self) -> bool {
        self.recovery.ssh_server_stopped()
    }

    pub(super) fn offer_identity_retry(&self) -> bool {
        self.recovery.offer_identity_retry()
    }

    pub(super) fn reopen_label(&self) -> &'static str {
        if self.ssh_server_stopped() {
            "Start again"
        } else {
            "Reopen folder"
        }
    }

    pub(super) fn can_reopen_folder(&self) -> bool {
        self.recovery.can_reopen_folder()
    }

    pub fn retry(&mut self) {
        self.recovery.sharing = self.link.active();
        self.recovery.sibling = self.recovery.sharing;
        let a = self.recovery.retry();
        self.focus = true;
        self.act(a);
    }
    /// `Recovery::join_new_server`, once the workspace has stopped on the server that was
    /// ended by force.
    pub(super) fn join_new_server(&mut self) {
        self.recovery.sharing = self.link.active();
        self.recovery.sibling = self.recovery.sharing;
        let a = self.recovery.join_new_server();
        self.act(a);
    }
    pub(super) fn reopen_folder(&mut self) {
        self.recovery.sharing = self.link.active();
        self.recovery.sibling = self.recovery.sharing;
        let a = self.recovery.reopen_folder();
        self.focus = true;
        self.act(a);
    }
    pub fn disconnect(&mut self) {
        let a = self.recovery.disconnect();
        self.act(a);
    }
    /// Words for a connection that has gone long without an answer, for its pane.
    pub(super) fn long_wait(&self) -> Option<String> {
        self.recovery.long_wait(self.recovery.waited())
    }

    #[cfg(all(feature = "visual", unix))]
    pub(crate) fn pretend_waited(&mut self, waited: Duration) {
        self.recovery.pretend_waited(waited);
    }

    #[cfg(all(test, feature = "cli-smoke"))]
    pub(crate) fn long_after(&mut self, after: Duration) {
        self.recovery.long_after(after);
    }

    pub(super) fn connection_state(&self) -> State {
        self.recovery.state()
    }

    /// Which this is (`Terminal::instance`).
    pub(crate) fn instance(&self) -> u64 {
        self.instance
    }
    fn signing_in(&self) -> bool {
        (self.connection_state() == State::Console || self.login.is_some())
            && self.login_line().is_some_and(|line| {
                crate::credentials::login_prompt(&line)
                    || line.trim().eq_ignore_ascii_case("password:")
            })
    }
    pub fn label(&self) -> String {
        if self.signing_in() {
            return "Sign in to continue".into();
        }
        self.recovery.label()
    }
    /// What a workspace's row says: a connection being made or remade, that
    /// it couldn't be, or its usual words.
    pub(super) fn status(&self) -> String {
        let state = self.connection_state();
        if self.signing_in() {
            "Sign in to continue".into()
        } else if let Some(words) = state.progress() {
            words.into()
        } else if state.couldnt_connect().is_some() {
            "Couldn't connect".into()
        } else if state == State::Picking {
            "Connected".into()
        } else {
            self.recovery.label()
        }
    }
    /// A remote connection is being made or remade and nothing of its has
    /// come back yet: what the screen holds is the last connection's, or
    /// nothing, so the pane says what's happening instead.
    pub(super) fn waiting(&self) -> bool {
        self.recovery.remote()
            && !self.console_starting
            && match self.connection_state() {
                State::Retrying | State::WaitingForNetwork => true,
                State::Connecting | State::Reattaching => !self.heard,
                _ => false,
            }
    }
    /// A remote connection couldn't be made and printed nothing on its way
    /// out, so there's nothing on the screen to keep under the reason.
    pub(super) fn failed_blank(&self) -> bool {
        self.recovery.remote()
            && (!self.heard || self.console_starting)
            && !self.can_reopen_folder()
            && self.connection_state().couldnt_connect().is_some()
    }
    pub(super) fn retry_in(&self) -> Option<u64> {
        self.recovery.retry_in()
    }
    /// Only the snapshot for rejoining this session follows the server's
    /// resolved folder. Leave the bookmark and the name on the row alone.
    pub(super) fn saved_entry(&self, entry: &crate::Bookmark) -> crate::Bookmark {
        let mut saved = entry.clone();
        if self.identity().is_some() {
            match &self.recovery.profile {
                Profile::Local { directory, .. } => {
                    saved.directory = directory.display().to_string()
                }
                Profile::Ssh { directory, .. } => saved.directory.clone_from(directory),
                _ => {}
            }
        }
        saved
    }

    pub fn identity(&self) -> Option<&str> {
        self.recovery.identity()
    }

    pub fn connected_folder(&self) -> Option<String> {
        self.recovery.connected_folder()
    }
    pub fn diagnostics(&self) -> String {
        self.recovery.diagnostics()
    }

    /// What each side of a console workspace is waiting on, for a test that sat too long.
    #[cfg(all(test, feature = "cli-smoke"))]
    pub(crate) fn stall_report(&self) -> String {
        format!(
            "state {:?}; {}; view drawn={} stream channel={}; {}",
            self.connection_state(),
            self.recovery.stall_words(),
            self.view.is_some(),
            self.stream_channel.is_some(),
            self.link.report(),
        )
    }

    /// The words of row `y` of the screen as shown, a character a column.
    fn row_text(&self, y: i32) -> String {
        use alacritty_terminal::index::{Column, Line};
        let grid = self.screen.grid();
        if y < 0 || y as usize >= grid.screen_lines() {
            return String::new();
        }
        let line = Line(y - grid.display_offset() as i32);
        (0..grid.columns())
            .map(|x| {
                let cell = &grid[line][Column(x)];
                // A wide letter's second column keeps the columns counted; it's in no link.
                if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                    '\u{200b}'
                } else {
                    cell.c
                }
            })
            .collect()
    }

    /// The link a plain shell shows at `(x, y)`: a web address, or a path that is a file here,
    /// from the shell's folder. On another machine the workspace's server looks for the file.
    fn link_under(&self, (x, y): (i32, i32)) -> Option<(links::Link, i32, usize, usize)> {
        if self.client {
            return None;
        }
        let (link, from, to) = links::at(&self.row_text(y), usize::try_from(x).ok()?)?;
        let link = match (link, &self.recovery.profile) {
            (links::Link::File { path, line }, Profile::Shell { directory, .. }) => {
                let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
                let full = match (path.strip_prefix("~/"), home) {
                    (Some(rest), Some(home)) => home.join(rest),
                    _ => directory.join(&path),
                };
                if !full.is_file() {
                    return None;
                }
                links::Link::File {
                    path: full.display().to_string(),
                    line,
                }
            }
            (link, _) => link,
        };
        Some((link, y, from, to))
    }

    /// What Ctrl+click or Cmd+click in this shell asked to open, once.
    pub(super) fn take_opened(&mut self) -> Option<links::Link> {
        self.opened.take()
    }

    /// Opens what a shell beside this workspace named: a page in Desktop's browser, or a file
    /// in the workspace's editor, at its line.
    pub(super) fn open_link(&mut self, ctx: &Context, link: links::Link) {
        match link {
            // Desktop's own browser is on the Mac; elsewhere, the system's.
            #[cfg(target_os = "macos")]
            links::Link::Url(url) if self.view.is_some() => self.open_browser(&url, None),
            links::Link::Url(url) => ctx.open_url(egui::OpenUrl::new_tab(url)),
            links::Link::File { path, line } => {
                let named = match line {
                    Some(line) => format!("{path}:{line}"),
                    None => path,
                };
                let command = cellix_wire::WireCommand::OpenFile(named);
                let sent = self
                    .view
                    .as_mut()
                    .is_some_and(|view| view.send(&cellix_wire::ClientMsg::Command(command)));
                if !sent {
                    self.warning = Some(
                        "Files open from the terminal once the workspace is drawn here".into(),
                    );
                }
            }
        }
    }

    /// Whether this workspace waits on its server, which is starting.
    pub(super) fn server_starting(&self) -> bool {
        matches!(
            self.recovery.state(),
            State::Connecting | State::Reattaching
        ) && self
            .view
            .as_ref()
            .is_some_and(crate::cellix_view::CellixView::server_starting)
    }

    #[cfg(target_os = "macos")]
    pub(super) fn open_browser(&mut self, url: &str, driver: Option<&str>) {
        if let Some(view) = &mut self.view {
            view.browser
                .request(url.to_owned(), driver.map(str::to_owned));
        }
    }

    #[cfg(any(
        feature = "visual",
        all(test, any(target_os = "macos", feature = "cli-smoke"))
    ))]
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(super) fn visual_view(&mut self) -> Option<&mut crate::cellix_view::CellixView> {
        self.view.as_mut()
    }

    /// The words its workspace shows, for a test that only looks.
    #[cfg(all(test, unix, feature = "cli-smoke"))]
    pub(super) fn shown_text(&self) -> String {
        (self.view.as_ref())
            .and_then(|view| view.grid())
            .map(|grid| grid.text())
            .unwrap_or_default()
    }

    pub(super) fn send(&mut self, data: Vec<u8>) {
        if let Some(p) = &self.session
            && !p.send(Zeroizing::new(data))
        {
            self.warning = Some("Terminal busy · input was not sent".into());
        }
    }

    pub(super) fn writable(&self) -> bool {
        if let Some(view) = &self.view {
            return self.recovery.input_enabled() && !view.stale();
        }
        self.recovery.input_enabled() || self.recovery.allows_authentication()
    }

    pub(super) fn start_console(&mut self) {
        if let Some(line) = self.recovery.console_launch() {
            self.login = None;
            self.console_starting = true;
            let sent = self
                .session
                .as_ref()
                .is_some_and(|session| session.send(Zeroizing::new(line)));
            if !sent {
                let action = self.recovery.setup_failed();
                self.act(action);
            }
            self.focus = true;
        } else {
            self.warning = Some("Choose a shorter folder path.".into());
        }
    }

    fn input(&mut self, data: Vec<u8>) {
        // An empty Return wakes an idle getty. Manual typing takes over.
        if self.login.is_some()
            && !(data == b"\r" && self.login_line().is_some_and(|s| s.trim().is_empty()))
        {
            self.login = None;
        }
        self.console.prompt = Prompt::Waiting;
        if self.writable() {
            self.screen.scroll_display(Scroll::Bottom);
            self.send(data);
        }
    }
    fn request_copy(&mut self, bytes: &[u8]) {
        self.requested_copy = None;
        if self.client
            && self.recovery.input_enabled()
            && let Some(p) = &self.session
        {
            if p.send(Zeroizing::new(bytes.to_vec())) {
                self.requested_copy = Some(std::time::Instant::now());
            } else {
                self.warning = Some("Terminal busy · input was not sent".into());
            }
        }
    }

    pub fn copy(&mut self, ctx: &Context) {
        if self.view.is_some() {
            if self.writable()
                && let Some(view) = self.view.as_mut()
            {
                view.shortcut('c');
            }
            return;
        }
        if !self.graphics.visible()
            && let Some(s) = self.screen.selection_to_string()
            && !s.is_empty()
        {
            ctx.copy_text(s);
        } else if self.client && self.recovery.input_enabled() {
            self.request_copy(b"\x1b[99;6u");
        } else {
            self.warning =
                Some("Select text to copy · hold Shift while dragging inside an app".into());
        }
    }
    pub fn paste(&mut self, ctx: &Context) {
        if self.writable() {
            let copied = if self.client {
                pictures::copied()
            } else {
                pictures::copied_text()
            };
            self.paste_copied(copied);
            ctx.request_repaint();
            self.focus = true;
        }
    }
    /// Pastes what the clipboard holds. Text goes as text. A picture goes to Cellix as a paste
    /// event, as Ghostty and kitty send one, so it reaches Cellix over SSH too, where it's kept
    /// in the project and pasted as its path. Files copied in Finder are pasted by their paths
    /// where Cellix is on this computer; elsewhere those paths are nothing, so the pictures
    /// among them are read here and sent as pictures, and the banner says what stayed.
    fn paste_copied(&mut self, copied: pictures::Copied) {
        if self.view.is_some() {
            self.paste_direct(copied);
            return;
        }
        use pictures::Copied;
        match copied {
            Copied::Text(text) => self.paste_text(&text),
            Copied::Nothing => {
                self.warning = Some("The clipboard has nothing to paste".into());
            }
            Copied::Picture(picture) => self.paste_pictures(vec![picture]),
            // As text a line break in a name would be Enter, and any other control character is
            // taken out, which names another file: the whole lot stays (#324).
            Copied::Files(paths)
                if (self.local || !self.client)
                    && paths
                        .iter()
                        .any(|path| path.display().to_string().contains(char::is_control)) =>
            {
                self.warning = Some("Not pasted: a file's path has a control character".into());
            }
            Copied::Files(paths) if self.local || !self.client => {
                let escaped: Vec<String> = paths
                    .iter()
                    .map(|path| pictures::shell_escaped(&path.display().to_string()))
                    .collect();
                self.paste_text(&escaped.join(" "));
            }
            Copied::Files(paths) => {
                let mut sent = Vec::new();
                let mut skipped = Vec::new();
                for path in &paths {
                    match pictures::picture_file(path) {
                        Ok(picture) => sent.push(picture),
                        Err(why) => skipped.push(why),
                    }
                }
                self.paste_pictures(sent);
                if let Some(said) = pictures::skipped_message(&skipped) {
                    self.warning = Some(said);
                }
            }
        }
    }
    fn paste_pictures(&mut self, pictures: Vec<pictures::Picture>) {
        if pictures.is_empty() {
            return;
        }
        if !(self.client && self.paste_events.on) {
            self.warning = Some(if self.client {
                "This Cellix can't take a pasted picture: update Cellix on that machine".into()
            } else {
                "Only text pastes into this terminal".into()
            });
            return;
        }
        if self.writable() {
            self.screen.scroll_display(Scroll::Bottom);
            let wire = self.paste_events.paste(pictures);
            self.send(wire);
        }
    }
    /// Takes paste events' questions out of what a Cellix client wrote, and answers them:
    /// whether they're on offer, and reads of a picture pasted or asked for.
    fn take_paste_events(&mut self, data: Vec<u8>) -> Vec<u8> {
        if !self.client {
            return data;
        }
        let (data, heard) = self.paste_events.filter(&data);
        for heard in heard {
            let reply = match heard {
                pictures::Heard::Asked => self.paste_events.mode_reply(),
                pictures::Heard::Read { password, mime } => self.paste_events.read(
                    password.as_deref(),
                    &mime,
                    pictures::copied_picture_only,
                ),
            };
            self.send(reply);
        }
        data
    }
    fn paste_text(&mut self, text: &str) {
        let bracket = self.screen.mode().contains(TermMode::BRACKETED_PASTE);
        self.input(paste_bytes(text, bracket));
    }
    /// Says where the workspace is, for its bar's offer of a newer Cellix, and whether its server
    /// is being restarted, when there's none (#109).
    pub(super) fn offer_restart(&mut self, machine: Option<String>, restarting: bool) {
        if let Some(view) = &mut self.view {
            view.offer_machine = machine;
            view.offer_paused = restarting;
        }
    }

    /// Whether the bar's offer of a newer Cellix was pressed since this was last asked: the
    /// restart it asks for is the offer's from then (`offered_restart`).
    pub(super) fn take_restart_asked(&mut self) -> bool {
        self.view.as_mut().is_some_and(|view| {
            let asked = std::mem::take(&mut view.restart_asked);
            view.offer_restarting |= asked;
            asked
        })
    }

    /// Whether the restart asked for is the offer's, which starts Desktop's own Cellix as the
    /// old server goes (`cellix server restart --start`, #109).
    pub(super) fn offered_restart(&self) -> bool {
        self.view.as_ref().is_some_and(|view| view.offer_restarting)
    }

    /// A restart ended, `done` or not: an older server after the offer's, done, is said to be
    /// an older window's (`offer::again`).
    pub(super) fn offer_finished(&mut self, done: bool) {
        if let Some(view) = &mut self.view {
            view.offer_restarted |= done && view.offer_restarting;
            view.offer_restarting = false;
        }
    }

    pub(super) fn update_keyboard(&mut self, library: &mut crate::Library) {
        if let Some(view) = &mut self.view {
            view.update_keyboard(library);
        }
    }

    pub(super) fn configure(&mut self, library: &crate::Library) -> bool {
        if self.keyboard != library.keyboard {
            self.keyboard = library.keyboard.clone();
        }
        if self
            .appearance
            .as_ref()
            .is_none_or(|(a, t)| a != &library.appearance || *t != library.theme)
        {
            self.appearance = Some((library.appearance.clone(), library.theme));
            if let Some(area) = self.shell_area {
                let cell = cell_size(self.shell_size(library.appearance.terminal_size()));
                let next = shell_geometry(area, cell);
                if self.size != next {
                    self.resize_pty(next);
                }
            }
        }
        if let Some(view) = &mut self.view {
            view.set_keyboard(&library.keyboard);
            view.configure(&library.appearance, library.theme);
            return std::mem::take(&mut view.open_settings);
        }
        self.client && std::mem::take(&mut self.inbox.open_settings)
    }

    fn shell_size(&self, size: f32) -> f32 {
        size * f32::from(self.shell_zoom) / 100.
    }

    fn resize_pty(&mut self, next: PtySize) -> bool {
        if let Some(p) = &self.session
            && let Err(e) = p.resize(next)
        {
            self.warning = Some(format!("Terminal resize failed · {e}"));
            return false;
        }
        self.screen
            .resize(TermSize::new(next.cols.into(), next.rows.into()));
        self.size = next;
        true
    }

    pub fn tick(&mut self, ctx: &Context) {
        self.look_when_live();
        self.light = !ctx.global_style().visuals.dark_mode;
        if self.session.is_none() {
            self.recovery.sharing = self.link.active();
            // Whether another workspace was on the console when this one came is decided once,
            // before this one's own channel makes the console active: a direct launch holds a
            // channel and no session until its Welcome.
            if self.stream_channel.is_none() {
                self.recovery.sibling = self.recovery.sharing;
            }
        }
        let action = self.recovery.tick();
        self.act(action);
        if self.held_back.is_some() {
            if self.link.letting_go() {
                ctx.request_repaint_after(Duration::from_millis(50));
            } else if let Some((generation, command)) = self.held_back.take() {
                self.act(Some(Action::Launch {
                    generation,
                    command,
                }));
            }
        }
        match self.recovery.pages_blocked() {
            Some(why) if !self.told_pages && self.warning.is_none() => {
                self.warning = Some(why);
                self.told_pages = true;
            }
            None => self.told_pages = false,
            _ => {}
        }
        if let Some(view) = &mut self.view {
            if let Some(channel) = &mut self.stream_channel {
                channel.pump(ctx);
            }
            // Only what the current generation's link brought: a stale one is gone already.
            let generation = view.generation();
            let heard = view.poll(ctx);
            if let Some(summary) = view.take_summary() {
                self.inbox.items = alerts_of(&summary);
                self.inbox.at = Some(std::time::Instant::now());
                self.inbox.state = Some(client_state_of(&summary));
                self.inbox.stop = stop_of(&summary);
                self.inbox.may_run_on.clone_from(&summary.quit.may_run_on);
                self.inbox.refused = refused_of(&summary);
                self.inbox.memory_short = summary.memory_short;
            }
            for heard in heard {
                if let Some(generation) = generation {
                    self.hear(ctx, generation, heard);
                }
            }
            self.go_when_live(false);
            if self.stream_channel.is_some() && self.live() {
                self.session = None;
            }
            if matches!(
                self.recovery.state(),
                State::Retrying | State::Connecting | State::Reattaching
            ) {
                ctx.request_repaint_after(Duration::from_millis(300));
            }
            return;
        }
        let mut drained = false;
        let started = std::time::Instant::now();
        let mut pumped = false;
        while let Some(p) = &mut self.session {
            let generation = p.generation();
            let output = match p {
                Session::Direct(pty) => {
                    pty.wake.get_or_init(|| ctx.clone());
                    pty.output.try_recv()
                }
                Session::Shared(channel) => {
                    if !std::mem::replace(&mut pumped, true) {
                        channel.pump(ctx);
                    }
                    channel.read()
                }
            };
            match output {
                Ok(Output::Data(data)) => {
                    self.heard = true;
                    let data = self.take_paste_events(data);
                    if let Some(login) = &mut self.login {
                        login.observe(&data);
                    }
                    let data = if self.pixels {
                        self.graphics.feed(&data)
                    } else {
                        data
                    };
                    let a = self.recovery.received(generation, &data);
                    self.act(a);
                    if std::mem::take(&mut self.recovery.share_ready)
                        && let Some(Session::Direct(pty)) = self.session.take()
                    {
                        let args = self.guest_args(self.recovery.share_direct);
                        match self.link.start(
                            pty,
                            self.size,
                            self.recovery.share_direct,
                            args.as_deref().unwrap_or_default(),
                        ) {
                            Ok(channel) => {
                                self.recovery.sharing = true;
                                if args.is_some() {
                                    self.open_guest_view(channel);
                                } else {
                                    self.session = Some(Session::Shared(channel));
                                }
                            }
                            Err(e) => {
                                self.warning = Some(e);
                                self.recovery.exited(generation, Failure::Ended);
                            }
                        }
                        ctx.request_repaint();
                        break;
                    }
                    if self.recovery.cancelled_picker {
                        self.exited_cleanly = true;
                        break;
                    }
                    if self.recovery.input_enabled() {
                        self.console_starting = false;
                    }
                    let mut visible = data.as_slice();
                    if self.recovery.state() == State::Console
                        && let Some(start) = self.console.observe(&data)
                    {
                        (self.screen, self.events) = screen(self.size);
                        self.parser = Processor::new();
                        visible = &data[start..];
                    }
                    if !visible.is_empty() {
                        self.parser.advance(&mut self.screen, visible);
                    }
                    if self.client && self.recovery.input_enabled() {
                        let before = self.inbox.at;
                        self.inbox.receive(&data);
                        self.fresh |= self.inbox.at != before;
                    }
                    self.respond(ctx);
                    // A pty hands over about a kilobyte per read, so one full
                    // Cellix frame is hundreds of messages. Take them all, up to
                    // a share of the frame, and come straight back for the rest.
                    if started.elapsed() > DRAIN_BUDGET {
                        ctx.request_repaint();
                        break;
                    }
                }
                Ok(Output::Exit(status)) => {
                    self.login = None;
                    // An interactive shell inherits the last command's status
                    // on plain "exit". A normal child logout still closes just
                    // that shell. The bridge reserves 127 for exec failure and
                    // negative codes for signals or losing the transport.
                    self.exited_cleanly = status == 0
                        || (!self.client
                            && matches!(p, Session::Shared(_))
                            && status > 0
                            && status != 127);
                    if let Session::Direct(pty) = p {
                        pty.ended = true;
                    }
                    self.session = None;
                    let a = self.recovery.terminated(generation, status);
                    self.act(a);
                    break;
                }
                Err(e) => {
                    drained = e == mpsc::TryRecvError::Empty;
                    break;
                }
            }
        }
        self.draw_guest(ctx);
        if self.view.is_some() {
            return;
        }
        if self.login.as_ref().is_some_and(|login| login.expired()) {
            self.login = None;
        }
        if drained
            && self.recovery.state() == State::Console
            && matches!(self.console.prompt, Prompt::Ready)
            && !self.screen.mode().contains(TermMode::ALT_SCREEN)
        {
            self.console.prompt = Prompt::Waiting;
            self.start_console();
        }
        // Moving back to the full-height editor resizes the PTY at the same
        // time as dismissal. If the editor still reports the projects layer,
        // repeat the explicit hide command until acknowledged, never a toggle.
        if let Some((sent, left)) = self.closing_compass {
            if self.compass_state() != Some(true) || left == 0 {
                self.closing_compass = None;
            } else {
                if sent.elapsed() >= Duration::from_millis(150) {
                    self.send(b"\x1b[117;8u".to_vec());
                    self.closing_compass = Some((std::time::Instant::now(), left - 1));
                }
                ctx.request_repaint_after(Duration::from_millis(150));
            }
        }
        // Showing is explicit too, so it's repeated until the editor shows the
        // projects layer: one show the editor wasn't ready for (an open dialog,
        // a busy moment) would otherwise leave Desktop's Compass waiting on it.
        if let Some(sent) = self.opening_compass {
            match self.compass_state() {
                Some(true) | None => self.opening_compass = None,
                Some(false) => {
                    if sent.elapsed() >= Duration::from_millis(300) {
                        self.send(b"\x1b[103;8u".to_vec());
                        self.opening_compass = Some(std::time::Instant::now());
                    }
                    ctx.request_repaint_after(Duration::from_millis(300));
                }
            }
        }
        // Only a verified Cellix client accepts terminal background reports.
        // Never send them to a custom command, shell or SSH login prompt.
        if self.client && self.recovery.input_enabled() && self.sent_theme != Some(self.light) {
            let rgb = palette(257, self.light);
            self.send(
                format!(
                    "\x1b]11;rgb:{:04x}/{:04x}/{:04x}\x1b\\",
                    u16::from(rgb.r()) * 257,
                    u16::from(rgb.g()) * 257,
                    u16::from(rgb.b()) * 257
                )
                .into_bytes(),
            );
            self.sent_theme = Some(self.light);
        }
        if matches!(
            self.recovery.state(),
            State::Retrying | State::Connecting | State::Reattaching
        ) {
            ctx.request_repaint_after(Duration::from_millis(300));
        }
    }

    fn respond(&mut self, ctx: &Context) {
        while let Ok(event) = self.events.try_recv() {
            let reply = match event {
                Signal::PtyWrite(s) => s,
                Signal::TextAreaSizeRequest(f) => f(WindowSize {
                    num_lines: self.size.rows,
                    num_cols: self.size.cols,
                    cell_width: self.size.pixel_width / self.size.cols,
                    cell_height: self.size.pixel_height / self.size.rows,
                }),
                Signal::ColorRequest(i, f) => {
                    let color = palette(i, self.light);
                    f(Rgb {
                        r: color.r(),
                        g: color.g(),
                        b: color.b(),
                    })
                }
                // Accept one timely reply to Copy in this Cellix session. Shell writes
                // and late replies need a click. Never serve clipboard reads.
                Signal::ClipboardStore(kind, text) if self.recovery.input_enabled() => {
                    if matches!(kind, alacritty_terminal::term::ClipboardType::Clipboard)
                        && self.client
                        && self
                            .requested_copy
                            .take()
                            .is_some_and(|at| at.elapsed() < Duration::from_secs(2))
                        && !text.is_empty()
                        && text.len() <= 1024 * 1024
                    {
                        ctx.copy_text(text);
                        self.offered = None;
                    } else {
                        self.offered = Some(text);
                    }
                    continue;
                }
                _ => continue,
            };
            self.send(reply.into_bytes());
        }
    }

    fn search(&mut self, forward: bool) {
        let Some(query) = self.find.as_deref().filter(|s| !s.is_empty()) else {
            return;
        };
        let literal = query.chars().fold(String::new(), |mut s, c| {
            if r"\.^$*+?()[]{}|".contains(c) {
                s.push('\\');
            }
            s.push(c);
            s
        });
        let Ok(mut regex) = RegexSearch::new(&literal) else {
            self.found = false;
            return;
        };
        let selection = self
            .screen
            .selection
            .as_ref()
            .and_then(|s| s.to_range(&self.screen));
        let (origin, direction, side) = if forward {
            (
                selection.map_or_else(
                    || Point::new(self.screen.topmost_line(), Column(0)),
                    |s| s.end.add(&self.screen, Boundary::None, 1),
                ),
                Side::Right,
                Side::Left,
            )
        } else {
            (
                selection.map_or_else(
                    || Point::new(self.screen.bottommost_line(), self.screen.last_column()),
                    |s| s.start.sub(&self.screen, Boundary::None, 1),
                ),
                Side::Left,
                Side::Right,
            )
        };
        let hit = self
            .screen
            .search_next(&mut regex, origin, direction, side, None);
        self.found = hit.is_some();
        if let Some(range) = hit {
            let mut selected = Selection::new(SelectionType::Simple, *range.start(), Side::Left);
            selected.update(*range.end(), Side::Right);
            self.screen.selection = Some(selected);
            self.screen.scroll_to_point(*range.start());
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn browser_shortcuts(&mut self, ctx: &Context) -> bool {
        self.view.as_mut().is_some_and(|view| {
            view.native_browser() && !view.stale() && view.browser.shortcuts(ctx)
        })
    }

    pub(super) fn takes_paste(&self) -> bool {
        #[cfg(target_os = "macos")]
        if self.view.as_ref().is_some_and(|v| v.browser.editing()) {
            return false;
        }
        !self.finding()
    }

    pub(super) fn finding(&self) -> bool {
        self.find.is_some()
    }

    pub(super) fn focus_on_entry(&mut self, active: bool) {
        self.focus = active;
        if !active {
            self.paste_events.pressed = None;
            if let Some(view) = &mut self.view {
                view.focus(false);
            }
        }
    }
    fn login_line(&self) -> Option<String> {
        let grid = self.screen.grid();
        if self.session.is_none()
            || self.graphics.visible()
            || grid.display_offset() != 0
            || self.screen.mode().contains(TermMode::ALT_SCREEN)
            || !matches!(self.connection_state(), State::Console | State::Connected)
        {
            return None;
        }
        let cursor = grid.cursor.point;
        let line = (0..self.screen.columns())
            .map(|column| grid[Point::new(cursor.line, Column(column))].c)
            .collect::<String>();
        (line.trim_end().chars().count() <= cursor.column.0).then_some(line)
    }

    pub(super) fn login_action(&mut self, ui: &mut Ui) -> bool {
        let Some(line) = self.login_line() else {
            return false;
        };
        let Some((login, label)) = self
            .login
            .as_mut()
            .and_then(|login| login.button(&line).map(|label| (login, label)))
        else {
            // Do not offer the workspace command where the guest is
            // still expecting a username or password.
            if crate::credentials::login_prompt(&line)
                || line.trim().eq_ignore_ascii_case("password:")
            {
                ui.label("Sign in to the Vitrine console.");
                return true;
            }
            return false;
        };
        let mut send = None;
        ui.label("Vitrine console");
        if ui
            .add_enabled(self.focus, egui::Button::new(label))
            .clicked()
        {
            send = login.click(ui.ctx(), &line);
        }
        if self.focus && ui.is_enabled() && send.is_none() {
            match login.poll(&line) {
                Ok(value) => send = value,
                Err(message) => self.warning = Some(message.into()),
            }
        }
        if let Some(value) = send {
            let mut line = Zeroizing::new(Vec::with_capacity(value.len() + 1));
            line.extend_from_slice(value.as_bytes());
            line.push(b'\r');
            if self.session.as_ref().is_none_or(|s| !s.send(line)) {
                self.login = None;
                self.warning = Some("Console busy. Sign in manually.".into());
            }
            self.focus = true;
        }
        true
    }

    pub fn show(&mut self, ui: &mut Ui, font_size: f32) {
        // A notice's buttons are as tall as the pills Open and Stop are in a Cellix list. It is
        // worked out from the cell's size, not read from the last paint, so the first frame
        // has it too.
        let scale = ui.ctx().pixels_per_point();
        NOTICE_PILL.set(
            self.view
                .as_ref()
                .map(|v| v.pill_height(scale, cell_size(15.))),
        );
        let login_row = self.connection_state() == State::Connected
            && self.login.as_ref().is_some_and(|login| {
                self.login_line()
                    .is_some_and(|line| login.button(&line).is_some())
            });
        if login_row {
            egui::Frame::NONE.inner_margin(10.).show(ui, |ui| {
                ui.spacing_mut().interact_size.y = 30.;
                ui.horizontal_wrapped(|ui| self.login_action(ui));
            });
        }
        if self.console_starting
            && matches!(self.recovery.state(), State::Connecting | State::Blocked(_))
        {
            // The console echoes the encoded installer. Keep it offscreen
            // and do not forward keystrokes to the bootstrapping shell.
            ui.centered_and_justified(|ui| {
                ui.weak(if self.recovery.state() == State::Connecting {
                    self.recovery.setup.unwrap_or("Opening the workspace…")
                } else {
                    "Reopen the folder to join its current workspace."
                });
            });
            return;
        }
        let finding = self.find.is_some();
        let dark = ui.visuals().dark_mode;
        let client = self.client && self.recovery.state() != State::Console;
        let (font, mut cell) = workspace_metrics(ui, self.shell_size(font_size));
        if self.view.is_some() {
            // The direct view applies its client's scale exactly once.
            cell = cell_size(15.);
        }
        // Notices share one look and one gap: BANNER_GAP above the first (the
        // login row brings its own margin), between each pair, and below the
        // last, unless a Cellix client's CLIENT_GAP already gives that space.
        // Their sides line up with the grid's under them.
        // Notices set their own gaps, so item spacing must not add to them.
        let row_gap = std::mem::take(&mut ui.spacing_mut().item_spacing.y);
        // A client's notices end where Cellix's sheets do, inside the grid's
        // right edge; a shell's where its text does.
        let inset = if client {
            let side = client_margin(ui.available_width(), cell.x);
            (side + BANNER_EDGE, side + CELLIX_SHEET_INSET - BANNER_EDGE)
        } else {
            (SHELL_PAD.x, SHELL_PAD.x)
        };
        let mut banners = 0;
        let mut banner = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)| {
            let gap = if banners > 0 || !login_row {
                BANNER_GAP
            } else {
                0.
            };
            // On a whole point, so its top and bottom lines stay crisp.
            let top = ui.cursor().min.y + gap;
            ui.add_space(gap + top.ceil() - top);
            banners += 1;
            banner_frame(ui, dark, inset, add);
        };
        if finding && self.focus {
            banner(ui, &mut |ui| {
                ui.label("Find in terminal");
                let field = ui.text_edit_singleline(self.find.as_mut().unwrap());
                if ui.is_enabled() && !field.has_focus() {
                    field.request_focus();
                }
                if field.changed() {
                    self.screen.selection = None;
                    self.search(false);
                }
                if ui.button("Previous").clicked() {
                    self.search(false);
                }
                if ui.button("Next").clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                    self.search(true);
                }
                if !self.found {
                    ui.label("No matches");
                }
                if ui.button("Close").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    self.find = None;
                    self.focus = true;
                }
            });
        }

        if self.recovery.state() == State::Manual {
            banner(ui, &mut |ui| {
                let message = "Custom command · confirm once it's ready";
                if notice(ui, message, &["Use this interactive session"]).is_some() {
                    self.recovery.confirm_custom();
                }
            });
        }
        if matches!(
            self.recovery.state(),
            State::Connecting | State::Reattaching
        ) && self.recovery.allows_authentication()
            && self.console.scanned == 0
        {
            banner(ui, &mut |ui| {
                ui.label("Remote login · check the host before entering credentials");
            });
        }
        if let Some(message) = self.offered.as_deref().map(|t| offered_message(client, t)) {
            banner(
                ui,
                &mut |ui| match notice(ui, &message, &["Copy", "Dismiss"]) {
                    Some(0) => {
                        if let Some(s) = self.offered.take() {
                            ui.ctx().copy_text(s);
                        }
                    }
                    Some(_) => self.offered = None,
                    None => {}
                },
            );
        }
        if let Some((name, sent, total)) = self.view.as_ref().and_then(|v| v.upload_progress()) {
            let percent = (sent * 100).checked_div(total).unwrap_or(100);
            let to = self
                .view
                .as_ref()
                .and_then(|v| v.upload_to())
                .map(|to| format!(" to {to}"))
                .unwrap_or_default();
            let message = format!(
                "Uploading {name}{to} · {} · {percent}%",
                crate::files::of(sent, total)
            );
            let fraction = if total == 0 {
                1.
            } else {
                sent as f32 / total as f32
            };
            banner(ui, &mut |ui| {
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    if notice(ui, &message, &["Cancel"]).is_some()
                        && let Some(view) = self.view.as_mut()
                    {
                        view.cancel_upload();
                    }
                    ui.add_space(8.);
                    // The empty part shows in either theme, so the whole length is seen.
                    ui.visuals_mut().extreme_bg_color =
                        ui.visuals().hyperlink_color.gamma_multiply(0.35);
                    ui.add(
                        egui::ProgressBar::new(fraction)
                            .desired_height(6.)
                            .corner_radius(3)
                            .fill(ui.visuals().hyperlink_color),
                    );
                });
            });
        }
        if let Some((name, here, whole)) = self.view.as_ref().and_then(|v| v.download_progress()) {
            let how_far = match whole {
                Some(whole) => crate::files::of(here, whole),
                None => crate::files::bytes_words(here),
            };
            let message = format!("Copying {name} to this computer · {how_far}");
            let fraction = whole.filter(|w| *w > 0).map(|w| here as f32 / w as f32);
            banner(ui, &mut |ui| {
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    if notice(ui, &message, &["Cancel"]).is_some()
                        && let Some(view) = self.view.as_mut()
                    {
                        view.cancel_download();
                    }
                    if let Some(fraction) = fraction {
                        ui.add_space(8.);
                        ui.visuals_mut().extreme_bg_color =
                            ui.visuals().hyperlink_color.gamma_multiply(0.35);
                        ui.add(
                            egui::ProgressBar::new(fraction)
                                .desired_height(6.)
                                .corner_radius(3)
                                .fill(ui.visuals().hyperlink_color),
                        );
                    }
                });
            });
        }
        if let Some(message) = self.warning.clone() {
            banner(ui, &mut |ui| {
                if notice(ui, &message, &["Dismiss"]).is_some() {
                    self.warning = None;
                }
            });
        }
        if let Some(restart) = self.restart.clone() {
            banner(ui, &mut |ui| match &restart {
                Restart::Running => {
                    ui.label("Restarting the workspace server…");
                }
                Restart::Done(said) => {
                    if notice(ui, said, &["Dismiss"]).is_some() {
                        self.restart = None;
                    }
                }
                Restart::Failed {
                    reason,
                    command,
                    on,
                } => {
                    // Short, so the next step fits beside Copy Command.
                    let message = format!("Couldn't restart · {reason} · Run the command {on}");
                    match notice(ui, &message, &["Copy Command", "Dismiss"]) {
                        Some(0) => ui.ctx().copy_text(command.clone()),
                        Some(_) => self.restart = None,
                        None => {}
                    }
                }
            });
        }
        if banners > 0 && !client {
            ui.add_space(BANNER_GAP);
        }
        let size = ui.available_size();
        #[cfg(target_os = "macos")]
        let (size, browser_input) = if let Some(view) = &mut self.view
            && view.native_browser()
            && !view.stale()
            && !finding
            && !self.inbox.state.is_some_and(|s| s.compass == Some(true))
        {
            let area = ui.available_rect_before_wrap();
            let mut messages = Vec::new();
            view.browser.reduce_motion = self.appearance.as_ref().is_some_and(|(a, _)| !a.motion);
            let width = view.browser.show(ui, area, &mut messages);
            messages.extend(view.browser.replies());
            for command in messages {
                view.send(&cellix_wire::ClientMsg::Command(command));
            }
            (
                egui::vec2((size.x - width).max(0.), size.y),
                view.browser.editing() || width >= size.x,
            )
        } else {
            (size, false)
        };
        #[cfg(not(target_os = "macos"))]
        let browser_input = false;
        let (outer, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        ui.spacing_mut().item_spacing.y = row_gap;
        #[cfg(feature = "visual")]
        // A missing session shows recovery actions. The refused server
        // cannot send a grid at any size.
        if self.view.is_some()
            && !self.can_reopen_folder()
            && std::env::var_os("EFRAME_SCREENSHOT_TO").is_some()
        {
            // A one-frame native capture must show the server's actual layout.
            let until = std::time::Instant::now() + Duration::from_secs(10);
            while let Some(view) = self.view.as_mut() {
                let wanted = view.arrange(ui, outer, cell);
                if view
                    .grid()
                    .is_some_and(|g| (g.width(), g.height()) == (wanted.cols, wanted.rows))
                {
                    break;
                }
                assert!(
                    std::time::Instant::now() < until,
                    "no frame at the window's size"
                );
                thread::sleep(Duration::from_millis(10));
                self.tick(ui.ctx());
            }
        }
        if let Some(view) = &mut self.view {
            // The find bar, and what another widget drags over it, cover it.
            view.cover(
                finding
                    || ui
                        .ctx()
                        .dragged_id()
                        .is_some_and(|dragging| dragging != response.id),
            );
            view.show(ui, outer, cell);
            let enabled = ui.is_enabled() && !finding && !egui::Popup::is_any_open(ui.ctx());
            let active = self.focus && enabled && !browser_input;
            if active && !response.has_focus() && ui.input(|i| i.focused) {
                response.request_focus();
            }
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    response.id,
                    egui::EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                )
            });
            self.direct_input(
                ui,
                &response,
                active && response.has_focus(),
                enabled && !browser_input,
            );
            return;
        }
        let area = if client {
            // A real terminal's window padding keeps Cellix off the window's
            // edges, so Desktop keeps it CLIENT_GAP off every edge, in
            // Desktop's own ground, which is the frame Cellix paints round
            // its panes in either theme.
            ui.painter().rect_filled(outer, 0., ui.visuals().panel_fill);
            client_area(outer, cell)
        } else if size.x < 80. || size.y < 48. {
            outer
        } else {
            ui.painter()
                .rect_filled(outer, 0., palette(257, self.light));
            outer.shrink2(SHELL_PAD)
        };
        self.shell_area = (!self.client).then_some(area.size());
        let next = shell_geometry(area.size(), cell);
        let (cols, rows) = (next.cols, next.rows);
        // A client's grid is exactly its cells, so nothing of the terminal's
        // own ground shows round what Cellix paints.
        let rect = if client {
            Rect::from_min_size(
                area.min,
                vec2(f32::from(cols) * cell.x, f32::from(rows) * cell.y).min(area.size()),
            )
        } else {
            area
        };
        // Under a client's last line is what whole rows leave over, and CLIENT_GAP.
        // Cellix's rows take it down to CLIENT_FOOT over the pane's foot (`desktop_under`
        // in Cellix), so its status row stands in the middle of what's under its
        // sheets, on its frame, as in a terminal's padding: its pixel height says how
        // much, in the 16 by 36 lattice its tiles are drawn in, and its tiles and
        // presses reach into it.
        let (painted, next) = if client {
            let painted = rect.with_max_y((outer.max.y - CLIENT_FOOT).max(rect.max.y));
            let lattice = 36. / cell.y;
            let size = PtySize {
                rows,
                cols,
                pixel_width: cols * 16,
                pixel_height: (painted.height() * lattice).round() as u16,
            };
            (painted, size)
        } else {
            (rect, next)
        };
        if self.size != next {
            if !self.resize_pty(next) {
                return;
            }
            // A one-frame native capture must wait for the CLI's actual redraw.
            #[cfg(all(feature = "visual", unix))]
            if self.client && std::env::var_os("EFRAME_SCREENSHOT_TO").is_some() {
                for _ in 0..30 {
                    thread::sleep(Duration::from_millis(20));
                    self.tick(ui.ctx());
                }
            }
        }
        // The active pane owns input even after its widget ID changes (resize,
        // dock, split, returning from settings). Never steal a modal or find field.
        let active =
            self.focus && ui.is_enabled() && !finding && !egui::Popup::is_any_open(ui.ctx());
        if active && !response.has_focus() && ui.input(|i| i.focused) {
            response.request_focus();
        }
        let keyboard = active && response.has_focus();
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                response.id,
                egui::EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            )
        });
        if ui.is_enabled() && !finding {
            let events = ui.input(|i| i.events.clone());
            for e in events {
                self.event(ui.ctx(), e, painted, cell, keyboard, response.hovered());
            }
        }
        if !response.hovered() {
            self.link_hover = None;
        }
        if self.link_hover.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        // The pointer Cellix asked for, over the grid it draws.
        if self.client
            && response.hovered()
            && let Some(icon) = self.inbox.pointer.shape.0
        {
            ui.ctx().set_cursor_icon(icon);
        }
        let base = palette(257, self.light);
        ui.painter_at(rect).rect_filled(rect, 0., base);
        if self
            .graphics
            .paint(&ui.painter_at(painted), painted, (16, 36), 16. / cell.x)
        {
            return;
        }
        let painter = ui.painter_at(rect);
        let content = self.screen.renderable_content();
        let offset = content.display_offset as i32;
        for indexed in content.display_iter {
            let p = indexed.point;
            let c = indexed.cell;
            if c.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let origin = rect.min
                + vec2(
                    p.column.0 as f32 * cell.x,
                    (p.line.0 + offset) as f32 * cell.y,
                );
            let bounds = Rect::from_min_size(
                origin,
                if c.flags.contains(Flags::WIDE_CHAR) {
                    vec2(2. * cell.x, cell.y)
                } else {
                    cell
                },
            );
            let mut fg = color(c.fg, self.light);
            let mut bg = color(c.bg, self.light);
            if c.flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if c.flags.contains(Flags::DIM) {
                fg = fg.gamma_multiply(0.65);
            }
            if content.selection.is_some_and(|s| s.contains(p)) {
                bg = Color32::from_rgb(50, 90, 148);
                fg = Color32::WHITE;
            }
            if bg != base {
                painter.rect_filled(bounds, 0., bg);
            }
            if c.c != ' ' && !c.flags.contains(Flags::HIDDEN) {
                let mut text = c.c.to_string();
                if let Some(marks) = c.zerowidth() {
                    text.extend(marks);
                }
                painter.text(
                    bounds.left_center(),
                    egui::Align2::LEFT_CENTER,
                    text,
                    egui::FontId::new(
                        font.size,
                        crate::style::terminal_face(
                            c.flags.contains(Flags::BOLD),
                            c.flags.contains(Flags::ITALIC),
                        ),
                    ),
                    fg,
                );
            }
            if c.flags.intersects(Flags::UNDERLINE | Flags::STRIKEOUT) {
                let y = if c.flags.contains(Flags::STRIKEOUT) {
                    bounds.center().y
                } else {
                    bounds.bottom() - 1.
                };
                painter.line_segment([pos2(bounds.left(), y), pos2(bounds.right(), y)], (1., fg));
            }
            if p == content.cursor.point
                && keyboard
                && content.mode.contains(TermMode::SHOW_CURSOR)
                && self.writable()
            {
                painter.rect_filled(Rect::from_min_size(origin, vec2(2., cell.y)), 0., fg);
            }
        }
        if let Some((_, y, from, to)) = &self.link_hover {
            let left = rect.min + vec2(*from as f32 * cell.x, (*y + 1) as f32 * cell.y - 1.);
            let right = left + vec2((to - from) as f32 * cell.x, 0.);
            painter.line_segment([left, right], (1., ui.visuals().hyperlink_color));
        }
        response.context_menu(|ui| {
            if ui.button("Find in terminal").clicked() {
                self.find = Some(String::new());
                ui.close();
            }
            if ui.button("Copy selection to this computer").clicked() {
                self.copy(ui.ctx());
                ui.close();
            }
            if ui
                .add_enabled(
                    self.writable(),
                    egui::Button::new("Paste from this computer"),
                )
                .clicked()
            {
                self.paste(ui.ctx());
                ui.close();
            }
        });
    }
    fn event(
        &mut self,
        ctx: &Context,
        event: Event,
        rect: Rect,
        cell: egui::Vec2,
        focused: bool,
        hovered: bool,
    ) {
        let mode = *self.screen.mode();
        let mouse = mode.contains(TermMode::SGR_MOUSE) && mode.intersects(TermMode::MOUSE_MODE);
        let size = self.size;
        let point = |pos: egui::Pos2| {
            let x = ((pos.x - rect.left()) / cell.x)
                .floor()
                .clamp(0., (size.cols - 1) as f32) as i32;
            let y = ((pos.y - rect.top()) / cell.y)
                .floor()
                .clamp(0., (size.rows - 1) as f32) as i32;
            (x, y)
        };
        let graphical = self.graphics.visible();
        // Modifiers go with every report, as xterm sends them: Cellix's Ctrl+click opens what
        // an agent names. Cmd is Ctrl to Cellix, as in its own Desktop view.
        let cellix = self.client;
        let report = |pos, button, down| {
            let mods = ctx.input(|i| i.modifiers);
            let ctrl = mods.ctrl || (cellix && mods.mac_cmd);
            let button = button
                | (i32::from(mods.shift) * 4)
                | (i32::from(mods.alt) * 8)
                | (i32::from(ctrl) * 16);
            let (x, y) = if graphical {
                let pos: egui::Pos2 = pos;
                let local = (pos - rect.min) * (16. / cell.x);
                (local.x.max(0.) as i32, local.y.max(0.) as i32)
            } else {
                point(pos)
            };
            format!(
                "\x1b[<{button};{};{}{}",
                x + 1,
                y + 1,
                if down { 'M' } else { 'm' }
            )
            .into_bytes()
        };
        match event {
            Event::Copy if focused => self.copy(ctx),
            Event::Cut if focused && self.client => self.request_copy(b"\x18"),
            Event::Key {
                key: egui::Key::Paste,
                pressed: true,
                ..
            } if focused => self.paste(ctx),
            Event::Paste(text) if focused => {
                // A Finder copy's text is only the files' names: what's pasted is the files.
                let files = if self.client && self.paste_events.on {
                    pictures::copied_files()
                } else {
                    Vec::new()
                };
                self.paste_copied(if files.is_empty() {
                    pictures::Copied::Text(text)
                } else {
                    pictures::Copied::Files(files)
                });
            }
            Event::PasteImage(image) if focused => {
                // Read again for its exact bytes; what egui read is the fallback.
                let picture = pictures::copied_picture().or_else(|| pictures::from_image(&image));
                match picture {
                    Some(picture) => self.paste_pictures(vec![picture]),
                    None => {
                        self.warning = Some("The picture on the clipboard couldn't be read".into());
                    }
                }
            }
            Event::Ime(egui::ImeEvent::Commit(s)) | Event::Text(s) if focused => {
                self.input(s.into_bytes())
            }
            Event::Key {
                key,
                modifiers,
                pressed: true,
                ..
            } if focused => {
                if !self.client && (modifiers.command || modifiers.ctrl || modifiers.mac_cmd) {
                    let zoom = match key {
                        Key::Plus | Key::Equals => Some((self.shell_zoom + 10).min(300)),
                        Key::Minus => Some((self.shell_zoom - 10).max(50)),
                        Key::Num0 => Some(100),
                        _ => None,
                    };
                    if let Some(zoom) = zoom {
                        self.shell_zoom = zoom;
                        ctx.request_repaint();
                        return;
                    }
                }
                if let Some(data) = terminal_key(
                    key,
                    modifiers,
                    mode,
                    self.client && self.recovery.input_enabled(),
                ) {
                    self.input(data);
                }
            }
            // Ctrl+click or Cmd+click on a link in a plain shell opens it, as in Cellix's own
            // terminals and VS Code's.
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers,
            } if hovered
                && rect.contains(pos)
                && (modifiers.ctrl || modifiers.mac_cmd)
                && self.link_under(point(pos)).is_some() =>
            {
                self.opened = self.link_under(point(pos)).map(|(link, ..)| link);
                ctx.request_repaint();
            }
            Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            } if hovered && rect.contains(pos) => {
                if pressed {
                    // What Paste from Clipboard's read without a password is answered by.
                    self.paste_events.pressed = Some(std::time::Instant::now());
                }
                if mouse
                    && (!modifiers.shift || self.graphics.visible())
                    && self.recovery.input_enabled()
                {
                    let b = match button {
                        PointerButton::Primary => 0,
                        PointerButton::Middle => 1,
                        PointerButton::Secondary => 2,
                        _ => return,
                    };
                    self.send(report(pos, b, pressed));
                } else if pressed && button == PointerButton::Primary {
                    let (x, y) = point(pos);
                    let p = Point::new(
                        alacritty_terminal::index::Line(
                            y - self.screen.grid().display_offset() as i32,
                        ),
                        alacritty_terminal::index::Column(x as usize),
                    );
                    self.screen.selection =
                        Some(Selection::new(SelectionType::Simple, p, Side::Left));
                }
            }
            Event::PointerMoved(pos) if hovered => {
                let held = ctx.input(|i| i.modifiers.ctrl || i.modifiers.mac_cmd);
                self.link_hover = held.then(|| self.link_under(point(pos))).flatten();
                let (down, shift) = ctx.input(|i| (i.pointer.primary_down(), i.modifiers.shift));
                if mouse
                    && (!shift || self.graphics.visible())
                    && self.recovery.input_enabled()
                    && (mode.contains(TermMode::MOUSE_MOTION)
                        || down && mode.contains(TermMode::MOUSE_DRAG))
                {
                    self.send(report(pos, if down { 32 } else { 35 }, true));
                } else if down {
                    let (x, y) = point(pos);
                    let p = Point::new(
                        alacritty_terminal::index::Line(
                            y - self.screen.grid().display_offset() as i32,
                        ),
                        alacritty_terminal::index::Column(x as usize),
                    );
                    if let Some(selection) = &mut self.screen.selection {
                        selection.update(p, Side::Right);
                    }
                }
            }
            // In a plain shell, Ctrl or Cmd shows the link under the pointer, or stops showing it.
            Event::ModifiersChanged(m) if hovered && !self.client => {
                self.link_hover = ctx
                    .input(|i| i.pointer.hover_pos())
                    .filter(|pos| rect.contains(*pos) && (m.ctrl || m.mac_cmd))
                    .and_then(|pos| self.link_under(point(pos)));
            }
            // Ctrl or Cmd held or let go where the pointer stands: Cellix hears it with the
            // pointer, so a link under it takes the hand without a move.
            Event::ModifiersChanged(_)
                if hovered
                    && self.client
                    && mouse
                    && mode.contains(TermMode::MOUSE_MOTION)
                    && self.recovery.input_enabled() =>
            {
                if let Some(pos) = ctx.input(|i| i.pointer.hover_pos())
                    && rect.contains(pos)
                {
                    self.send(report(pos, 35, true));
                }
            }
            Event::MouseWheel {
                unit,
                delta,
                modifiers,
                ..
            } if hovered => {
                self.wheel += delta.y
                    * match unit {
                        egui::MouseWheelUnit::Point => 1. / cell.y,
                        egui::MouseWheelUnit::Line => 1.,
                        egui::MouseWheelUnit::Page => self.size.rows as f32,
                    };
                let lines = self.wheel.trunc() as i32;
                self.wheel -= lines as f32;
                if mouse && !modifiers.shift && self.recovery.input_enabled() {
                    if let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) {
                        for _ in 0..lines.unsigned_abs().min(64) {
                            self.send(report(pos, if lines > 0 { 64 } else { 65 }, true));
                        }
                    }
                } else {
                    self.screen.scroll_display(Scroll::Delta(lines));
                }
            }
            _ => {}
        }
    }
}

// The graphical client renders 16 by 36 physical pixels per cell at 2x.
// Fit the same JetBrains Mono advance in the dock, including at fractional zoom.
/// A terminal cell's size in points at font `size`.
fn shell_geometry(area: egui::Vec2, cell: egui::Vec2) -> PtySize {
    PtySize {
        cols: (area.x / cell.x).clamp(2., 1000.) as u16,
        rows: (area.y / cell.y).clamp(1., 500.) as u16,
        pixel_width: area.x as u16,
        pixel_height: area.y as u16,
    }
}

fn cell_size(size: f32) -> egui::Vec2 {
    vec2(8., 18.) * (size.clamp(8., 64.) / 15.)
}

fn workspace_metrics(ui: &Ui, size: f32) -> (egui::FontId, egui::Vec2) {
    let cell = cell_size(size);
    let probe = egui::FontId::monospace(30.);
    let width = ui.fonts_mut(|f| f.glyph_width(&probe, 'M')).max(1.);
    (egui::FontId::monospace(cell.x * probe.size / width), cell)
}

/// A live PTY has to resize when Settings covers it. Waiting for the
/// terminal widget's next draw leaves a running program at the old width.
#[test]
#[cfg_attr(not(unix), ignore = "uses a Unix PTY")]
fn a_hidden_shell_takes_font_and_interface_changes_live() {
    #[cfg(unix)]
    {
        let home = tempfile::tempdir().unwrap();
        let log = home.path().join("sizes");
        let mut term = Terminal::new(Profile::Custom {
            executable: "/bin/sh".into(),
            args: vec!["-c".into(),
                r#"report() { echo "$$ $(stty size)" >> "$1"; }; trap 'report "$1"' WINCH; report "$1"; while :; do read line || :; done"#.into(),
                "shell".into(), log.to_string_lossy().into_owned()],
        }, None);
        term.recovery.confirm_custom();
        let ctx = Context::default();
        crate::style::install(&ctx);
        let mut library = crate::Library::default();
        let paint = |term: &mut Terminal, library: &crate::Library| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1080., 640.))),
                    ..Default::default()
                },
                |ui| term.show(ui, library.appearance.terminal_size()),
            );
            out.textures_delta.clear();
        };
        let wait = |term: &mut Terminal| {
            let want = format!(" {} {}", term.size.rows, term.size.cols);
            let until = std::time::Instant::now() + Duration::from_secs(8);
            loop {
                term.tick(&ctx);
                let lines = std::fs::read_to_string(&log).unwrap_or_default();
                if let Some(pid) = lines
                    .lines()
                    .last()
                    .and_then(|line| line.strip_suffix(&want))
                {
                    break pid.to_owned();
                }
                assert!(
                    std::time::Instant::now() < until,
                    "expected {want}, saw {lines:?}"
                );
                thread::sleep(Duration::from_millis(10));
            }
        };
        term.configure(&library);
        paint(&mut term, &library);
        let pid = wait(&mut term);
        let first = term.size;
        library.appearance.font.points = 18;
        term.configure(&library);
        assert!(term.size.cols < first.cols && term.size.rows < first.rows);
        assert_eq!(wait(&mut term), pid);
        let second = term.size;
        library.appearance.interface_size = 125;
        term.configure(&library);
        assert!(term.size.cols < second.cols && term.size.rows < second.rows);
        assert_eq!(wait(&mut term), pid);
        let third = term.size;
        for key in [Key::Plus, Key::Num0] {
            term.event(
                &ctx,
                Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::CTRL,
                },
                Rect::EVERYTHING,
                vec2(8., 18.),
                true,
                false,
            );
            paint(&mut term, &library);
            assert_eq!(wait(&mut term), pid);
            if key == Key::Plus {
                assert!(term.size.cols < third.cols && term.size.rows < third.rows);
            } else {
                assert_eq!(term.size, third);
            }
        }
        term.disconnect();
    }
}

/// Files copied here and pasted with 'Draw Cellix directly' off, where Cellix gets them as text:
/// a line break in one's name is never an Enter, nor another file's name without it. None of the
/// lot goes, not a byte, and the banner says why; a lot without one goes as before (#324).
#[test]
#[cfg_attr(not(unix), ignore = "uses a Unix PTY")]
fn a_line_break_in_a_copied_files_name_reaches_no_cellix_as_text() {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let (executable, log) = (dir.path().join("cellix"), dir.path().join("heard"));
        let script = format!(
            "#!/bin/sh\ncd '{}'\nstty raw -echo\n\
             printf '\\033]777;cellix;1;ready;1234567890abcdef1234567890abcdef\\033\\\\'\n\
             printf '\\033]777;cellix;1;inbox;[]\\033\\\\'\nexec cat > heard\n",
            dir.path().display()
        );
        std::fs::write(&executable, script).unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
        let profile = Profile::Local {
            executable,
            directory: dir.path().to_owned(),
            theme: "dark".into(),
        };
        let mut term = Terminal::configured(profile, None, false, None);
        assert!(term.local && term.view.is_none());
        let ctx = Context::default();
        let end = std::time::Instant::now() + Duration::from_secs(30);
        let wait = |term: &mut Terminal, until: &dyn Fn(&Terminal) -> bool| {
            while !until(term) {
                term.tick(&ctx);
                assert!(
                    std::time::Instant::now() < end,
                    "{} {:?}",
                    term.diagnostics(),
                    std::fs::read_to_string(&log)
                );
                thread::sleep(Duration::from_millis(10));
            }
        };
        let heard =
            |words: &str| std::fs::read_to_string(&log).is_ok_and(|heard| heard.ends_with(words));
        wait(&mut term, &|term| term.live());
        term.paste_copied(pictures::Copied::Text("draft".into()));
        wait(&mut term, &|_| heard("draft"));
        let good = dir.path().join("two words.txt");
        for name in ["a\nb.txt", "a\rb.txt", "a\tb.txt", "a\u{3}b.txt"] {
            term.warning = None;
            let files = vec![good.clone(), dir.path().join(name)];
            pictures::CLIPBOARD.with(|c| c.borrow_mut().0 = files);
            term.paste(&ctx);
            let said = term.warning.clone().unwrap_or_default();
            assert!(said.starts_with("Not pasted"), "{name:?}: {said}");
        }
        term.warning = None;
        pictures::CLIPBOARD.with(|c| c.borrow_mut().0 = vec![good.clone()]);
        term.paste(&ctx);
        assert_eq!(term.warning, None);
        let good = pictures::shell_escaped(&good.display().to_string());
        wait(&mut term, &|_| heard(&format!("draft{good}")));
        term.disconnect();
    }
}

#[test]
fn editor_and_shell_share_a_character_grid() {
    let ctx = egui::Context::default();
    crate::style::install(&ctx);
    let mut output = ctx.run_ui(Default::default(), |ui| {
        for size in [10., 15., 22.5, 30.] {
            let (font, cell) = workspace_metrics(ui, size);
            assert_eq!(cell, vec2(8., 18.) * (size / 15.));
            let advance = ui.fonts_mut(|f| f.glyph_width(&font, 'M'));
            assert!((cell.x - advance).abs() < 0.6, "{cell:?} {advance}");
        }
    });
    output.textures_delta.clear();
}

fn paste_bytes(s: &str, bracketed: bool) -> Vec<u8> {
    let s = s
        .replace(['\x1b', '\u{9b}', '\0'], "")
        .replace("\r\n", "\n");
    if bracketed {
        format!("\x1b[200~{s}\x1b[201~").into_bytes()
    } else {
        s.replace('\n', "\r").into_bytes()
    }
}

fn terminal_key(key: Key, m: Modifiers, mode: TermMode, client: bool) -> Option<Vec<u8>> {
    // Reserve the Desktop quit and Compass commands for their UI actions.
    if client && m.alt && m.shift && m.ctrl && matches!(key, Key::Q | Key::K | Key::G | Key::U) {
        return None;
    }
    // Cellix already handles Ctrl+U in editors and prompts. Shells and
    // agents receive their own line-kill binding through the same PTY.
    if key == Key::Backspace && m.mac_cmd && !m.ctrl && !m.alt && !m.shift {
        return Some(vec![0x15]);
    }
    if m.mac_cmd && !m.ctrl && !m.alt {
        let (arrow, end, ctrl) = match key {
            Key::ArrowLeft => ('D', Key::Home, false),
            Key::ArrowRight => ('C', Key::End, false),
            Key::ArrowUp => ('A', Key::Home, true),
            Key::ArrowDown => ('B', Key::End, true),
            _ => return None,
        };
        if client {
            // Kitty's Super bit keeps Command distinct from Ctrl+arrow.
            let number = 9 + u8::from(m.shift);
            return Some(format!("\x1b[1;{number}{arrow}").into_bytes());
        }
        if !ctrl && !m.shift && !mode.contains(TermMode::ALT_SCREEN) {
            return Some(vec![if end == Key::Home { 1 } else { 5 }]);
        }
        return key_bytes(
            end,
            Modifiers {
                ctrl,
                shift: m.shift,
                ..Modifiers::NONE
            },
            mode.contains(TermMode::APP_CURSOR),
        );
    }
    // Let Cellix route the physical chord to its editor or inner terminal. In
    // particular, ESC b/f here would look like an editor shortcut instead.
    if client && !m.mac_cmd && key == Key::Backspace && (m.alt || m.ctrl) {
        return Some(format!("\x1b[127;{}u", modifier_number(m)).into_bytes());
    }
    // Readline and ZLE use Meta-b/f and Meta-DEL. Full-screen applications
    // need the original modified arrow keys; APP_CURSOR alone is also set by ZLE.
    if !client && m.alt && !m.ctrl && !m.shift && !m.mac_cmd {
        match key {
            Key::ArrowLeft if !mode.contains(TermMode::ALT_SCREEN) => {
                return Some(b"\x1bb".to_vec());
            }
            Key::ArrowRight if !mode.contains(TermMode::ALT_SCREEN) => {
                return Some(b"\x1bf".to_vec());
            }
            Key::Backspace => return Some(b"\x1b\x7f".to_vec()),
            _ => {}
        }
    }

    // Preserve Shift on client commands such as Ctrl+Shift+P. Interactive
    // shells retain their traditional Ctrl-letter encoding.
    if client && m.ctrl && m.shift && !m.alt && !m.mac_cmd && key.name().len() == 1 {
        return Some(
            format!("\x1b[{};6u", key.name().as_bytes()[0].to_ascii_lowercase()).into_bytes(),
        );
    }
    key_bytes(key, m, mode.contains(TermMode::APP_CURSOR))
}

fn modifier_number(m: Modifiers) -> u8 {
    1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.ctrl)
}

fn key_bytes(key: Key, m: Modifiers, application: bool) -> Option<Vec<u8>> {
    if m.mac_cmd {
        return None;
    }
    if m.ctrl && m.alt && key.name().len() == 1 {
        let c = key.name().to_ascii_lowercase().as_bytes()[0];
        let modifier = if m.shift { 8 } else { 7 };
        return Some(format!("\x1b[{c};{modifier}u").into_bytes());
    }
    if m.ctrl && key.name().len() == 1 {
        let c = key.name().as_bytes()[0].to_ascii_uppercase();
        if (64..=95).contains(&c) {
            return Some(vec![c & 31]);
        }
    }
    let code = match key {
        Key::Enter => "\r",
        Key::Escape => "\x1b",
        Key::Tab if m.shift => "\x1b[Z",
        Key::Tab => "\t",
        Key::Backspace => "\x7f",
        Key::ArrowUp => "A",
        Key::ArrowDown => "B",
        Key::ArrowRight => "C",
        Key::ArrowLeft => "D",
        Key::Home => "H",
        Key::End => "F",
        Key::Delete => "\x1b[3~",
        Key::Insert => "\x1b[2~",
        Key::PageUp => "\x1b[5~",
        Key::PageDown => "\x1b[6~",
        Key::F1 => "\x1bOP",
        Key::F2 => "\x1bOQ",
        Key::F3 => "\x1bOR",
        Key::F4 => "\x1bOS",
        Key::F5 => "\x1b[15~",
        Key::F6 => "\x1b[17~",
        Key::F7 => "\x1b[18~",
        Key::F8 => "\x1b[19~",
        Key::F9 => "\x1b[20~",
        Key::F10 => "\x1b[21~",
        Key::F11 => "\x1b[23~",
        Key::F12 => "\x1b[24~",
        Key::Space if m.ctrl => "\0",
        _ => return None,
    };
    if code.as_bytes()[0].is_ascii_uppercase() {
        let modifier = modifier_number(m);
        return Some(
            if modifier > 1 {
                format!("\x1b[1;{modifier}{code}")
            } else {
                format!("\x1b{}{code}", if application { 'O' } else { '[' })
            }
            .into_bytes(),
        );
    }
    Some(code.as_bytes().to_vec())
}

/// Space around a notice row, so it clears the bar above and the grid below.
const BANNER_GAP: f32 = 8.;

/// Height of a notice's buttons: the top bar's tile height, so a notice row
/// keeps the bar's rhythm.
const BANNER_BUTTON_H: f32 = 24.;

/// The height of a notice's buttons now: a Cellix list's pill where a client is drawn (so
/// Cancel and Open are one shape), else the bar's tile height.
fn notice_button_h(_ui: &Ui) -> f32 {
    NOTICE_PILL.get().map_or(BANNER_BUTTON_H, |h| h.max(14.))
}

thread_local! {
    /// The pill's height in points, set as a terminal's notices are drawn (the interface
    /// draws on one thread); `Id::unique` makes a new id each call, so it can't be kept in
    /// egui's memory.
    static NOTICE_PILL: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) };
}

/// Padding inside a notice's sides: 16 points, so its words start where
/// Cellix's first column of icons and headings does under it.
const BANNER_PAD: i8 = 16;

/// How far inside its grid's right edge Cellix ends its sheets (measured: 6
/// points), so a notice over a client ends where the sheet under it does.
const CELLIX_SHEET_INSET: f32 = 6.;

/// A notice's sides stand on the sheet's own lines, not 6 points from them: two lines that
/// close read as one, and the 8 px rule keeps a line off a line.
const BANNER_EDGE: f32 = 3.;

/// One notice row: a sheet-coloured box whose sides line up with what's under
/// it (`inset` from the pane's left and right), its contents on one centred line.
fn banner_frame(ui: &mut Ui, dark: bool, inset: (f32, f32), add: &mut dyn FnMut(&mut Ui)) {
    let fill = if dark {
        Color32::from_rgb(34, 36, 43)
    } else {
        ui.visuals().window_fill
    };
    egui::Frame::NONE
        .fill(fill)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(BANNER_PAD, 8))
        .outer_margin(egui::Margin {
            left: inset.0 as i8,
            right: inset.1 as i8,
            ..Default::default()
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let tall = notice_button_h(ui);
            ui.spacing_mut().interact_size.y = tall;
            // A button as tall as a Ports pill (17 points) has no room for 3 above and below.
            ui.spacing_mut().button_padding = vec2(12., if tall < 22. { 0.5 } else { 3. });
            ui.horizontal(|ui| add(ui));
        });
}

/// What Restart Workspace Server came to, as the workspace's banner says it (#116).
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Restart {
    Running,
    /// What the restart said came of it: what was lost, what kept running.
    Done(String),
    /// Why it couldn't, the command that does it on the workspace's machine, and where it's
    /// run: "in a terminal", or "on" the machine.
    Failed {
        reason: String,
        command: String,
        on: String,
    },
}

/// A notice's words, cut short to fit, then its actions at the row's end, as
/// VS Code's banners read. With more than one action, the first is the
/// filled, primary one. Returns the index of the action pressed.
fn notice(ui: &mut Ui, message: &str, actions: &[&str]) -> Option<usize> {
    let mut pressed = None;
    egui::Sides::new().shrink_left().truncate().show(
        ui,
        |ui| ui.label(message),
        |ui| {
            // Laid out from the right: the last action first, so they read in order.
            for (i, action) in actions.iter().enumerate().rev() {
                let button = if i == 0 && actions.len() > 1 {
                    egui::Button::new(
                        egui::RichText::new(*action)
                            .color(ui.visuals().panel_fill)
                            .strong(),
                    )
                    .fill(ui.visuals().hyperlink_color)
                    .stroke(egui::Stroke::NONE)
                } else {
                    egui::Button::new(*action)
                };
                // The pill the Ports tab's Open and Stop are: one button shape in Desktop.
                let button = button.corner_radius(notice_button_h(ui) / 2.);
                if ui.add(button).clicked() {
                    pressed = Some(i);
                }
            }
        },
    );
    pressed
}

/// What a clipboard-write notice says: who asked and the start of the text.
fn offered_message(client: bool, text: &str) -> String {
    const SHOWN: usize = 40;
    let first: String = text
        .trim()
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(SHOWN)
        .collect();
    let cut = text.trim().chars().count() > first.chars().count();
    let who = if client {
        "Cellix"
    } else {
        "A program in this terminal"
    };
    format!(
        "{who} asked to copy “{first}{}” to this computer's clipboard",
        if cut { "…" } else { "" }
    )
}

/// Padding round a plain shell's grid, in the terminal's own ground.
const SHELL_PAD: egui::Vec2 = vec2(10., 6.);

/// Space Desktop keeps round a Cellix client on every side, as a terminal's
/// window padding does, so its panes clear the bar and the sidebar.
const CLIENT_GAP: f32 = 8.;

/// How far over the pane's foot Cellix's rows reach. Its status row stands on the
/// frame in the middle of what's under its sheets, so it needs no margin of its own
/// there; these 4 points set its words level with the sidebar's foot row.
const CLIENT_FOOT: f32 = 4.;

/// How far a client's grid stands from each side, `len` points apart:
/// CLIENT_GAP, and half of what whole cells of `unit` leave over, so it stands
/// centred (Ghostty's window-padding-balance), in whole points to stay on pixels.
fn client_margin(len: f32, unit: f32) -> f32 {
    let inner = (len - 2. * CLIENT_GAP).max(0.);
    CLIENT_GAP + (inner % unit.max(1.) / 2.).floor()
}

/// What whole rows of `cell_y` leave over in a client `height` points tall,
/// in whole points. It goes under the grid, and Cellix's own rows take it.
fn client_spare(height: f32, cell_y: f32) -> f32 {
    ((height - 2. * CLIENT_GAP).max(0.) % cell_y.max(1.)).floor()
}

/// The rect a client's grid takes in `outer`: CLIENT_GAP above, an even
/// margin each side, and CLIENT_GAP plus `client_spare` under it.
fn client_area(outer: Rect, cell: egui::Vec2) -> Rect {
    // From a whole point, so Cellix's tiles land on whole pixels at any scale.
    let start = outer.min.ceil();
    let side = client_margin(outer.max.x - start.x, cell.x);
    let bottom = CLIENT_GAP + client_spare(outer.max.y - start.y, cell.y);
    let min = (start + vec2(side, CLIENT_GAP)).min(outer.max);
    Rect::from_min_max(min, (outer.max - vec2(side, bottom)).max(min))
}

fn color(c: Color, light: bool) -> Color32 {
    match c {
        Color::Spec(rgb) => Color32::from_rgb(rgb.r, rgb.g, rgb.b),
        Color::Indexed(n) => palette(n as usize, light),
        Color::Named(NamedColor::Background) => palette(257, light),
        Color::Named(n) => palette(n as usize, light),
    }
}
fn palette(i: usize, light: bool) -> Color32 {
    const BASIC: [u32; 16] = [
        0x1b1d22, 0xc54c53, 0x459655, 0xcc9528, 0x437dd7, 0xa36acc, 0x26a6a6, 0xcacdd4, 0x747780,
        0xf57881, 0x8cd497, 0xffd171, 0x80b6ff, 0xd4a0f4, 0x7dd6de, 0xffffff,
    ];
    match i {
        0..=15 => {
            let v = BASIC[i];
            Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
        }
        16..=231 => {
            let n = i - 16;
            let tone = |i: usize| [0, 95, 135, 175, 215, 255][i % 6];
            Color32::from_rgb(tone(n / 36), tone(n / 6), tone(n))
        }
        232..=255 => Color32::from_gray(8 + (i - 232) as u8 * 10),
        257 if light => Color32::from_rgb(255, 255, 255),
        257 => Color32::from_rgb(34, 36, 43),
        _ if light => Color32::from_rgb(34, 37, 54),
        _ => Color32::from_rgb(229, 229, 237),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A terminal of `script`'s, in `dir`, as a tab starts its client.
    #[cfg(unix)]
    fn started(dir: &std::path::Path, script: &str) -> Pty {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]).current_dir(dir);
        let size = PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        };
        Pty::start(command, 0, size, false).unwrap()
    }

    /// Waits up to `most` for `until`.
    #[cfg(unix)]
    fn within(most: std::time::Duration, until: impl Fn() -> bool) -> bool {
        let deadline = std::time::Instant::now() + most;
        while std::time::Instant::now() < deadline {
            if until() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        until()
    }

    /// Ends the group of the client whose pid `file` holds, as the test ends, passed or not:
    /// its own session, which this test started.
    #[cfg(unix)]
    struct EndsClient(std::path::PathBuf);

    #[cfg(unix)]
    impl Drop for EndsClient {
        fn drop(&mut self) {
            let pid = std::fs::read_to_string(&self.0).unwrap_or_default();
            if let Ok(pid) = pid.trim().parse::<i32>()
                && pid > 1
            {
                // SAFETY: only a signal, to the group of the shell this test started.
                unsafe {
                    libc::killpg(pid, libc::SIGKILL);
                }
            }
        }
    }

    /// A client hung up as its tab goes, with a screen still to write, writes it and ends.
    /// Desktop's Compass test left clients for 30 s whose stop waited on a write to a terminal
    /// that nothing read any more but was still open (#174).
    #[cfg(unix)]
    #[test]
    fn a_client_hung_up_as_its_tab_goes_can_write_its_way_out() {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let (ready, gone) = (dir.path().join("ready"), dir.path().join("gone"));
        // Hung up, it writes far more than a terminal holds, then says it ended.
        let script = format!(
            "trap 'head -c 4000000 /dev/zero; touch {gone}; exit 0' HUP; echo $$ > {ready}; \
             while :; do sleep 0.05; done",
            gone = gone.display(),
            ready = ready.display(),
        );
        let _ends = EndsClient(ready.clone());
        let pty = started(dir.path(), &script);
        assert!(
            within(std::time::Duration::from_secs(10), || ready.exists()),
            "the client never started"
        );
        drop(pty);
        assert!(
            within(std::time::Duration::from_secs(5), || gone.exists()),
            "the client still waits on a terminal nothing reads"
        );
    }

    /// One that never ends is read only for a while once its tab is gone, then left as
    /// before: no thread reads its terminal for ever.
    #[cfg(unix)]
    #[test]
    fn a_client_that_never_ends_is_read_only_for_a_while() {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let ready = dir.path().join("ready");
        // It takes no notice of the hang-up, and writes for as long as it's let.
        let script = format!("trap '' HUP; echo $$ > {}; exec yes", ready.display());
        let _ends = EndsClient(ready.clone());
        let pty = started(dir.path(), &script);
        assert!(
            within(std::time::Duration::from_secs(10), || ready.exists()),
            "the client never started"
        );
        let reading = pty.reading.clone();
        drop(pty);
        assert!(
            reading.load(std::sync::atomic::Ordering::SeqCst),
            "what it writes isn't read on"
        );
        assert!(
            within(READ_OUT + std::time::Duration::from_secs(3), || {
                !reading.load(std::sync::atomic::Ordering::SeqCst)
            }),
            "its terminal is still read"
        );
    }
    #[test]
    fn paste_cannot_end_the_bracket_and_inject_a_second_command() {
        assert_eq!(
            paste_bytes("echo a\r\n\x1b[201~echo b", true),
            b"\x1b[200~echo a\n[201~echo b\x1b[201~"
        );
    }
    #[test]
    fn notifications_survive_fragmentation_and_clear_on_empty_snapshot() {
        let mut inbox = Snapshot::default();
        let bytes=b"\x1b]777;cellix;1;inbox;[{\"id\":\"0123456789abcdef\",\"kind\":\"Plan\",\"title\":\"Review\",\"needs\":true,\"age\":1}]\x1b\\";
        for chunk in bytes.chunks(3) {
            inbox.receive(chunk);
        }
        assert_eq!(inbox.items[0].title, "Review");
        inbox.receive(b"\x1b]777;cellix;1;inbox;[]\x1b\\");
        assert!(inbox.items.is_empty());
    }
    #[test]
    fn shell_keys_and_application_cursor() {
        assert_eq!(key_bytes(Key::C, Modifiers::CTRL, false), Some(vec![3]));
        assert_eq!(
            key_bytes(Key::ArrowUp, Modifiers::NONE, true).unwrap(),
            b"\x1bOA"
        );
    }
    #[cfg(unix)]
    #[test]
    fn a_real_shell_draws_text_in_the_terminal() {
        let mut t = Terminal::new(
            Profile::Custom {
                executable: "/bin/sh".into(),
                args: vec!["-c".into(), "printf 'hello world'".into()],
            },
            None,
        );
        let ctx = Context::default();
        for _ in 0..200 {
            t.tick(&ctx);
            if t.session.is_none() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let text: String = t
            .screen
            .renderable_content()
            .display_iter
            .map(|c| c.cell.c)
            .collect();
        assert!(text.contains("hello world"));
        t.find = Some("world".into());
        t.search(false);
        assert_eq!(t.screen.selection_to_string().as_deref(), Some("world"));
        t.find = Some("w.rld".into());
        t.search(true);
        assert!(!t.found);
    }

    /// A pty hands over about a kilobyte per read, so a Cellix frame is hundreds of
    /// messages. The UI used to take 32 a frame, which held a divider drag a second
    /// behind the pointer: one tick must now take a whole frame's worth.
    #[cfg(unix)]
    #[test]
    fn one_tick_takes_in_a_whole_frame_of_small_reads() {
        let mut t = Terminal::new(
            Profile::Custom {
                executable: "/bin/sh".into(),
                args: vec!["-c".into(), "sleep 30".into()],
            },
            None,
        );
        let ctx = Context::default();
        let (send, receive) = mpsc::sync_channel(OUTPUT_QUEUE);
        let Some(Session::Direct(pty)) = t.session.as_mut() else {
            panic!("a local shell runs on a direct pty");
        };
        pty.output = receive;
        for n in 0..300 {
            send.send(Output::Data(format!("row {n}\r\n").into_bytes()))
                .unwrap();
        }
        send.send(Output::Data(b"END-OF-FRAME".to_vec())).unwrap();
        let mut ticks = 0;
        let text = |t: &Terminal| -> String {
            t.screen
                .renderable_content()
                .display_iter
                .map(|c| c.cell.c)
                .collect()
        };
        while !text(&t).contains("END-OF-FRAME") && ticks < 20 {
            t.tick(&ctx);
            ticks += 1;
        }
        t.disconnect();
        assert!(
            ticks <= 3,
            "301 messages took {ticks} ticks; 32 a tick would take 10"
        );
    }
}

#[test]
fn client_grid_keeps_even_sides_and_its_status_row_level_with_the_sidebar_foot() {
    let cell = vec2(8., 18.);
    for size in [vec2(800., 500.), vec2(803., 517.), vec2(1287., 1264.)] {
        let outer = Rect::from_min_size(pos2(253., 36.), size);
        let area = client_area(outer, cell);
        let (left, right) = (area.min.x - outer.min.x, outer.max.x - area.max.x);
        let top = area.min.y - outer.min.y;
        // At least CLIENT_GAP everywhere, in whole points, and never as much
        // as a whole cell more.
        let bottom = outer.max.y - area.max.y;
        for (gap, unit) in [(left, cell.x), (right, cell.x), (bottom, cell.y)] {
            assert!(
                gap >= CLIENT_GAP && gap < CLIENT_GAP + unit,
                "{size:?}: {area:?}"
            );
            assert_eq!(gap, gap.round(), "whole points: {area:?}");
        }
        // The top is CLIENT_GAP whatever the height, the sides match, and what
        // rows leave over is under the grid, as the sidebar's foot reckons it.
        assert_eq!(top, CLIENT_GAP, "{size:?}: {area:?}");
        assert_eq!(left, right, "{area:?}");
        assert_eq!(
            bottom,
            CLIENT_GAP + client_spare(size.y, cell.y),
            "{area:?}"
        );
        // Whole cells fill what's left but for rounding.
        let cols = (area.width() / cell.x).floor();
        assert!(area.width() - cols * cell.x < 2., "{area:?}");
        let rows = (area.height() / cell.y).floor();
        assert!(area.height() - rows * cell.y < 1., "{area:?}");
    }
}

#[test]
fn a_clipboard_notice_says_who_asked_and_what() {
    assert_eq!(
        offered_message(true, "cd ~/dev/orchard"),
        "Cellix asked to copy “cd ~/dev/orchard” to this computer's clipboard"
    );
    let long = offered_message(false, &format!("{}\nsecond line", "x".repeat(60)));
    assert!(long.starts_with("A program in this terminal asked to copy “xxxx"));
    assert!(long.contains(&format!("{}…”", "x".repeat(40))), "{long}");
    assert!(offered_message(false, "two\nlines").contains("“two…”"));
    assert!(!offered_message(false, "a\x1b[31mb").contains('\x1b'));
}

/// A Local workspace a test opens keeps its sessions in a cache of the test's own, and a host
/// it starts is named for the test and ends with it (`start_tests` has the body).
#[test]
#[cfg(unix)]
#[cfg_attr(not(feature = "cli-smoke"), ignore = "needs the built CLI")]
fn a_test_workspace_keeps_a_cache_of_its_own_and_its_host_ends_with_the_test() {
    #[cfg(feature = "cli-smoke")]
    start_tests::a_test_workspace_keeps_its_own_cache();
}

#[test]
#[cfg(all(unix, feature = "cli-smoke"))]
fn desktop_pixels_render_resize_and_copy_the_file_opened_by_mouse() {
    let dir = tempfile::tempdir().unwrap();
    let cli = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../target/debug/cellix")
        .canonicalize()
        .unwrap();
    std::fs::write(dir.path().join("proof.txt"), "desktop selection proof").unwrap();
    let _served = crate::tests::Served::new(&cli, &[dir.path()]);
    // Cellix writes what it has on its screen beside it, to know by when the file is open.
    let notes = tempfile::tempdir().unwrap();
    let shown = notes.path().join("screen.txt");
    let executable = notes.path().join("cellix");
    let script = format!(
        "#!/bin/sh\nCELLIX_SCREEN_TEXT='{}' exec '{}' \"$@\"\n",
        shown.display(),
        cli.display()
    );
    std::fs::write(&executable, script).unwrap();
    let runs = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&executable, runs).unwrap();
    let mut term = Terminal::with_pixels(
        Profile::Local {
            executable,
            directory: dir.path().to_owned(),
            theme: "dark".into(),
        },
        None,
        true,
    );
    let ctx = Context::default();
    let mut pressed = false;
    for width in [1024., 850., 1050.] {
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 600. + 2. * CLIENT_GAP));
        // `show` hands events the grid's own rect, inside the margin round a client.
        // Cellix's last tile reaches a column past it, under the clip.
        let area = client_area(screen, vec2(8., 18.));
        let mut rendered = false;
        for _ in 0..180 {
            term.tick(&ctx);
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| term.show(ui, 15.));
            if term.live() && term.graphics.visible() && out.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Mesh(mesh) if mesh.vertices.iter().any(|v| (v.pos.x-area.max.x).abs()<12.))) {
                rendered=true;
            }
            out.textures_delta.clear();
            if rendered {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(rendered, "{width}: {}", term.diagnostics());
        if !pressed {
            // The first file row is the fourth, after the toolbar, a gap and the
            // workspace heading. 96 points (192 lattice pixels) is in it for any
            // row from 48 to 64 pixels, which fitting rows to the pane can give.
            for down in [true, false] {
                term.event(
                    &ctx,
                    Event::PointerButton {
                        pos: area.min + vec2(63., 96.),
                        button: PointerButton::Primary,
                        pressed: down,
                        modifiers: Modifiers::NONE,
                    },
                    area,
                    vec2(8., 18.),
                    true,
                    true,
                );
            }
            pressed = true;
            // One press on a window that keeps its size counts. A size set right behind it
            // refuses it, as it's meant to (#316), where Cellix reads the two together: on a
            // slow machine it did each time, and no file was open to copy (to-do #341).
            let until = std::time::Instant::now() + Duration::from_secs(30);
            loop {
                term.tick(&ctx);
                let text = std::fs::read_to_string(&shown).unwrap_or_default();
                if text.contains("desktop selection proof") {
                    break;
                }
                assert!(
                    std::time::Instant::now() < until,
                    "the press opened nothing:\n{text}\n{}",
                    term.diagnostics()
                );
                thread::sleep(Duration::from_millis(20));
            }
        }
    }
    term.send(vec![1]);
    term.copy(&ctx);
    let mut copied = None;
    for _ in 0..100 {
        term.tick(&ctx);
        copied = ctx.output(|o| {
            o.commands.iter().find_map(|cmd| match cmd {
                egui::OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            })
        });
        if copied.is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(copied.as_deref(), Some("desktop selection proof"));
    assert!(term.offered.is_none());
    term.disconnect();
}

/// A picture copied on this computer and pasted into Cellix on another machine, over SSH,
/// arrives there as a picture, as Ghostty and kitty send one: kept in that project's pasted
/// folder byte for byte. A Finder copy of a picture file goes the same way, read here, since
/// its path there is nothing. The direct link also sends the PDF. On the fallback the PDF
/// stays and the banner says so.
/// The far machine is the real CLI with an SSH server's variable set, so it reads the clipboard
/// only from the terminal, and the clipboard is a stand-in, never this machine's own.
#[test]
#[cfg(unix)]
#[cfg_attr(not(feature = "cli-smoke"), ignore = "needs the built CLI")]
fn a_picture_pasted_into_cellix_over_ssh_arrives_as_a_picture() {
    #[cfg(feature = "cli-smoke")]
    paste_over_ssh(true);
}

#[test]
#[cfg(all(unix, feature = "cli-smoke"))]
fn a_picture_still_pastes_over_the_terminal_fallback() {
    paste_over_ssh(false);
}

#[cfg(all(test, unix, feature = "cli-smoke"))]
fn paste_over_ssh(direct: bool) {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("far project");
    std::fs::create_dir(&project).unwrap();
    let cli = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../target/debug/cellix")
        .canonicalize()
        .unwrap();
    let _served = crate::tests::Served::new(&cli, &[&project]);
    let mut term = Terminal::pending(
        Profile::Ssh {
            alias: "far".into(),
            keepalive: 15,
            directory: project.display().to_string(),
            theme: "dark".into(),
        },
        None,
        false,
    );
    term.recovery.wire = direct;
    term.view = direct.then(|| crate::cellix_view::CellixView::new(Some("dark".into()), true));
    let Some(Action::Launch { generation, .. }) = term.recovery.connect() else {
        panic!("no transport")
    };
    let mut command = Command::new(&cli);
    if direct {
        command.args(["attach", "--stdio", "--theme", "dark"]);
    } else {
        command.args(["--desktop", "dark"]);
    }
    command
        .arg(&project)
        .current_dir(dir.path())
        .env("SSH_CONNECTION", "192.0.2.10 50000 192.0.2.20 22");
    term.act(Some(Action::Launch {
        generation,
        command,
    }));
    let ctx = Context::default();
    let area = Rect::from_min_size(pos2(0., 0.), vec2(900., 600.));
    let cell = vec2(9., 18.);
    let tick = |term: &mut Terminal| {
        term.tick(&ctx);
        thread::sleep(Duration::from_millis(10));
    };
    let end = std::time::Instant::now() + Duration::from_secs(30);
    while !(term.live() && (direct || term.paste_events.on)) {
        tick(&mut term);
        assert!(
            std::time::Instant::now() < end,
            "Cellix never turned paste events on: {}",
            term.diagnostics()
        );
    }
    let paste = |term: &mut Terminal, event| {
        if direct {
            term.direct_event(event, true, true, false, egui::Modifiers::NONE);
        } else {
            term.event(&ctx, event, area, cell, true, true);
        }
    };
    let pasted = project.join(".cellix/pasted");
    let kept = |want: &[u8]| {
        std::fs::read_dir(&pasted)
            .into_iter()
            .flatten()
            .flatten()
            .any(|entry| {
                entry.path().extension().is_some_and(|e| e == "png")
                    && std::fs::read(entry.path()).is_ok_and(|bytes| bytes == want)
            })
    };
    let wait_for = |term: &mut Terminal, want: &[u8], what: &str| {
        let end = std::time::Instant::now() + Duration::from_secs(30);
        while !kept(want) {
            tick(term);
            assert!(
                std::time::Instant::now() < end,
                "{what} never arrived: {}",
                term.diagnostics()
            );
        }
    };
    let picture = |width: u32, shade: u8| {
        let mut bytes = Vec::new();
        let mut encoder = ::png::Encoder::new(&mut bytes, width, 2);
        encoder.set_color(::png::ColorType::Rgba);
        encoder.set_depth(::png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&vec![shade; width as usize * 2 * 4])
            .unwrap();
        writer.finish().unwrap();
        bytes
    };
    // A screenshot copied: egui hands over the picture, which is read again for its bytes.
    let shot = picture(5, 90);
    pictures::CLIPBOARD.with(|c| {
        *c.borrow_mut() = (
            Vec::new(),
            Some(pictures::Picture {
                mime: "image/png",
                bytes: shot.clone(),
            }),
        )
    });
    let image = egui::ColorImage::filled([5, 2], Color32::GRAY);
    let paste_image = Event::PasteImage(std::sync::Arc::new(image));
    paste(&mut term, paste_image);
    wait_for(&mut term, &shot, "the copied screenshot");
    // A PNG copied by an app need not have text or a TIFF for egui to translate.
    // Send the actual shortcut through Desktop, not a pre-decoded PasteImage.
    let command_v = |term: &mut Terminal| {
        let mut raw = egui::RawInput::default();
        raw.events.push(Event::Key {
            key: egui::Key::V,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers {
                mac_cmd: true,
                command: true,
                ..Default::default()
            },
        });
        crate::route_mac_clipboard(&ctx, &mut raw, true);
        for event in raw.events {
            paste(term, event);
        }
    };
    let app = picture(9, 130);
    pictures::CLIPBOARD.with(|c| {
        *c.borrow_mut() = (
            vec![],
            Some(pictures::Picture {
                mime: "image/png",
                bytes: app.clone(),
            }),
        );
    });
    command_v(&mut term);
    wait_for(&mut term, &app, "the app picture on Cmd+V");
    // A picture file and a PDF copied in Finder: egui hands over only their names.
    let local = tempfile::tempdir().unwrap();
    let file = picture(7, 200);
    std::fs::write(local.path().join("my shot.png"), &file).unwrap();
    std::fs::write(local.path().join("notes.pdf"), b"%PDF-1.7\n").unwrap();
    let copied = vec![
        local.path().join("my shot.png"),
        local.path().join("notes.pdf"),
    ];
    pictures::CLIPBOARD.with(|c| *c.borrow_mut() = (copied, None));
    paste(&mut term, Event::Paste("my shot.png\nnotes.pdf".into()));
    wait_for(&mut term, &file, "the copied picture file");
    if direct {
        let pdf = pasted.join("notes.pdf");
        assert_eq!(std::fs::read(pdf).unwrap(), b"%PDF-1.7\n");
        assert!(term.warning.is_none(), "{:?}", term.warning);
    } else {
        assert_eq!(
            term.warning.as_deref(),
            Some("notes.pdf isn't a picture: only pictures paste onto that machine")
        );
        let names: Vec<String> = std::fs::read_dir(&pasted)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(!names.iter().any(|n| n.contains("notes")), "{names:?}");
    }
    // A file URL alone, with neither a text name nor a decodable icon.
    let finder = picture(11, 212);
    let path = local.path().join("another.png");
    std::fs::write(&path, &finder).unwrap();
    pictures::CLIPBOARD.with(|c| *c.borrow_mut() = (vec![path], None));
    command_v(&mut term);
    wait_for(&mut term, &finder, "the Finder file on Cmd+V");
    pictures::CLIPBOARD.with(|c| *c.borrow_mut() = Default::default());
    term.disconnect();
}

/// A notice's buttons are the Ports pill from the very first frame, worked out from the
/// cell's size: before the view has painted once, they were the bar's 24-point tiles, a
/// Cancel nearly half as tall again as Open and Stop beside it.
#[test]
#[cfg(unix)]
fn a_notices_buttons_are_the_pill_height_on_the_first_frame() {
    let ctx = Context::default();
    // A Retina display, as the scenes are taken on.
    ctx.set_pixels_per_point(2.);
    let mut term = Terminal::silent_client(
        r#"{"can_keep":true,"has_jobs":false,"dirty":false,"quit_result":"idle"}"#,
    );
    term.offered = Some("text".to_string());
    term.view = Some(crate::cellix_view::CellixView::new(
        Some("dark".into()),
        true,
    ));
    let pill = term
        .view
        .as_ref()
        .expect("a client has its view")
        .pill_height(ctx.pixels_per_point(), cell_size(15.));
    assert!(pill < BANNER_BUTTON_H - 1., "{pill}");
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0., 50.), vec2(900., 600.))),
        ..Default::default()
    };
    // The first frame: the view has painted nothing yet.
    assert!(term.view.as_ref().unwrap().layout().is_none());
    let mut out = ctx.run_ui(input, |ui| term.show(ui, 15.));
    out.textures_delta.clear();
    let buttons: Vec<f32> = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Rect(r)
                if r.rect.width() > 40. && r.rect.width() < 300. && r.rect.height() < 40. =>
            {
                Some(r.rect.height())
            }
            _ => None,
        })
        .collect();
    assert!(!buttons.is_empty(), "no button was drawn");
    assert!(
        buttons.iter().all(|h| *h <= pill + 0.5),
        "a button is taller than the pill, {pill} points: {buttons:?}"
    );
}

#[test]
fn a_console_that_cannot_carry_pages_is_said_in_the_banner_with_its_reason() {
    let ctx = Context::default();
    let mut term = Terminal::pending(
        Profile::Vitrine {
            picker: false,
            machine: "Linux".into(),
            keepalive: 15,
            directory: "~/dev".into(),
            theme: "dark".into(),
        },
        None,
        false,
    );
    let words = |term: &mut Terminal| -> Vec<String> {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 50.), vec2(900., 600.))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| term.show(ui, 15.));
        out.textures_delta.clear();
        out.shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect()
    };
    term.tick(&ctx);
    assert!(term.warning.is_none(), "nothing is known yet");
    term.recovery
        .console_came_up_without_a_helper("0123456789abcdef0123456789abcdef");
    term.tick(&ctx);
    let said = term.warning.clone().expect("the reason is said");
    assert!(said.contains("Linux") && said.contains("python3"), "{said}");
    let drawn = words(&mut term);
    assert!(
        drawn.iter().any(|w| w.contains("python3")),
        "the banner is drawn with its reason: {drawn:?}"
    );
    // Said once: after it is dismissed, the next tick does not bring it back.
    term.warning = None;
    term.tick(&ctx);
    assert!(term.warning.is_none(), "{:?}", term.warning);
}

#[test]
#[cfg(unix)]
fn notice_rows_keep_eight_pixels_and_line_up_with_the_grid() {
    let ctx = Context::default();
    let top = 50.;
    for client in [false, true] {
        let mut term = if client {
            Terminal::silent_client(
                r#"{"can_keep":true,"has_jobs":false,"dirty":false,"quit_result":"idle"}"#,
            )
        } else {
            Terminal::new(
                Profile::Shell {
                    executable: "/bin/sh".into(),
                    directory: std::env::temp_dir(),
                },
                None,
            )
        };
        for (offered, warning) in [(true, false), (false, true), (true, true)] {
            term.offered = offered.then(|| "text".to_string());
            term.warning = warning.then(|| "Terminal busy".to_string());
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., top), vec2(900., 600.))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| term.show(ui, 15.));
            out.textures_delta.clear();
            let mut rects: Vec<Rect> = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Rect(r) => Some(r.rect),
                    _ => None,
                })
                .collect();
            rects.sort_by(|a, b| b.height().total_cmp(&a.height()));
            let grid = rects[0];
            let mut banners: Vec<Rect> = rects
                .iter()
                .copied()
                .filter(|r| r.height() < 80. && r.width() > 300. && r.width() < 900.)
                .collect();
            banners.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
            assert_eq!(banners.len(), offered as usize + warning as usize);
            assert!(banners[0].min.y >= top + 8., "{client}: {banners:?}");
            if let [a, b] = banners[..] {
                assert!((b.min.y - a.max.y - BANNER_GAP).abs() < 0.01, "{banners:?}");
            }
            // The grid's own space (client gap or window padding) counts too.
            let area = if client {
                client_area(grid, vec2(8., 18.))
            } else {
                grid.shrink2(SHELL_PAD)
            };
            let last = banners.last().unwrap();
            assert!(
                area.min.y >= last.max.y + 8. - 0.01,
                "{client}: {area:?} {last:?}"
            );
            // A client is told, in its 16 by 36 lattice, the pane down to CLIENT_FOOT
            // over its foot: its lines, and what they and the rest of CLIENT_GAP
            // leave, which Cellix's rows take.
            if client {
                let size = term.size;
                let down = ((grid.max.y - CLIENT_FOOT - area.min.y) * 2.).round() as u16;
                assert_eq!(size.pixel_height, down, "{area:?}");
                assert_eq!(size.pixel_width, size.cols * 16);
                let lines = size.rows * 36;
                let gap = ((CLIENT_GAP - CLIENT_FOOT) * 2.) as u16;
                assert!(
                    (lines + gap..lines + gap + 36).contains(&size.pixel_height),
                    "{size:?}"
                );
            }
            // Each notice's left side lines up with the grid's under it, its
            // right with the grid's or, over a client, with Cellix's sheets.
            // Over a client a notice stands on the sheets' own lines, BANNER_EDGE in from the
            // grid's sides, not 6 points from them (8 px rule).
            let (left, right) = if client {
                (
                    area.min.x + BANNER_EDGE,
                    area.max.x - CELLIX_SHEET_INSET + BANNER_EDGE,
                )
            } else {
                (area.min.x, area.max.x)
            };
            for b in &banners {
                assert!(
                    (b.min.x - left).abs() < 0.01 && (b.max.x - right).abs() < 0.01,
                    "{client}: {b:?} {area:?}"
                );
            }
            // A notice says what it's about before its actions.
            let words: Vec<(f32, String)> = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.pos.y < last.max.y => {
                        Some((t.pos.x, t.galley.text().to_string()))
                    }
                    _ => None,
                })
                .collect();
            let at = |what: &str| {
                words
                    .iter()
                    .find(|(_, t)| t.starts_with(what))
                    .unwrap_or_else(|| panic!("{what}: {words:?}"))
                    .0
            };
            if offered {
                let asked = if client { "Cellix asked" } else { "A program" };
                assert!(
                    at(asked) < at("Copy") && at("Copy") < at("Dismiss"),
                    "{words:?}"
                );
            }
            if warning {
                assert!(at("Terminal busy") < at("Dismiss"), "{words:?}");
            }
        }
        term.disconnect();
    }
}

#[test]
fn desktop_palette_and_layout_shortcuts_preserve_modifiers() {
    let chord = Modifiers::CTRL | Modifiers::SHIFT;
    assert_eq!(
        terminal_key(Key::P, chord, TermMode::empty(), true).unwrap(),
        b"\x1b[112;6u"
    );
    assert_eq!(
        terminal_key(Key::P, chord, TermMode::empty(), false).unwrap(),
        vec![16]
    );
    assert_eq!(
        terminal_key(
            Key::L,
            Modifiers::CTRL | Modifiers::ALT,
            TermMode::empty(),
            true
        )
        .unwrap(),
        b"\x1b[108;7u"
    );
}

#[test]
fn option_word_keys_preserve_modifiers_for_client_and_full_screen_apps() {
    let mode = TermMode::APP_CURSOR;
    for (key, shell, client) in [
        (Key::ArrowLeft, b"\x1bb", b"\x1b[1;3D".as_slice()),
        (Key::ArrowRight, b"\x1bf", b"\x1b[1;3C".as_slice()),
        (Key::Backspace, b"\x1b\x7f", b"\x1b[127;3u".as_slice()),
    ] {
        assert_eq!(
            terminal_key(key, Modifiers::ALT, mode, false).unwrap(),
            shell
        );
        assert_eq!(
            terminal_key(key, Modifiers::ALT, mode, true).unwrap(),
            client
        );
        let full = if key == Key::Backspace {
            shell.as_slice()
        } else {
            client
        };
        assert_eq!(
            terminal_key(key, Modifiers::ALT, mode | TermMode::ALT_SCREEN, false).unwrap(),
            full
        );
    }
    assert_eq!(
        terminal_key(
            Key::ArrowLeft,
            Modifiers::ALT | Modifiers::SHIFT,
            mode,
            true
        )
        .unwrap(),
        b"\x1b[1;4D"
    );
    assert_eq!(
        terminal_key(
            Key::Backspace,
            Modifiers::ALT | Modifiers::SHIFT,
            mode,
            true
        )
        .unwrap(),
        b"\x1b[127;4u"
    );
    assert_eq!(
        terminal_key(Key::Backspace, Modifiers::NONE, mode, true).unwrap(),
        b"\x7f"
    );
}

#[test]
fn command_backspace_sends_line_kill_to_shells_and_embedded_cellix() {
    let cmd = Modifiers::MAC_CMD | Modifiers::COMMAND;
    for client in [false, true] {
        for mode in [TermMode::empty(), TermMode::ALT_SCREEN] {
            assert_eq!(
                terminal_key(Key::Backspace, cmd, mode, client).unwrap(),
                b"\x15"
            );
            assert!(terminal_key(Key::Backspace, cmd | Modifiers::ALT, mode, client).is_none());
        }
    }
}

#[cfg(unix)]
#[test]
fn option_word_keys_edit_a_real_interactive_shell_command() {
    let ctx = Context::default();
    let dir = tempfile::tempdir().unwrap();
    let mut shells = vec![("/bin/bash", vec!["--noprofile", "--norc", "-i"])];
    if std::path::Path::new("/bin/zsh").is_file() {
        shells.push(("/bin/zsh", vec!["-f", "-i"]));
    }
    for (shell, flags) in shells {
        let mut args = vec![
            "-i".into(),
            format!("HOME={}", dir.path().display()),
            "TERM=xterm-256color".into(),
            "INPUTRC=/dev/null".into(),
            "PS1=READY> ".into(),
            shell.into(),
        ];
        args.extend(flags.into_iter().map(String::from));
        let mut term = Terminal::new(
            Profile::Custom {
                executable: "/usr/bin/env".into(),
                args,
            },
            None,
        );
        term.recovery.confirm_custom();
        let wait = |term: &mut Terminal, needle: &str| {
            let mut last = String::new();
            for _ in 0..250 {
                term.tick(&ctx);
                last = term
                    .screen
                    .renderable_content()
                    .display_iter
                    .map(|c| c.cell.c)
                    .collect();
                if last.contains(needle) {
                    return;
                }
                thread::sleep(Duration::from_millis(10));
            }
            panic!("{shell} did not produce {needle:?}: {}", last.trim());
        };
        wait(&mut term, "READY>");
        let key = |key, modifiers| Event::Key {
            key,
            modifiers,
            physical_key: None,
            pressed: true,
            repeat: false,
        };
        // Insert a middle word, move over the last word, then replace it.
        // Only command output can contain the final marker, never input echo.
        for event in [
            Event::Text("discard this entire line".into()),
            key(Key::Backspace, Modifiers::MAC_CMD | Modifiers::COMMAND),
            Event::Text("printf 'EDIT<%s>|<%s>|<%s>\\n' red wrong".into()),
            key(Key::ArrowLeft, Modifiers::ALT),
            Event::Text("green ".into()),
            key(Key::ArrowRight, Modifiers::ALT),
            key(Key::Backspace, Modifiers::ALT),
            Event::Text("blue".into()),
            key(Key::Enter, Modifiers::NONE),
        ] {
            term.event(&ctx, event, Rect::EVERYTHING, vec2(8., 18.), true, false);
        }
        wait(&mut term, "EDIT<red>|<green>|<blue>");
        let cmd = Modifiers::MAC_CMD | Modifiers::COMMAND;
        for event in [
            Event::Text("red".into()),
            key(Key::ArrowLeft, cmd),
            Event::Text("printf 'START<%s>|<%s>\\n' ".into()),
            key(Key::ArrowRight, cmd),
            Event::Text(" blue".into()),
            key(Key::Enter, Modifiers::NONE),
        ] {
            term.event(&ctx, event, Rect::EVERYTHING, vec2(8., 18.), true, false);
        }
        wait(&mut term, "START<red>|<blue>");
        term.disconnect();
    }
}

#[test]
fn desktop_text_fields_keep_option_navigation_and_word_deletion() {
    let ctx = Context::default();
    let mut value = String::from("red wrong blue");
    let mut frame = |events| {
        let mut raw = egui::RawInput {
            events,
            ..Default::default()
        };
        crate::route_clipboard(&ctx, &mut raw, false);
        let mut output = ctx.run_ui(raw, |ui| {
            let field = crate::style::single_line(&mut value).show(ui);
            if !field.response.has_focus() {
                field.response.request_focus();
            }
        });
        output.textures_delta.clear();
        value.clone()
    };
    let key = |key, modifiers| Event::Key {
        key,
        modifiers,
        physical_key: None,
        pressed: true,
        repeat: false,
    };
    frame(vec![]);
    let edited = frame(vec![
        key(Key::Home, Modifiers::NONE),
        key(Key::ArrowRight, Modifiers::ALT),
        key(Key::ArrowRight, Modifiers::ALT),
        key(Key::Backspace, Modifiers::ALT),
        Event::Text("green".to_owned()),
    ]);
    assert_eq!(edited, "red green blue");
    // Command+Backspace leaves text to the right of the caret intact.
    assert_eq!(
        frame(vec![key(
            Key::Backspace,
            Modifiers::MAC_CMD | Modifiers::COMMAND
        )]),
        " blue"
    );
    let cmd = Modifiers::MAC_CMD | Modifiers::COMMAND;
    assert_eq!(
        frame(vec![
            key(Key::ArrowLeft, cmd),
            Event::Text("red".into()),
            key(Key::ArrowRight, cmd | Modifiers::SHIFT),
            Event::Text(" green".into()),
            key(Key::ArrowUp, cmd),
            key(Key::ArrowDown, cmd | Modifiers::SHIFT),
            Event::Text("edited".into()),
        ]),
        "edited"
    );
}

#[test]
#[cfg(all(unix, feature = "cli-smoke"))]
fn desktop_repaints_the_same_graphical_session_in_both_directions() {
    let dir = tempfile::tempdir().unwrap();
    let _served = crate::tests::Served::new(&crate::tests::repo_cli(), &[dir.path()]);
    let mut term = Terminal::with_pixels(
        Profile::Local {
            executable: std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../target/debug/cellix")
                .canonicalize()
                .unwrap(),
            directory: dir.path().to_owned(),
            theme: "dark".into(),
        },
        None,
        true,
    );
    let ctx = Context::default();
    let mut broker = None;
    for light in [false, true, false] {
        ctx.set_theme(if light {
            egui::Theme::Light
        } else {
            egui::Theme::Dark
        });
        let mut repainted = false;
        for _ in 0..250 {
            term.tick(&ctx);
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(900., 640.))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| term.show(ui, 15.));
            if term.live()
                && term.graphics.visible()
                && out.textures_delta.set.values().flatten().any(|delta| {
                    let egui::ImageData::Color(image) = &delta.image;
                    image
                        .pixels
                        .iter()
                        .filter(|&&c| c == palette(257, light))
                        .take(4000)
                        .count()
                        == 4000
                })
            {
                repainted = true;
            }
            out.textures_delta.clear();
            if repainted {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(repainted, "light={light}: {}", term.diagnostics());
        let id = term.identity().unwrap();
        assert_eq!(broker.get_or_insert_with(|| id.to_owned()).as_str(), id);
    }
    term.disconnect();
}

#[test]
fn console_waits_for_a_live_empty_prompt_and_trims_only_the_vitrine_intro() {
    let mut c = ConsolePrompt::default();
    for data in [
        b"Connected to Linux's console\r\n(as in its Sett".as_slice(),
        "ings › Users), not the full na".as_bytes(),
    ] {
        assert_eq!(c.observe(data), None);
    }
    let rest = b"me.\r\nLinux login: ";
    assert_eq!(&rest[c.observe(rest).unwrap()..], b"\r\nLinux login: ");
    for line in [
        b"Password: ".as_slice(),
        b"user@Linux:~$ ",
        "› ".as_bytes(),
        "❯ ".as_bytes(),
        b"\x1b[?2004h",
        b"\x1b]133;B\x07",
        b"\x1b]633;A\x07prompt\x1b]133;B\x07",
        b"\x1b]133;A\x07prompt\x1b]133;B\x07echo test",
        b"\x1b]133;A\x07prompt\x1b]133;B\x07\x1b]133;C\x07",
    ] {
        c.observe(line);
        assert!(!matches!(c.prompt, Prompt::Ready));
    }
    for &byte in b"\x1b]133;A\x07user@Linux:~$ \x1b]133;B\x1b\\" {
        c.observe(&[byte]);
    }
    assert!(matches!(c.prompt, Prompt::Ready));
}

#[cfg(unix)]
#[test]
fn a_new_vitrine_workspace_launches_once_after_shell_integration_reports_ready() {
    // Replace the transport before spawning it. The fixture accepts one
    // bootstrap line without executing it, then speaks the Cellix handshake.
    let mut term = Terminal::pending(
        Profile::Vitrine {
            picker: false,
            machine: "Linux".into(),
            keepalive: 15,
            directory: "~/dev".into(),
            theme: "dark".into(),
        },
        None,
        false,
    );
    let Some(Action::Launch { generation, .. }) = term.recovery.connect() else {
        panic!("no transport")
    };
    let mut command = Command::new("/bin/sh");
    command.args([
        "-c",
        r#"
stty -echo -icanon min 1
printf '\033]777;cellix;1;console\033\\Linux login: '
IFS= read -r user
[ "$user" = test ] || exit 1
printf '\033]633;A\007guest $ \033]633;B\007'
IFS= read -r line
case "$line" in 'sh -c '*gzip*) ;; *) exit 2 ;; esac
printf '\033]777;cellix;1;ready;1234567890abcdef1234567890abcdef\033\\'
printf '\033]777;cellix;1;inbox;[]\033\\'
IFS= read -r done
"#,
    ]);
    term.act(Some(Action::Launch {
        generation,
        command,
    }));
    let ctx = Context::default();
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    let mut logged_in = false;
    while !term.live() {
        term.tick(&ctx);
        if term.connection_state() == State::Console && !logged_in {
            term.input(b"test\r".to_vec());
            logged_in = true;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{}",
            term.diagnostics()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(logged_in);
    assert_eq!(term.identity(), Some("1234567890abcdef1234567890abcdef"));
    term.disconnect();
}

// A client that has announced itself and its state, then never answers a quit.
#[cfg(all(unix, any(test, feature = "visual")))]
impl Terminal {
    /// Raise the offered-copy row and a warning, for the scene pictures.
    #[cfg(feature = "visual")]
    pub(super) fn show_notices(&mut self) {
        self.offered = Some("cd ~/dev/orchard".into());
        self.warning = Some("Terminal busy · input was not sent".into());
    }

    #[cfg(test)]
    pub(super) fn silent_client(state: &str) -> Self {
        Self::stand_in(state, "sleep 30", "")
    }

    /// A client that announces itself and `state`, then runs `then`, which
    /// has `$2` as `more`.
    pub(super) fn stand_in(state: &str, then: &str, more: &str) -> Self {
        let mut term = Self::pending(
            Profile::Vitrine {
                picker: false,
                machine: "Linux".into(),
                keepalive: 15,
                directory: "~/dev".into(),
                theme: "dark".into(),
            },
            None,
            false,
        );
        let Some(Action::Launch { generation, .. }) = term.recovery.connect() else {
            panic!("no transport")
        };
        let mut command = Command::new("/bin/sh");
        command.args([
            "-c",
            &format!(
                r#"
stty -echo -icanon min 1
printf '\033]777;cellix;1;console\033\\Linux login: '
IFS= read -r user
printf '\033]633;A\007guest $ \033]633;B\007'
IFS= read -r line
printf '\033]777;cellix;1;ready;1234567890abcdef1234567890abcdef\033\\'
printf '\033]777;cellix;1;inbox;[]\033\\'
printf '\033]777;cellix;1;state;%s\033\\' "$1"
{then}
"#
            ),
            "stand-in",
            state,
            more,
        ]);
        term.act(Some(Action::Launch {
            generation,
            command,
        }));
        let ctx = Context::default();
        // Waited for as Desktop waits for a workspace: until it's live or says it couldn't
        // connect, up to Desktop's own minute. Beside a busy verify it took past the 8 s it
        // once had.
        let end = std::time::Instant::now() + Duration::from_secs(60);
        let mut logged_in = false;
        while !(term.live() && term.client_state().is_some()) {
            term.tick(&ctx);
            if term.connection_state() == State::Console && !logged_in {
                term.input(b"test\r".to_vec());
                logged_in = true;
            }
            let state = term.connection_state();
            assert!(
                state.couldnt_connect().is_none() && std::time::Instant::now() < end,
                "{state:?} {}",
                term.diagnostics()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        term
    }
}

// Exercise the actual console setup and picker without touching a user's VM.
// Replace only the console transport, keeping the PTY, CLI and renderer.
#[cfg(all(unix, any(feature = "visual", all(test, feature = "cli-smoke"))))]
impl Terminal {
    #[cfg(feature = "visual")]
    pub(super) fn console_scene(scene: &str) -> Self {
        let mut term = Self::pending(
            Profile::Vitrine {
                picker: true,
                machine: "Linux".into(),
                keepalive: 15,
                directory: "~".into(),
                theme: "dark".into(),
            },
            None,
            true,
        );
        let Some(Action::Launch { generation, .. }) = term.recovery.connect() else {
            unreachable!()
        };
        term.recovery
            .received(generation, b"\x1b]777;cellix;1;console\x1b\\");
        if scene != "guest-busy" {
            term.heard = true;
            term.console_starting = true;
            term.recovery.console_launch().unwrap();
            term.recovery
                .received(generation, b"\x1b]777;cellix;1;downloading\x1b\\");
            if scene == "guest-failed" {
                term.recovery
                    .received(generation, b"\x1b]777;cellix;1;integrity\x1b\\");
            }
            return term;
        }
        term.recovery.received(
            generation,
            b"vitrine: Linux's console is already open in another vitrine console.",
        );
        term.recovery.terminated(generation, 1);
        term
    }

    #[cfg(feature = "visual")]
    pub(super) fn shared(&self) -> bool {
        self.link.active()
    }

    pub(super) fn test_console(home: &std::path::Path) -> Self {
        let bin = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../target/debug")
            .canonicalize()
            .unwrap();
        let mut term = Self::pending(
            Profile::Vitrine {
                picker: true,
                machine: "Linux".into(),
                keepalive: 15,
                directory: "~".into(),
                theme: "dark".into(),
            },
            None,
            true,
        );
        let Some(Action::Launch { generation, .. }) = term.recovery.connect() else {
            panic!("no connection")
        };
        term.direct_console = true;
        let line = crate::bootstrap::console_line(
            "dark",
            "~",
            true,
            term.recovery.challenge.as_deref().unwrap(),
        )
        .unwrap();
        let mut command = Command::new("/bin/sh");
        command
            .current_dir(home)
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("SHELL", "/bin/sh")
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .args([
                "-c",
                r#"
# Interactive line editors read in noncanonical mode. In canonical
# mode Darwin's line discipline discards input after 1024 bytes.
stty -echo -icanon min 1 time 0
printf '\033]777;cellix;1;console\033\\\033]133;A\007guest $ \033]133;B\007'
IFS= read -r line
stty sane
[ "$line" = "$1" ] || exit 2
exec sh -c "$1"
"#,
                "console",
                &line,
            ]);
        term.act(Some(Action::Launch {
            generation,
            command,
        }));
        term
    }
}

#[cfg(all(unix, feature = "cli-smoke"))]
#[test]
fn signed_in_guest_picker_completes_the_path_and_starts_the_selected_editor() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    // The guest's console runs the repository's CLI with this home.
    let _served = crate::tests::Served::under(&crate::tests::repo_cli(), &home)
        .env("XDG_CONFIG_HOME", home.join(".config"));
    let project = home.join("development").join("orchard");
    std::fs::create_dir_all(&project).unwrap();
    let ctx = Context::default();
    let mut term = Terminal::test_console(&home);
    let mut picked = false;
    for _ in 0..450 {
        term.tick(&ctx);
        if !picked && term.connection_state() == State::Picking && term.graphics.visible() {
            assert!(term.identity().is_none());
            term.input(b"dev\torchard\r".to_vec());
            picked = true;
        }
        if term.live() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert!(picked && term.live(), "{}", term.diagnostics());
    assert!(
        term.stream_channel.is_some()
            && term.view.as_ref().is_some_and(|view| view.grid().is_some()),
        "a signed-in console carries frames"
    );
    assert_eq!(term.take_folder().as_deref(), project.to_str());
    assert!(term.identity().is_some());
    term.disconnect();
}

#[cfg(all(unix, feature = "cli-smoke"))]
#[test]
fn cancelling_the_guest_picker_removes_the_temporary_tab_without_saving_home() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    // The guest's console runs the repository's CLI with this home.
    let _served = crate::tests::Served::under(&crate::tests::repo_cli(), &home)
        .env("XDG_CONFIG_HOME", home.join(".config"));
    let ctx = Context::default();
    let mut app = crate::Desktop::load(home.join("desktop.json"), &ctx).unwrap();
    let machine = crate::Machine {
        name: "Workstation".into(),
        kind: crate::Kind::Vitrine,
        host: "Linux".into(),
    };
    let mut entry = machine.entry(&app.space);
    entry.directory.clear();
    app.library.machines.push(machine);
    app.open_client(entry, Terminal::test_console(&home));
    let mut cancelled = false;
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while !app.tabs.is_empty() {
        let term = &mut app.tabs[0].client;
        term.tick(&ctx);
        assert!(std::time::Instant::now() < end, "{}", term.diagnostics());
        if term.connection_state() == State::Picking && !cancelled {
            term.input(vec![27]);
            cancelled = true;
        }
        app.accept_guest_folders();
        app.dismiss_finished_shells();
        app.save_changes();
        assert!(app.library.tabs.is_empty() && app.library.bookmarks.is_empty());
        thread::sleep(Duration::from_millis(20));
    }
    assert!(cancelled);
    let restored = crate::Library::load(&app.path).unwrap();
    assert!(restored.tabs.is_empty() && restored.bookmarks.is_empty());
    assert_eq!(restored.machines.len(), 1);
}

#[cfg(all(unix, feature = "cli-smoke"))]
#[test]
fn one_guest_console_keeps_two_editors_alive_across_picker_and_shell_exits() {
    fn wait(app: &mut crate::Desktop, ctx: &Context, done: impl Fn(&crate::Desktop) -> bool) {
        let until = std::time::Instant::now() + Duration::from_secs(12);
        loop {
            for tab in &mut app.tabs {
                tab.tick(ctx);
            }
            app.accept_guest_folders();
            app.dismiss_finished_shells();
            if done(app) {
                return;
            }
            assert!(
                std::time::Instant::now() < until,
                "{:?}",
                app.tabs
                    .iter()
                    .map(|t| (&t.entry.directory, t.client.diagnostics()))
                    .collect::<Vec<_>>()
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    // The guest's console runs the repository's CLI with this home.
    let _served = crate::tests::Served::under(&crate::tests::repo_cli(), &home)
        .env("XDG_CONFIG_HOME", home.join(".config"));
    let ctx = Context::default();
    let mut app = crate::Desktop::load(home.join("desktop.json"), &ctx).unwrap();
    let machine = crate::Machine {
        name: "Workstation".into(),
        kind: crate::Kind::Vitrine,
        host: "Linux".into(),
    };
    let mut entry = machine.entry(&app.space);
    entry.directory.clear();
    entry.name = "Choose folder".into();
    app.library.machines.push(machine);
    app.open_client(entry.clone(), Terminal::test_console(&home));
    for (i, name) in ["dev", "other project"].into_iter().enumerate() {
        let project = home.join(name);
        std::fs::create_dir(&project).unwrap();
        if i > 0 {
            assert!(app.tabs[0].client.link.active());
            app.add_workspace(Some(entry.clone()));
            app.add_workspace(Some(entry.clone()));
            assert_eq!(app.tabs.len(), 2);
            assert_eq!(app.current, 1);
        }
        wait(&mut app, &ctx, |app| {
            let client = &app.tabs[i].client;
            client.connection_state() == State::Picking && client.graphics.visible()
        });
        assert!(matches!(
            app.tabs[i].client.session,
            Some(Session::Shared(_))
        ));
        app.tabs[i].client.input(format!("{name}\r").into_bytes());
        wait(&mut app, &ctx, |app| app.tabs[i].client.live());
        assert_eq!(app.tabs[i].entry.directory, project.to_str().unwrap());
    }
    let ids: Vec<_> = app
        .tabs
        .iter()
        .map(|t| t.client.identity().unwrap().to_owned())
        .collect();
    assert_ne!(ids[0], ids[1]);
    app.save_changes();
    assert_eq!(app.library.tabs.len(), 2);
    assert_eq!(app.library.bookmarks.len(), 2);
    app.add_workspace(Some(entry.clone()));
    wait(&mut app, &ctx, |app| {
        app.tabs[2].client.connection_state() == State::Picking
    });
    app.tabs[2].client.input(vec![27]);
    wait(&mut app, &ctx, |app| app.tabs.len() == 2);
    app.add_workspace(Some(entry.clone()));
    wait(&mut app, &ctx, |app| {
        app.tabs[2].client.connection_state() == State::Picking
    });
    app.tabs[2].client.input(b"dev\r".to_vec());
    wait(&mut app, &ctx, |app| app.tabs.len() == 2);
    assert_eq!(app.current, 0);
    assert_eq!(app.library.bookmarks.len(), 2);
    app.open_terminal(entry);
    assert!(matches!(
        app.tabs[2].client.session,
        Some(Session::Shared(_))
    ));
    app.tabs[2].client.input(b"false\rexit\r".to_vec());
    wait(&mut app, &ctx, |app| app.tabs.len() == 2);
    for (i, id) in ids.iter().enumerate() {
        assert_eq!(app.tabs[i].client.identity(), Some(id.as_str()));
        assert!(app.tabs[i].client.live());
    }
    app.tabs[1].toggle_shell();
    let dock = app.tabs[1].shell.as_mut().unwrap();
    let size = PtySize {
        rows: 29,
        cols: 97,
        ..dock.size
    };
    dock.session.as_ref().unwrap().resize(size).unwrap();
    dock.input(b"printf 'folder=%s\\n' \"${PWD##*/}\"; stty size\r".to_vec());
    wait(&mut app, &ctx, |app| {
        let dock = app.tabs[1].shell.as_ref().unwrap();
        let text: String = dock
            .screen
            .renderable_content()
            .display_iter
            .map(|c| c.cell.c)
            .collect();
        text.contains("folder=other project") && text.contains("29 97")
    });
    app.tabs[1]
        .shell
        .as_mut()
        .unwrap()
        .input(b"exit\r".to_vec());
    wait(&mut app, &ctx, |app| app.tabs[1].shell.is_none());
    app.tabs[0].client.disconnect();
    app.tabs[1].client.set_compass(true);
    wait(&mut app, &ctx, |app| {
        app.tabs[1].client.compass_state() == Some(true)
    });
    app.tabs[0].client.retry();
    wait(&mut app, &ctx, |app| {
        app.tabs[0].client.connection_state() == State::Restored
    });
    assert_eq!(app.tabs[0].client.identity(), Some(ids[0].as_str()));
    assert_eq!(app.tabs[1].client.compass_state(), Some(true));
}

// Stand-in for a guest console with a real TTY and echo disabled at the
// password prompt. This never launches Vitrine or uses the system vault.
#[cfg(all(unix, any(test, feature = "visual")))]
impl Terminal {
    pub(super) fn login_fixture(machine: &str, shell: bool) -> Self {
        let profile = if shell {
            Profile::RemoteShell {
                alias: machine.into(),
                guest: true,
                keepalive: None,
                remote: "shell".into(),
                directory: "~".into(),
            }
        } else {
            Profile::Vitrine {
                picker: true,
                machine: machine.into(),
                keepalive: 15,
                directory: "~".into(),
                theme: "dark".into(),
            }
        };
        let mut term = Self::pending(profile, None, true);
        let Some(Action::Launch { generation, .. }) = term.recovery.connect() else {
            panic!("no connection")
        };
        let mut command = Command::new("/bin/sh");
        command.args([
            "-c",
            r#"
stty -echo
printf '\033]777;cellix;1;login;%s\033\\' "$CELLIX_CONSOLE_CHALLENGE"
if [ "$1" = workspace ]; then printf '\033]777;cellix;1;console\033\\'; fi
printf 'Linux login: '
IFS= read -r user
[ "$user" = guest ] || exit 1
printf '\r\nPassword: '
IFS= read -r pass
[ "$pass" = 'test $ password' ] || exit 2
printf '\r\nWelcome\r\n$ '
IFS= read -r done
"#,
            "test-console",
            if shell { "shell" } else { "workspace" },
        ]);
        #[cfg(not(test))]
        let preview = crate::credentials::ConsoleLogin::preview(&mut command);
        term.act(Some(Action::Launch {
            generation,
            command,
        }));
        #[cfg(not(test))]
        {
            term.login = Some(preview);
        }
        term
    }
}

#[cfg(unix)]
#[test]
fn login_buttons_send_one_field_per_click_only_to_the_live_guest() {
    fn draw(term: &mut Terminal, ctx: &Context, events: Vec<Event>) -> Vec<(String, egui::Pos2)> {
        term.tick(ctx);
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(760., 420.))),
                events,
                ..Default::default()
            },
            |ui| {
                if term.connection_state() == State::Console {
                    ui.horizontal(|ui| term.login_action(ui));
                }
                term.show(ui, 14.);
            },
        );
        output.textures_delta.clear();
        output
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                egui::Shape::Text(t) => Some((
                    t.galley.text().to_owned(),
                    t.pos + t.galley.rect.center().to_vec2(),
                )),
                _ => None,
            })
            .collect()
    }
    let ctx = Context::default();
    let machine = "fixture-keychain";
    crate::credentials::fixture_login(machine);
    for shell in [true, false] {
        let mut term = Terminal::login_fixture(machine, shell);
        for label in ["Send saved username", "Send saved password"] {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            let pos = loop {
                let labels = draw(&mut term, &ctx, vec![]);
                if let Some((_, pos)) = labels.iter().find(|(text, _)| text == label) {
                    break *pos;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "missing {label} in {labels:?}"
                );
                thread::sleep(Duration::from_millis(10));
            };
            assert_eq!(term.label(), "Sign in to continue");
            for _ in 0..3 {
                assert!(
                    draw(&mut term, &ctx, vec![])
                        .iter()
                        .any(|(t, _)| t == label)
                );
            }
            draw(&mut term, &ctx, vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                draw(
                    &mut term,
                    &ctx,
                    vec![Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    }],
                );
            }
        }
        for _ in 0..100 {
            term.tick(&ctx);
            if term.login_line().is_some_and(|s| s.trim() == "$") {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(term.login_line().unwrap().trim(), "$");
        assert!(term.login.is_none());
        term.disconnect();
    }
    let mut term = Terminal::login_fixture(machine, false);
    for _ in 0..100 {
        term.tick(&ctx);
        if term.connection_state() == State::Console {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(term.login.is_some());
    term.paste_text("manual");
    assert!(term.login.is_none());
    term.disconnect();
}

// Finder supplies no shell profile. Use a child test process to reproduce
// its environment without changing HOME or PATH under concurrent tests.
#[cfg(all(target_os = "macos", feature = "cli-smoke"))]
#[test]
fn finder_lists_agents_and_attaches_to_a_terminal_agent_after_hangup() {
    use std::{path::PathBuf, time::Instant};
    let Some(home) = std::env::var_os("CELLIX_FINDER_TEST_HOME").map(PathBuf::from) else {
        let temp = tempfile::tempdir_in("/tmp").unwrap();
        let home = temp.path().canonicalize().unwrap();
        let project = home.join("project");
        let bin = home.join(".local/bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir(&project).unwrap();
        // The run below ends its servers by nothing of its own: stopped here, as it ran.
        let _served = crate::tests::Served::new(&crate::tests::repo_cli(), &[&project])
            .clear_env()
            .env("HOME", &home)
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin");
        for program in ["codex", "claude"] {
            crate::bootstrap::tests::executable(
                &bin,
                program,
                r#"
echo "$$" >> "$HOME/starts"
echo "fixture-agent-$$"
i=0
while [ -d "$HOME" ] && [ ! -f "$HOME/done" ] && [ "$i" -lt 200 ]; do
    i=$((i + 1))
    sleep 0.1
done
"#,
            );
        }
        // Its output goes to a file, not the runner's, where it lands among other tests' lines
        // and hides their results from verify's count; a file, not a pipe, so nothing it started
        // that keeps it can hold the test up.
        let said = home.join("child.log");
        let log = std::fs::File::create(&said).unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "terminal::finder_lists_agents_and_attaches_to_a_terminal_agent_after_hangup",
                "--nocapture",
            ])
            .env_clear()
            .env("CELLIX_FINDER_TEST_HOME", &home)
            // The home it's given is meant: without the mark it stands in one of its own (#166).
            .env(crate::test_env::HOME_MARK, &home)
            .env("HOME", &home)
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("SHELL", "/bin/sh")
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .current_dir(project)
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .status()
            .unwrap();
        std::fs::write(home.join("done"), "").unwrap();
        assert!(
            status.success(),
            "{}",
            std::fs::read_to_string(&said).unwrap_or_default()
        );
        let starts = std::fs::read_to_string(home.join("starts")).unwrap();
        assert_eq!(starts.lines().count(), 2, "one agent per project");
        return;
    };

    let cli = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../target/debug/cellix")
        .canonicalize()
        .unwrap();
    let project = home.join("project");
    // Fail before invoking an agent if Desktop would resolve a real tool.
    std::os::unix::fs::symlink(&cli, home.join("cellix")).unwrap();
    crate::bootstrap::tests::executable(
        &home,
        "checked-client",
        r#"
[ "$(command -v codex)" = "$HOME/.local/bin/codex" ] || exit 91
[ "$(command -v claude)" = "$HOME/.local/bin/claude" ] || exit 92
exec "$HOME/cellix" "$@"
"#,
    );
    let local = |directory| Profile::Local {
        executable: home.join("checked-client"),
        directory,
        theme: "light".into(),
    };
    let ctx = Context::default();
    let wait = |term: &mut Terminal, needle: &str| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            term.tick(&ctx);
            let mut display = String::new();
            for row in 0..term.screen.screen_lines() {
                for col in 0..term.screen.columns() {
                    display.push(
                        term.screen.grid()
                            [Point::new(alacritty_terminal::index::Line(row as i32), Column(col))]
                        .c,
                    );
                }
                display.push('\n');
            }
            if display.contains(needle) {
                break;
            }
            assert!(Instant::now() < deadline, "missing {needle} in {display}");
            thread::sleep(Duration::from_millis(20));
        }
    };
    let palette = |term: &mut Terminal, action: &str| {
        term.send(b"\x1b[112;6u".to_vec());
        wait(term, "Type to search");
        term.send(action.as_bytes().to_vec());
        wait(term, action);
        term.send(vec![13]);
    };

    // Launch from an ordinary terminal first. Only the fixture programs and
    // system tools are on its path, so no installed agent can start.
    let mut first = Terminal::with_pixels(
        Profile::Custom {
            executable: "/usr/bin/env".into(),
            args: vec![
                format!("PATH={}/.local/bin:/usr/bin:/bin", home.display()),
                cli.display().to_string(),
                project.display().to_string(),
            ],
        },
        None,
        false,
    );
    // Start's own row: an empty window always shows it, where the walkthrough's
    // foot (its Getting Started guide) falls below a terminal this short once
    // the agents found are listed under its first step.
    wait(&mut first, "Start an Agent");
    palette(&mut first, "Open Codex");
    wait(&mut first, "fixture-agent-");
    let started = std::fs::read_to_string(home.join("starts")).unwrap();
    first.disconnect();
    let sessions = Command::new(&cli)
        .arg("--desktop-sessions")
        .output()
        .unwrap();
    let sessions: Vec<(PathBuf, String)> = serde_json::from_slice(&sessions.stdout).unwrap();
    let (_, id) = sessions
        .into_iter()
        .find(|(path, _)| path == &project)
        .unwrap();
    let mut attached = Terminal::with_pixels(local(project), Some(id.clone()), false);
    wait(&mut attached, &format!("fixture-agent-{}", started.trim()));
    assert_eq!(attached.identity(), Some(id.as_str()));
    attached.disconnect();

    // A folder with no remaining jobs must still list installed agents.
    let fresh = home.join("fresh");
    std::fs::create_dir(&fresh).unwrap();
    let mut next = Terminal::with_pixels(local(fresh), None, false);
    wait(&mut next, "Start an Agent");
    palette(&mut next, "List Agents");
    wait(&mut next, "Claude Code");
    wait(&mut next, "Codex");
    palette(&mut next, "Open Claude Code");
    wait(&mut next, "fixture-agent-");
    std::fs::write(home.join("done"), "").unwrap();
    next.disconnect();
}

#[cfg(all(test, unix))]
#[test]
fn compass_asks_again_until_the_editor_shows_it() {
    // An editor that lets the first show go by, as one that wasn't ready for it
    // does, and shows Compass on the next. Nothing else Desktop sends has a `u`.
    let shown =
        r#"{"compass":true,"can_keep":false,"has_jobs":false,"dirty":false,"quit_result":"idle"}"#;
    let mut term = Terminal::stand_in(
        r#"{"compass":false,"can_keep":false,"has_jobs":false,"dirty":false,"quit_result":"idle"}"#,
        r#"n=0
while c=$(dd bs=1 count=1 2>/dev/null) && [ -n "$c" ]; do
    [ "$c" = u ] || continue
    n=$((n + 1))
    [ "$n" -ge 2 ] && printf '\033]777;cellix;1;state;%s\033\\' "$2"
done"#,
        shown,
    );
    let ctx = Context::default();
    assert_eq!(term.compass_state(), Some(false));
    term.set_compass(true);
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while term.compass_state() != Some(true) {
        term.tick(&ctx);
        assert!(
            std::time::Instant::now() < end,
            "Compass was asked for once"
        );
        thread::sleep(Duration::from_millis(20));
    }
    // Shown, it isn't asked for again.
    assert!(term.opening_compass.is_none());
}

/// A workspace Desktop draws itself, over a child that plays its server: the frame shows
/// once the server welcomes it; when the link drops the last frame stays, marked stale and
/// taking no input, through Retry's reattaching (which asks for the same server by its
/// identity), until the new link's first frame, a whole one, replaces it.
#[cfg(all(test, unix))]
#[test]
fn desktop_keeps_the_last_frame_while_reconnecting() {
    use crate::cellix_view::fake;
    const TOKEN: &str = "0123456789abcdef0123456789abcdef";
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("work");
    std::fs::create_dir(&folder).unwrap();
    let (first, second) = (fake::grid("code"), fake::grid("page"));
    let said =
        |grid: &cellix_render::Grid| fake::bytes(&[fake::welcome(TOKEN), fake::frame(grid, 1)]);
    std::fs::write(dir.path().join("first"), said(&first)).unwrap();
    std::fs::write(
        dir.path().join("hello"),
        fake::bytes(&[fake::welcome(TOKEN)]),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("second"),
        fake::bytes(&[fake::frame(&second, 1)]),
    )
    .unwrap();
    // Hand off each phase explicitly. A slow test runner can spend longer than
    // the bridge's entire reconnect delay in a single tick.
    crate::bootstrap::tests::executable(
        dir.path(),
        "cellix",
        &format!(
            r#"d='{}'
if [ "$1" = --help ]; then echo "cellix attach --stdio"; exit 0; fi
printf '%s\n' "$*" >> "$d/runs"
if [ ! -e "$d/once" ]; then
  touch "$d/once"
  cat "$d/first"
  exit 1
fi
touch "$d/retrying"
while [ ! -e "$d/welcome" ]; do sleep 0.02; done
cat "$d/hello"
while [ ! -e "$d/redraw" ]; do sleep 0.02; done
cat "$d/second"
exec sleep 30"#,
            dir.path().display()
        ),
    );
    let profile = Profile::Local {
        executable: dir.path().join("cellix"),
        directory: folder.clone(),
        theme: "dark".into(),
    };
    let ctx = Context::default();
    let mut term = Terminal::new(profile, None);
    let until = |term: &mut Terminal, what: &str, done: &dyn Fn(&Terminal) -> bool| {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !done(term) {
            assert!(
                std::time::Instant::now() < deadline,
                "never {what}: {:?}",
                term.connection_state()
            );
            term.tick(&ctx);
            thread::sleep(Duration::from_millis(10));
        }
    };
    fn view(term: &Terminal) -> &crate::cellix_view::CellixView {
        term.view.as_ref().unwrap()
    }
    until(&mut term, "connected", &|t| {
        view(t).grid().is_some() && t.connection_state() != State::Connecting
    });
    assert_eq!(view(&term).grid(), Some(&first));
    // The link dropped: the last frame stays, stale, and nothing can be typed.
    until(&mut term, "dropped", &|t| {
        matches!(t.connection_state(), State::Blocked(_))
    });
    assert_eq!(term.identity(), Some(TOKEN));
    assert!(view(&term).stale());
    assert_eq!(view(&term).grid(), Some(&first));
    assert!(!term.writable());
    term.retry();
    assert_eq!(term.connection_state(), State::Reattaching);
    until(&mut term, "second child", &|_| {
        dir.path().join("retrying").exists()
    });
    assert_eq!(term.connection_state(), State::Reattaching);
    assert!(view(&term).stale(), "still the old frame while reattaching");
    assert_eq!(view(&term).grid(), Some(&first));
    assert!(!term.writable());
    std::fs::write(dir.path().join("welcome"), []).unwrap();
    until(&mut term, "welcome", &|t| {
        t.connection_state() == State::Restored
    });
    assert!(view(&term).stale());
    assert_eq!(view(&term).grid(), Some(&first));
    assert!(!term.writable());
    std::fs::write(dir.path().join("redraw"), []).unwrap();
    until(&mut term, "restored", &|t| {
        t.connection_state() == State::Restored && !view(t).stale()
    });
    assert_eq!(
        view(&term).grid(),
        Some(&second),
        "the new link's whole frame"
    );
    assert!(term.writable());
    let runs = std::fs::read_to_string(dir.path().join("runs")).unwrap();
    let runs: Vec<&str> = runs.lines().collect();
    let folder = folder.display();
    assert_eq!(
        runs,
        [
            format!("attach --stdio --theme dark {folder}"),
            format!("attach --stdio --runtime {TOKEN} --theme dark {folder}"),
        ]
    );
    term.disconnect();
}

/// A real bridge, a real workspace and egui's offscreen frames. A resize must
/// reach the server and come back as the right number of rows and columns.
#[cfg(all(test, unix, feature = "cli-smoke"))]
#[test]
fn desktop_resizes_a_workspace_over_the_stdio_bridge() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("project");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("from-bridge.txt"), "a real workspace").unwrap();
    let executable = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../target/debug/cellix")
        .canonicalize()
        .unwrap();
    let _served = crate::tests::Served::new(&executable, &[&folder]);
    let profile = Profile::Local {
        executable,
        directory: folder.clone(),
        theme: "dark".into(),
    };
    let mut term = Terminal::pending(profile, None, true);
    term.view = Some(crate::cellix_view::CellixView::new(
        Some("dark".into()),
        false,
    ));
    term.recovery.wire = true;
    let Some(Action::Launch {
        generation,
        mut command,
    }) = term.recovery.connect()
    else {
        panic!("no command")
    };
    command
        .env("HOME", dir.path())
        .env("XDG_CACHE_HOME", dir.path())
        .env("CELLIX_APART", "session");
    term.act(Some(Action::Launch {
        generation,
        command,
    }));
    let ctx = Context::default();
    let mut previous = None;
    for size in [vec2(1230., 720.), vec2(850., 524.)] {
        let until = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            term.tick(&ctx);
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                },
                |ui| term.show(ui, 14.),
            );
            out.textures_delta.clear();
            let view = term.view.as_ref().unwrap();
            let layout = view.layout().unwrap();
            let expected = (layout.cols, layout.rows);
            if term.live()
                && let Some(grid) = view.grid()
                && (grid.width(), grid.height()) == expected
                && grid.text().contains("from-bridge.txt")
            {
                assert_ne!(previous, Some(expected));
                previous = Some(expected);
                assert!(
                    out.shapes
                        .iter()
                        .any(|s| matches!(s.shape, egui::Shape::Mesh(_)))
                );
                assert_eq!(view.welcome().unwrap().runtime, term.identity().unwrap());
                assert!(term.session.is_none());
                break;
            }
            assert!(
                std::time::Instant::now() < until,
                "never drew at {expected:?}: {:?} {}",
                term.connection_state(),
                term.diagnostics()
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
    for open in [false, true, false] {
        if term.compass_state().is_some() {
            term.set_compass(open);
        }
        let until = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            term.tick(&ctx);
            let text = term.view.as_ref().unwrap().grid().unwrap().text();
            if term.compass_state() == Some(open) && text.contains("All projects") == open {
                break;
            }
            assert!(
                std::time::Instant::now() < until,
                "Compass {open} was {:?} in {text}",
                term.compass_state()
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
    term.disconnect();
}

/// Two kernels of one notebook that nobody saw end have the same title: their rows say which is
/// which by what a note says under it, its process and where to end it. No other row's detail
/// is taken, as it can hold an agent's words (#322).
#[test]
fn two_kernels_of_one_notebook_are_told_apart() {
    use cellix_wire::{InboxItem, InboxKind, InboxTarget, Summary};
    let item = |key: &str, detail: &str| InboxItem {
        kind: InboxKind::Finished,
        key: key.into(),
        title: "The kernel of analysis.ipynb may still run".into(),
        detail: detail.into(),
        ago_ms: 0,
        target: InboxTarget::Session(String::new()),
        answerable: false,
        folder: String::new(),
        place: String::new(),
        here: true,
        occurrence: 1,
        words: Vec::new(),
        allow_once: false,
        reject_once: false,
    };
    let summary = Summary {
        inbox: vec![
            item("kernel:a-1", "Process 41\u{1b} wasn't seen to end"),
            item("kernel:a-2", "Process 42 wasn't seen to end"),
            item("done:x", "an agent's words"),
        ],
        ..Summary::default()
    };
    let alerts = alerts_of(&summary);
    let said: Vec<_> = alerts.iter().map(|item| item.detail.as_deref()).collect();
    assert_eq!(
        said,
        [
            Some("Process 41 wasn't seen to end"),
            Some("Process 42 wasn't seen to end"),
            None
        ]
    );
}

#[test]
fn desktop_reads_quit_compass_and_bounded_alerts_from_the_server_summary() {
    use cellix_wire::{InboxItem, InboxKind, InboxTarget, QuitState, Summary};
    let mut summary = Summary {
        compass: true,
        quit: QuitState {
            can_keep: true,
            has_jobs: true,
            dirty: true,
            result: cellix_wire::QuitResult::Pending,
            ..QuitState::default()
        },
        ..Summary::default()
    };
    for n in 0..105 {
        summary.inbox.push(InboxItem {
            kind: if n == 104 {
                InboxKind::Permission
            } else {
                InboxKind::Finished
            },
            key: format!("private-key-{n}"),
            title: format!("Row {n}\n{}", "é".repeat(200)),
            detail: String::new(),
            ago_ms: 3401,
            target: InboxTarget::Unknown,
            answerable: false,
            folder: String::new(),
            place: String::new(),
            here: true,
            occurrence: 0,
            words: Vec::new(),
            allow_once: false,
            reject_once: false,
        });
    }
    let state = client_state_of(&summary);
    assert_eq!(state.compass, Some(true));
    assert!(state.dirty && state.can_keep && state.has_jobs);
    assert_eq!(state.quit_result, QuitResult::Pending);
    let alerts = alerts_of(&summary);
    assert_eq!(alerts.len(), 100);
    assert!(alerts[0].title.starts_with("Row 5"));
    assert!(!alerts[0].needs);
    assert!(alerts[99].needs);
    assert_eq!(alerts.iter().filter(|a| a.needs).count(), 1);
    for (n, alert) in (5..).zip(&alerts) {
        assert!(alert.title.starts_with(&format!("Row {n}")), "in order");
        assert_eq!(alert.title.chars().count(), 160);
        assert!(!alert.title.chars().any(char::is_control));
        assert_eq!(alert.age, 3);
        assert_eq!(alert.id.len(), 16);
        assert!(alert.id.bytes().all(|b| b.is_ascii_hexdigit()));
    }
    summary.inbox.last_mut().unwrap().ago_ms += 1000;
    assert_eq!(alerts_of(&summary)[99].id, alerts[99].id);
    assert_eq!(alerts[99].announce, None);
    let mut previous = summary.clone();
    previous.announce = Some(vec!["private-key-104".into(), "gone".into()]);
    summary.announce = Some(vec![]);
    summary.carry_announcements(&previous);
    summary.carry_announcements(&previous);
    assert_eq!(summary.announce.as_ref().unwrap(), &["private-key-104"]);
    let routed = alerts_of(&summary);
    assert_eq!(routed[99].announce, Some(true));
    assert_eq!(routed[98].announce, Some(false));
    // A row that names no agent's tab is one whose tab isn't known: its button says so.
    assert!(!routed[99].unknown_tab, "an older workspace's says nothing");
    for (name, unknown) in [("Claude Code", false), ("", true)] {
        summary.inbox.last_mut().unwrap().target = InboxTarget::Session(name.into());
        assert_eq!(alerts_of(&summary)[99].unknown_tab, unknown, "{name:?}");
    }
}

#[test]
#[cfg(unix)]
fn desktop_falls_back_to_the_terminal_for_a_cli_without_attach() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("my 'work' $(echo hello)");
    std::fs::create_dir(&folder).unwrap();
    crate::bootstrap::tests::executable(
        dir.path(),
        "old-cellix",
        r#"
echo "$1" >> "$0.runs"
case "$1" in
--help) echo 'cellix --desktop-attach TOKEN dark|light|auto FOLDER'; exit 0 ;;
--desktop-attach)
    [ "$2" = 0123456789abcdef0123456789abcdef ] && [ -d "$4" ] && [ -t 0 ] || exit 73
    printf '\033]777;cellix;1;ready;%s\033\\' "$2"
    printf '\033]777;cellix;1;inbox;[]\033\\'
    exec sleep 15 ;;
*) exit 42 ;;
esac"#,
    );
    let ctx = Context::default();
    let token = "0123456789abcdef0123456789abcdef";
    for direct in [true, false] {
        let profile = Profile::Local {
            executable: dir.path().join("old-cellix"),
            directory: folder.clone(),
            theme: "dark".into(),
        };
        let mut term = Terminal::workspace(profile, Some(token.into()), direct);
        let until = std::time::Instant::now() + Duration::from_secs(8);
        while !term.live() {
            term.tick(&ctx);
            assert!(
                std::time::Instant::now() < until,
                "{:?}",
                term.connection_state()
            );
            thread::sleep(Duration::from_millis(10));
        }
        assert!(term.view.is_none() && term.session.is_some());
        assert_eq!(term.connection_state(), State::Restored);
        assert_eq!(term.identity(), Some(token));
        term.disconnect();
    }
    assert_eq!(
        std::fs::read_to_string(dir.path().join("old-cellix.runs")).unwrap(),
        "--help\n--desktop-attach\n--desktop-attach\n"
    );
}

#[test]
#[cfg(all(unix, feature = "cli-smoke"))]
fn direct_workspace_retries_the_original_folder_after_its_link_moves() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("project");
    let link = dir.path().join("alias");
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let _served = crate::tests::Served::new(&crate::tests::repo_cli(), &[&real]);
    let profile = Profile::Local {
        executable: std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../target/debug/cellix")
            .canonicalize()
            .unwrap(),
        directory: link.clone(),
        theme: "dark".into(),
    };
    let ctx = Context::default();
    let wait = |t: &mut Terminal| {
        let until = std::time::Instant::now() + Duration::from_secs(15);
        while !t.live() {
            t.tick(&ctx);
            assert!(
                !matches!(t.connection_state(), State::Blocked(_))
                    && std::time::Instant::now() < until,
                "{}",
                t.diagnostics()
            );
            thread::sleep(Duration::from_millis(10));
        }
    };
    let mut term = Terminal::workspace(profile, None, true);
    wait(&mut term);
    let id = term.identity().unwrap().to_owned();
    let mut other = Terminal::workspace(
        Profile::Local {
            executable: std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../target/debug/cellix")
                .canonicalize()
                .unwrap(),
            directory: real,
            theme: "dark".into(),
        },
        Some(id.clone()),
        true,
    );
    wait(&mut other);
    term.disconnect();
    std::fs::remove_file(link).unwrap();
    term.retry();
    wait(&mut term);
    assert_eq!(term.identity(), Some(id.as_str()));
    assert_eq!(term.connection_state(), State::Restored);
    term.disconnect();
    other.disconnect();
}

#[test]
#[cfg(unix)]
fn the_folder_in_an_ssh_welcome_survives_retry_and_keep_running() {
    use crate::cellix_view::Heard;
    use crate::{Bookmark, Desktop, Kind};
    let base = tempfile::tempdir().unwrap();
    let path = base.path().join("desktop.json");
    let ctx = Context::default();
    let mut app = Desktop::load(path.clone(), &ctx).unwrap();
    let entry = Bookmark {
        name: "workplace".into(),
        space: "Personal".into(),
        host: "cloud".into(),
        directory: "~/workplace".into(),
        kind: Kind::Ssh,
        ..Default::default()
    };
    let mut client = Terminal::pending(crate::profile(&entry, app.library.theme), None, true);
    client.prepare_view();
    let Some(Action::Launch { generation, .. }) = client.recovery.connect() else {
        panic!("no connection")
    };
    let id = "a".repeat(32);
    let welcome = |folder: &str| {
        Heard::Welcomed(cellix_wire::Welcome {
            major: cellix_wire::MAJOR,
            minor: cellix_wire::MINOR,
            version: "0.38.0".into(),
            runtime: id.clone(),
            view: 1,
            folder: folder.to_owned(),
        })
    };
    let folder = "/workplace/my project";
    client.hear(&ctx, generation, welcome(folder));
    client.hear(&ctx, generation + 1, welcome("/different"));
    assert_eq!(client.identity(), Some(id.as_str()));
    app.open_client(entry.clone(), client);
    app.save_changes();
    // Saving must not rename the live workspace or move its selection.
    assert_eq!(app.tabs[0].entry.directory, entry.directory);
    let client = &mut app.tabs[0].client;
    client.disconnect();
    let Some(Action::Launch { command, .. }) = client.recovery.retry() else {
        panic!("no retry")
    };
    let script = command.get_args().last().unwrap().to_string_lossy();
    assert!(script.contains(folder) && script.contains(&id) && !script.contains("/different"));
    let saved = crate::Library::load(&path).unwrap();
    assert_eq!(saved.tabs[0].0.name, entry.name);
    assert_eq!(saved.tabs[0].0.directory, folder);
    assert_eq!(saved.tabs[0].1.as_deref(), Some(id.as_str()));
}

#[test]
#[cfg(all(unix, feature = "cli-smoke"))]
fn restart_saves_before_launch_and_rejoins_the_same_running_agent() {
    use crate::{Bookmark, Desktop, Library, TEST_CLI};
    use cellix_wire::{ClientMsg, Input, Key, Mods};
    let _serial = crate::quit::SERIAL
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let home = dir.path().canonicalize().unwrap();
    let project = home.join("project");
    let bin = home.join("bin");
    std::fs::create_dir(&project).unwrap();
    std::fs::create_dir(&bin).unwrap();
    let cli = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../target/debug/cellix")
        .canonicalize()
        .unwrap();
    // Its server runs as the stand-in's environment says.
    let _served = crate::tests::Served::new(&cli, &[&project])
        .env("HOME", &home)
        .env("TMPDIR", &home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_CACHE_HOME", home.join("cache"));
    crate::bootstrap::tests::executable(
        &bin,
        "codex",
        r#"
echo "$$" >> "$HOME/starts"
echo "restart-agent-$$"
while [ -d "$HOME" ] && [ ! -e "$HOME/done" ]; do sleep 0.1; done"#,
    );
    crate::bootstrap::tests::executable(
        &bin,
        "cellix",
        &format!(
            r#"
export HOME='{home}' PATH='{home}/bin:/usr/bin:/bin' TMPDIR='{home}'
export XDG_CONFIG_HOME="$HOME/.config" XDG_CACHE_HOME="$HOME/cache" CELLIX_SHELL_PATH=read CELLIX_APART=session
exec '{cli}' "$@""#,
            home = home.display(),
            cli = cli.display()
        ),
    );
    crate::bootstrap::tests::executable(
        &bin,
        "desktop",
        &format!(
            "cp '{0}/desktop.json' '{0}/launch.tmp' && mv '{0}/launch.tmp' '{0}/launch.json'",
            home.display()
        ),
    );
    TEST_CLI.with(|cli| *cli.borrow_mut() = Some(bin.join("cellix")));
    let path = home.join("desktop.json");
    let ctx = Context::default();
    let mut app = Desktop::load(path.clone(), &ctx).unwrap();
    app.updates.launch = Some(bin.join("desktop"));
    app.open(
        Bookmark {
            name: "Orchard".into(),
            space: "Personal".into(),
            directory: project.display().to_string(),
            ..Default::default()
        },
        None,
    );
    let wait = |t: &mut Terminal, want: &str| {
        let until = std::time::Instant::now() + Duration::from_secs(12);
        loop {
            t.tick(&ctx);
            let text = t
                .view
                .as_ref()
                .and_then(|v| v.grid())
                .map(|g| g.text())
                .unwrap_or_default();
            if t.live() && t.client_state().is_some() && text.contains(want) {
                return;
            }
            assert!(
                std::time::Instant::now() < until,
                "missing {want} {} {text}",
                t.diagnostics()
            );
            thread::sleep(Duration::from_millis(10));
        }
    };
    let t = &mut app.tabs[0].client;
    wait(t, "");
    let id = t.identity().unwrap().to_owned();
    let send = |t: &mut Terminal, i| assert!(t.view.as_mut().unwrap().send(&ClientMsg::Input(i)));
    send(
        t,
        Input::Key {
            key: Key::Char('p'),
            mods: Mods {
                ctrl: true,
                shift: true,
                ..Default::default()
            },
            repeat: false,
        },
    );
    wait(t, "Type to search");
    send(t, Input::Text("Open Codex".into()));
    wait(t, "Open Codex");
    send(
        t,
        Input::Key {
            key: Key::Enter,
            mods: Mods::default(),
            repeat: false,
        },
    );
    wait(t, "restart-agent-");
    let started = std::fs::read_to_string(home.join("starts")).unwrap();
    app.restart_now(&ctx);
    let record = home.join("launch.json");
    for _ in 0..600 {
        for t in &mut app.tabs {
            t.tick(&ctx);
        }
        app.advance_close(&ctx);
        if record.is_file() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert!(app.tabs.is_empty() && record.is_file(), "{}", app.error);
    let saved = Library::load(&record).unwrap();
    assert!(saved.kept && saved.tabs[0].1.as_deref() == Some(&id));
    drop(app);
    let mut next = Desktop::load(path, &ctx).unwrap();
    let client = &mut next.tabs[0].client;
    wait(client, &format!("restart-agent-{}", started.trim()));
    assert_eq!(client.identity(), Some(id.as_str()));
    assert_eq!(
        std::fs::read_to_string(home.join("starts")).unwrap(),
        started
    );
    std::fs::write(home.join("done"), "").unwrap();
    client.disconnect();
    TEST_CLI.with(|cli| *cli.borrow_mut() = None);
}

#[test]
fn command_arrows_reach_the_client_and_the_shell_on_desktop() {
    let cmd = Modifiers::MAC_CMD | Modifiers::COMMAND;
    for (key, arrow, end, ctrl) in [
        (Key::ArrowLeft, 'D', 'H', false),
        (Key::ArrowRight, 'C', 'F', false),
        (Key::ArrowUp, 'A', 'H', true),
        (Key::ArrowDown, 'B', 'F', true),
    ] {
        for shift in [false, true] {
            let m = if shift { cmd | Modifiers::SHIFT } else { cmd };
            let mode = TermMode::ALT_SCREEN;
            let client = terminal_key(key, m, mode, true);
            let number = if shift { 10 } else { 9 };
            assert_eq!(client, Some(format!("\x1b[1;{number}{arrow}").into_bytes()));
            let target = if end == 'H' { Key::Home } else { Key::End };
            let modifiers = Modifiers {
                ctrl,
                shift,
                ..Modifiers::NONE
            };
            assert_eq!(
                terminal_key(key, m, mode, false),
                key_bytes(target, modifiers, false)
            );
        }
    }
}

/// The workspace that launched a console is not a sibling of it, though its own channel makes
/// the console active before its Welcome comes (a direct launch has a channel and no session):
/// the older-helper warning stays for it until it is shown.
#[test]
#[cfg(unix)]
fn a_launcher_with_its_own_channel_is_never_taken_for_a_sibling() {
    let ctx = Context::default();
    let mut term = Terminal::pending(
        Profile::Vitrine {
            picker: false,
            machine: "Linux".into(),
            keepalive: 15,
            directory: "~/dev".into(),
            theme: "dark".into(),
        },
        None,
        false,
    );
    // A guest whose tty is raw with no echo first: the loader's line must not come back to the
    // console as input, which it would refuse as not a channel's.
    let dir = tempfile::tempdir().unwrap();
    let ready = dir.path().join("ready");
    let mut idle = std::process::Command::new("sh");
    idle.args([
        "-c",
        &format!("stty raw -echo; : > '{}'; sleep 30", ready.display()),
    ]);
    let pty = Pty::start(idle, 1, PtySize::default(), false).unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !ready.exists() {
        assert!(
            std::time::Instant::now() < until,
            "the guest never went raw"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let channel = term.link.start(pty, PtySize::default(), true, &[]).unwrap();
    let mut view = crate::cellix_view::CellixView::new(Some("dark".into()), true);
    term.stream_channel = Some(console::StreamChannel::connect(
        channel, &mut view, None, None,
    ));
    term.view = Some(view);
    term.recovery.sibling = false;
    assert!(term.link.active());
    term.tick(&ctx);
    assert!(
        !term.recovery.sibling,
        "its own channel made the console active, which is not a sibling's"
    );
    // One that has no channel of its own, on a console that is up, is a sibling. The console
    // stays up while another's channel is held.
    let other = term.stream_channel.take();
    term.view = None;
    term.tick(&ctx);
    assert!(term.recovery.sibling);
    drop(other);
}

/// On one workspace, the newer of a Go to Tab from Notifications and one from the Machine page
/// is the only one kept, and one that can't be sent is said.
#[test]
#[cfg(unix)]
fn desktop_keeps_only_the_newest_go_to_tab() {
    let dir = tempfile::tempdir().unwrap();
    let mut term = Terminal::fake_wire(dir.path());
    term.fake_away();
    term.look_at("program:b".into());
    assert!(term.looking.is_some());
    term.go_to_tab("a".into());
    assert!(term.looking.is_none() && term.going.is_some());
    term.look_at("program:b".into());
    assert!(term.going.is_none() && term.looking.is_some());
    // Too late to move anything: said.
    let long = std::time::Duration::from_secs(11);
    term.looking.as_mut().unwrap().1 = std::time::Instant::now().checked_sub(long).unwrap();
    term.look_when_live();
    assert!(term.looking.is_none());
    assert_eq!(term.going_and_said().1, Some(UNSEEN));
}
