//! A workspace's broker: the process that holds the folder's socket, so what agents and their
//! hooks ask of Cellix has somewhere to go however the window the person looks at comes and
//! goes. It runs apart from any terminal, as herdr's core does, and a hang-up doesn't reach it.
//!
//! Windows attach to it with `attach`, one connection each kept open, and it passes each
//! request it can't answer itself to the window attached last, which answers it as it would
//! have on its own socket. The one attached last is the one in front of the person; one
//! attached before may be out of sight, in tmux or behind an SSH link that dropped. When it
//! leaves, the one before it is in front again, and each is told when that changes.
//!
//! The broker ends once no window is attached, nothing it was asked is still under way, and
//! whoever started it says nothing it looks after is running.

use std::collections::HashMap;
use std::io::{self, BufRead, Write};
#[cfg(unix)]
use std::io::{BufReader, ErrorKind};
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;
#[cfg(unix)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
#[cfg(unix)]
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

#[cfg(unix)]
use crate::SharedComments;
use crate::team;

/// What a window sends first to attach to a broker, rather than ask it one thing.
pub const ATTACH: &str = "attach";
/// The attach protocol's version: a window and a broker that differ don't attach. 2 since the
/// folder's broker became its workspace's server, which holds the workspace's own `App`: a
/// window of before then, holding an `App` of its own, is refused and says so.
pub const PROTOCOL: u32 = 2;
/// The protocol of brokers before servers, which a passive look is still answered in: it's
/// never in front and is passed no requests, so it only learns the identity, as Desktop's
/// discovery of before asks it.
const PASSIVE_PROTOCOL: u32 = 1;
/// The first line of a client attaching to the workspace's server, after which the
/// connection speaks the server's own protocol (`cellix_wire::GREETING`).
pub const VIEW: &str = "view 1";
/// How long a window waits for a broker to say it's attached.
const WELCOME_TIME: Duration = Duration::from_secs(2);
/// How long a window waits for a broker it started to answer, when it can't tell whether that
/// still runs.
const START_TIME: Duration = Duration::from_secs(5);
/// How long a window waits at most for a broker it started that still runs: a first start
/// after an update, or one on a busy machine, took past the 5 s it once had, and the window
/// then held the folder itself, without a server (`cellix::server::START_MOST`).
const START_MOST: Duration = Duration::from_secs(60);

/// What a window's `launch` started: whether it still runs, when that can be told.
pub trait Launched {
    /// `None` when it can't be told: the window then waits `START_TIME`, as it always did.
    fn running(&self) -> Option<bool> {
        None
    }
}

impl Launched for () {}

impl<F: Fn() -> Option<bool>> Launched for F {
    fn running(&self) -> Option<bool> {
        self()
    }
}
/// How long a broker with nothing to do waits before it ends, so a window that's starting
/// again, or a hook that's on its way, finds it.
const IDLE: Duration = Duration::from_secs(2);

/// A window's word as it attaches.
#[derive(Debug, Serialize, Deserialize)]
pub struct Attach {
    pub protocol: u32,
    pub version: String,
    /// Never in front: an editor for another program, which is gone in a moment.
    #[serde(default)]
    pub passive: bool,
    /// The person said agents here may always start others, as this window keeps it.
    #[serde(default)]
    pub always: bool,
    /// A pane inside an agent's own window: its input comes as `pane` requests, which go to
    /// it whichever window is in front.
    #[serde(default)]
    pub pane: bool,
    /// Cellix Desktop's window, rather than one in a terminal.
    #[serde(default)]
    pub desktop: bool,
}

/// Whether this process is Cellix Desktop's window, which it says as it attaches.
static DESKTOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Marks this process as Cellix Desktop's window, before it attaches.
pub fn mark_desktop() {
    DESKTOP.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// What a window, or anything else here, asks a broker to hear which windows show the folder.
pub const WINDOWS: &str = "windows";
/// What `cellix server ls` asks a folder's server: its process, version, start and windows.
pub const SERVER: &str = "server";

/// A folder's server as it says itself, for `cellix server ls`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerFacts {
    pub pid: u32,
    pub version: String,
    /// When it started, in seconds since 1970.
    pub started: u64,
    pub desktop: usize,
    pub terminal: usize,
    /// What stopping it ends, by name: every agent and job in its side pane, hosted or its
    /// own. None from a server before it said, or before it first counted: unknown, never
    /// none (Codex on #107, 12).
    #[serde(default)]
    pub running: Option<Vec<String>>,
    /// Which windows and which of what runs they are, each by an identity no other has while
    /// the server runs: one finished and another of the same name started, or one window
    /// closed and another opened, is another stop set (Codex's recheck of #107, 10). None
    /// from a server before it said.
    #[serde(default)]
    pub members: Option<Vec<String>>,
    /// The folder it keeps its sessions in, in its own cache, which a command run where
    /// `XDG_CACHE_HOME` or `HOME` is another can't work out: what a stop leaves running is
    /// looked for there (#285). None from a server before it said, or a path that isn't text.
    #[serde(default)]
    pub kept: Option<String>,
    /// Those of `running` a stop may not reach, by name: started, with no tab, still starting or
    /// not answering (#347). No part of what the token names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub may_run_on: Vec<String>,
}

/// What a server would end if stopped, as it last counted: by name, to be said, and by
/// identity, to be told apart (`ServerFacts::running`, `members`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StopSet {
    pub running: Vec<String>,
    pub members: Vec<String>,
    /// `ServerFacts::may_run_on`.
    pub may_run_on: Vec<String>,
}

/// What names a server's stop set, for `cellix server ls` and the server itself: the same
/// server, windows and things running give the same token, and any change another. `running`
/// is None where only the jobs under a host could be seen, and `members` where the server
/// didn't say who they are.
pub fn stop_token(
    runtime: &str,
    pid: Option<u32>,
    windows: Option<usize>,
    running: Option<&[String]>,
    members: Option<&[String]>,
) -> String {
    let sorted = |list: Option<&[String]>| {
        list.map(|list| {
            let mut list = list.to_vec();
            list.sort();
            list
        })
    };
    let said =
        serde_json::json!([runtime, pid, windows, sorted(running), sorted(members)]).to_string();
    let hash = said.bytes().fold(0xcbf29ce484222325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
    });
    format!("{hash:016x}")
}

/// What names the windows a broker counts: the broker, by when it started and its process, and
/// each window by its id, so the same windows give the same name and a window replaced by
/// another, or a broker by another, a different one, though the counts stay (Codex's r4 look
/// at #107, 4).
fn windows_named(started: u64, ids: impl Iterator<Item = u64>) -> String {
    let mut ids: Vec<u64> = ids.collect();
    ids.sort_unstable();
    let said = serde_json::json!([std::process::id(), started, ids]).to_string();
    let hash = said.bytes().fold(0xcbf29ce484222325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
    });
    format!("{hash:016x}")
}

/// The windows showing a folder, as its broker counts them: Cellix Desktop's and the others,
/// in terminals or in an agent's own window. Editors for another program aren't counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Showing {
    pub desktop: usize,
    pub terminal: usize,
}

/// What the broker does with a request before any window sees it.
pub enum Own {
    /// Answered by the broker: the line that answers it comes on this.
    Answer(Receiver<String>),
    /// Taken in by the broker, and passed on to the window in front as well.
    Pass,
}

/// What a broker does with a request, or None to pass it on.
pub type Owns = Box<dyn Fn(&str, Option<u32>) -> Option<Own> + Send + Sync>;

/// What a server does with a client that attached to it with `VIEW`: the connection's reading
/// half, with what was read past the first line still in it, its writing half, and what shuts it
/// both ways from any thread, as a write may stand in it for good (#411).
pub type Views = Box<dyn Fn(Box<dyn io::Read + Send>, Box<dyn Write + Send>, Shut) + Send + Sync>;

/// Shuts a connection both ways.
pub type Shut = Arc<dyn Fn() + Send + Sync>;

/// What a broker answers or takes in itself, and where it hears from windows.
pub struct Desk {
    pub own: Owns,
    /// Enqueues a window message alongside calls. Must never wait for the desk:
    /// the route can hold its window lock here.
    pub heard: Box<dyn Fn(Heard) + Send + Sync>,
    /// Where clients of the workspace's server go, if it takes them.
    pub views: Option<Views>,
    /// Windows attached over the view protocol. The server's own App
    /// stays attached to the broker even when no window is showing it.
    pub showing: Arc<Mutex<Showing>>,
    /// What the server would end if stopped, as it last counted (`ServerFacts::running`).
    pub jobs: Arc<Mutex<Option<StopSet>>>,
    /// Where it keeps its sessions (`ServerFacts::kept`).
    pub kept: Option<String>,
    /// Set by the server when it ends of its own accord, as on `Shutdown`: the route ends with
    /// it, whoever is attached.
    pub stop: Arc<std::sync::atomic::AtomicBool>,
}

/// What the broker's desk hears from its windows.
#[derive(Debug)]
pub enum Heard {
    Word(Word),
    /// How many windows are attached, as one comes or goes, and whether any keeps that agents
    /// may always start others.
    Windows {
        count: usize,
        always: bool,
    },
}

/// What a window tells its broker of its own accord.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Word {
    /// The person's last key in an agent's session was `ago_ms` ago, and they've begun
    /// `draft` characters of a prompt there: a message to it waits.
    Typed {
        name: String,
        ago_ms: u64,
        draft: usize,
    },
    /// The person's answer to the card that asks whether an agent may start.
    Consent { key: String, choice: String },
}

/// What a broker tells its windows of its own accord.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Note {
    /// A line for the status bar.
    Said { text: String },
    /// An agent wants to start another: the card that asks the person, under `key`, with
    /// what's to start, and the line that waits with what else waits for them.
    Consent {
        key: String,
        title: String,
        detail: String,
        /// The tab of the agent that asks, by its name.
        session: String,
        /// The agent that asks, by the name other agents reach it by.
        caller: Option<String>,
        start: serde_json::Value,
    },
    /// The card under `key` no longer asks: answered, or let go unanswered.
    Unasked { key: String },
    /// The broker started a session here, held at `socket`, for windows to show.
    Joined { socket: PathBuf },
    /// Agents here may always start others without asking.
    Always { on: bool },
}

/// The windows attached to a broker, for its desk to tell.
#[derive(Clone)]
pub struct Windows(Arc<Mutex<State>>);

impl Windows {
    /// Tells every window.
    pub fn tell_all(&self, note: &Note) {
        if let Ok(state) = self.0.lock() {
            for window in &state.windows {
                window.tell(&ToWindow::Note { note: note.clone() });
            }
        }
    }

    /// Whether any window is attached.
    pub fn any(&self) -> bool {
        self.0.lock().is_ok_and(|state| !state.windows.is_empty())
    }

    /// Which windows show the folder and what names them, as `WINDOWS` answers it, read in
    /// this process: `views` are the server's own, which it counts. A server asking its own
    /// socket under load was told nothing, and a Stop with the token it had just shown was
    /// refused for it (the Keep Running test, #107's merge). None where it can't be told
    /// (`within`).
    pub fn showing_named(&self, views: Showing) -> Option<(Showing, String)> {
        Some(showing_named_in(&*self.within()?, views))
    }

    /// What `cellix server ls` is told of this server, as `SERVER` answers it, read in this
    /// process: `views` are the server's own windows, and `set` what stopping it ends, as it last
    /// counted. A server asking itself over its own socket whether it may end was told nothing
    /// under load, and a stop it had listed was refused for it (claude-5 on #107's merge). None
    /// where it can't be told (`within`).
    pub fn facts(&self, views: Showing, set: Option<StopSet>) -> Option<ServerFacts> {
        Some(facts_in(&*self.within()?, views, set))
    }

    /// The route's state, waited for no longer than a look at another's socket is: the route
    /// holds it while it writes to a window, which a window that doesn't read can hold up, and
    /// one that can't be had in time can't be told, never waited on (Codex on #107's Stop fix,
    /// 6). None then, or if it's poisoned.
    fn within(&self) -> Option<std::sync::MutexGuard<'_, State>> {
        let by = Instant::now() + LOOK;
        loop {
            match self.0.try_lock() {
                Ok(state) => return Some(state),
                Err(std::sync::TryLockError::Poisoned(_)) => return None,
                Err(std::sync::TryLockError::WouldBlock) if Instant::now() >= by => return None,
                Err(std::sync::TryLockError::WouldBlock) => {
                    // `std::thread`: the `use` above is Unix's, and this runs everywhere.
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
        }
    }

    /// Windows with no route behind them and none attached, for a test's server.
    #[doc(hidden)]
    pub fn unrouted() -> Windows {
        Windows(Arc::default())
    }

    /// Holds the route's state for `hold`, as a write to a window that doesn't read does.
    #[cfg(test)]
    fn held_for(&self, hold: Duration) {
        let _state = self.0.lock();
        std::thread::sleep(hold);
    }
}

/// How long a look at the windows showing a folder waits, on a socket or in this process.
const LOOK: Duration = Duration::from_millis(300);

/// In debug builds, for tests: a broker that answers `WINDOWS` past a window's `LOOK`, as one
/// on a loaded machine can. The file `CELLIX_WINDOWS_LATE_FOR_TEST` names says how many answers
/// are still to come late, and each takes one. A release build never reads it.
fn late_for_test() {
    #[cfg(debug_assertions)]
    {
        static COUNTED: Mutex<()> = Mutex::new(());
        let Some(path) = std::env::var_os("CELLIX_WINDOWS_LATE_FOR_TEST") else {
            return;
        };
        let late = {
            let _counted = COUNTED.lock();
            let left = (std::fs::read_to_string(&path).ok())
                .and_then(|left| left.trim().parse::<u32>().ok())
                .unwrap_or(0);
            left > 0 && std::fs::write(&path, (left - 1).to_string()).is_ok()
        };
        if late {
            // `std::thread`: the `use` above is Unix's, as `within` says.
            std::thread::sleep(LOOK * 2);
        }
    }
}

/// What `WINDOWS` answers of `state`, with the server's own `views`.
fn showing_named_in(state: &State, views: Showing) -> (Showing, String) {
    let shown = state.windows.iter().filter(|w| !w.passive && !w.own);
    let (desktop, terminal): (Vec<&Window>, Vec<&Window>) = shown.partition(|w| w.desktop);
    let named = windows_named(
        state.started,
        (desktop.iter().chain(&terminal)).map(|w| w.id),
    );
    let showing = Showing {
        desktop: desktop.len() + views.desktop,
        terminal: terminal.len() + views.terminal,
    };
    (showing, named)
}

/// What `SERVER` answers of `state`, with the server's own `views` and stop set.
fn facts_in(state: &State, views: Showing, set: Option<StopSet>) -> ServerFacts {
    let shown = state.windows.iter().filter(|w| !w.passive && !w.own);
    let (desktop, terminal): (Vec<&Window>, Vec<&Window>) = shown.partition(|w| w.desktop);
    let members = set.as_ref().map(|set| {
        let windows = (desktop.iter().chain(&terminal)).map(|w| format!("w{}", w.id));
        (set.members.iter().cloned()).chain(windows).collect()
    });
    ServerFacts {
        pid: std::process::id(),
        version: env!("CARGO_PKG_VERSION").into(),
        started: state.started,
        desktop: desktop.len() + views.desktop,
        terminal: terminal.len() + views.terminal,
        may_run_on: set
            .as_ref()
            .map(|set| set.may_run_on.clone())
            .unwrap_or_default(),
        running: set.map(|set| set.running),
        members,
        kept: None,
    }
}

/// What a look at the windows showing a folder found (`showing_looked`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Looked {
    /// The broker said, and what names them where it does: one before 0.40 doesn't.
    Said(Showing, Option<String>),
    /// Nothing listens there: no window shows it but those of this process.
    Nobody,
    /// Something listens and didn't say in time, or said what can't be read.
    CantTell,
}

/// The broker's answer to an attach.
#[derive(Debug, Serialize, Deserialize)]
struct Welcome {
    #[serde(default)]
    runtime: String,
    attached: bool,
    protocol: u32,
    /// Another window was in front, and this one is now.
    #[serde(default)]
    took: bool,
    #[serde(default)]
    error: String,
}

/// What the broker tells a window, one line each.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum ToWindow {
    /// A request for the window to answer as it would on its own socket.
    Request { id: u64, line: String },
    /// Whether this window is the one in front, whose agents' requests come to it.
    Front { front: bool },
    /// Something the broker says of its own accord.
    Note { note: Note },
}

/// What a window tells the broker, one line each.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum FromWindow {
    /// The answer to a request, or None where the window answers nothing, as its own socket
    /// closed without a word.
    Reply { id: u64, reply: Option<String> },
    /// Something the window says of its own accord.
    Word { word: Word },
}

struct Window {
    id: u64,
    /// The server's own `App`, attached from the same process: it doesn't keep the route.
    own: bool,
    passive: bool,
    desktop: bool,
    always: bool,
    pane: bool,
    out: Arc<Mutex<Box<dyn Write + Send>>>,
}

impl Window {
    fn tell(&self, said: &ToWindow) -> bool {
        let Ok(line) = serde_json::to_string(said) else {
            return false;
        };
        self.out
            .lock()
            .is_ok_and(|mut out| writeln!(out, "{line}").and_then(|()| out.flush()).is_ok())
    }
}

#[derive(Default)]
pub struct State {
    runtime: String,
    /// When this broker started, in seconds since 1970.
    started: u64,
    /// In the order they attached: the last that isn't passive is in front.
    windows: Vec<Window>,
    next: u64,
    /// Requests passed to a window and not yet answered: whose, who waits, and what was asked.
    waiting: HashMap<u64, (u64, Sender<Option<String>>, String)>,
    /// Requests being answered, by a window or not yet passed on.
    busy: usize,
    /// When it last had anything to do.
    idle_since: Option<Instant>,
    /// A window other than the server's own has attached, or a view has come: until one has,
    /// the broker waits `START_MOST` for it rather than `IDLE`, as the window that started it
    /// waits that long to reach it (claude-1's Linux check of batch 13).
    reached: bool,
    /// It's ending, having had nothing to do: a window that comes now isn't welcomed into it,
    /// and starts another.
    ending: bool,
}

impl State {
    fn front(&self) -> Option<&Window> {
        self.windows.iter().rev().find(|w| !w.passive)
    }

    fn front_id(&self) -> Option<u64> {
        self.front().map(|w| w.id)
    }

    /// Tells the window in front that it is, if it wasn't the one before.
    fn tell_front(&self, before: Option<u64>) {
        let now = self.front_id();
        if now == before {
            return;
        }
        for window in &self.windows {
            if Some(window.id) == before {
                window.tell(&ToWindow::Front { front: false });
            }
            if Some(window.id) == now {
                window.tell(&ToWindow::Front { front: true });
            }
        }
    }
}

/// What a request gets when its window leaves before answering: what that window's own socket
/// gave when it closed.
fn unanswered(line: &str) -> Option<String> {
    if line.starts_with("browser ") {
        return Some("error: The browser window closed".into());
    }
    if line.starts_with("agent ") {
        let fail = team::Answer::fail(team::code::FAILED, "Cellix closed before it answered");
        return Some(fail.line());
    }
    line.starts_with("plan ").then(|| "pass".to_string())
}

/// The broker for `root`: holds its socket until there's nothing left to do, then removes it.
/// Returns at once if another broker holds it already. `busy` says whether anything the broker
/// looks after still runs, such as an agent's session, which keeps it however long no window
/// is attached.
#[cfg(unix)]
pub fn serve(
    root: &Path,
    busy: impl Fn() -> bool,
    desk: Option<Desk>,
    ready: impl FnOnce(Windows),
) -> io::Result<()> {
    serve_after(root, None, || false, busy, desk, ready)
}

/// Whether a server `serve_after` started for `root` waits for the folder now: it says so just
/// before it does.
#[cfg(unix)]
pub fn waiting(root: &Path) -> bool {
    let marker = crate::socket_path(root).with_extension("after");
    in_private(&marker) && marker.exists()
}

/// Whether `path` is in the sockets' folder, seen to be this user's own with nobody else able to
/// write to it: what's in one another account made first says nothing of this user's servers
/// (0.40.1).
#[cfg(unix)]
fn in_private(path: &Path) -> bool {
    crate::ours(path).is_ok()
}

/// `serve`, but where another broker holds the folder, it waits up to `wait` for it to let go,
/// and takes the folder as it does: before a window that starts one of its own as that one
/// goes, as those only try (`cellix server restart --start`, #109). It stops waiting, and
/// serves nothing, once `given_up` says so.
#[cfg(unix)]
pub fn serve_after(
    root: &Path,
    wait: Option<Duration>,
    given_up: impl Fn() -> bool,
    busy: impl Fn() -> bool,
    desk: Option<Desk>,
    ready: impl FnOnce(Windows),
) -> io::Result<()> {
    use std::os::unix::net::{UnixListener, UnixStream};

    let path = crate::socket_path(root);
    let dir = path.parent().ok_or_else(|| io::Error::other("no parent"))?;
    crate::private_folder(dir)?;
    let lock = path.with_extension("broker");
    let taken = match wait {
        Some(wait) => Lock::wait(&lock, wait, given_up)?,
        None => Lock::take(&lock)?,
    };
    let Some(_lock) = taken else {
        return Ok(());
    };
    // Someone serves it already: a broker, or a Cellix from before brokers.
    if UnixStream::connect(&path).is_ok() {
        return Ok(());
    }
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    let made = crate::stamp(&std::fs::symlink_metadata(&path)?);
    let state = Arc::new(Mutex::new(State {
        runtime: crate::new_token()?,
        started: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
        idle_since: Some(Instant::now()),
        ..State::default()
    }));
    ready(Windows(state.clone()));
    let desk = Arc::new(desk);
    {
        let (state, desk) = (state.clone(), desk.clone());
        // Each connection is answered, even one that came as this ends: dropped unread, a
        // window took the silence for a Cellix from before brokers and held the folder itself.
        // One that attaches then is told the broker is ending (`State::ending`).
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                // Only this user's own programs: the sockets folder is closed to everyone else
                // already, and this holds even if it weren't.
                if !same_user(&stream) {
                    continue;
                }
                let (state, desk) = (state.clone(), desk.clone());
                thread::spawn(move || {
                    let reader = BufReader::new(stream.try_clone()?);
                    let peer = peer_pid(&stream).and_then(|pid| u32::try_from(pid).ok());
                    connection(reader, stream, &state, &desk, peer)
                });
            }
        });
    }
    // Ends under the lock a window attaches under, so none is welcomed into a broker that's
    // going, removing the socket when it's still this broker's.
    let end = |remove: bool| {
        let mut held = state.lock().ok();
        if let Some(state) = held.as_mut() {
            state.ending = true;
        }
        if remove {
            let _ = std::fs::remove_file(&path);
        }
        drop(held);
    };
    loop {
        thread::sleep(Duration::from_millis(250));
        // Another took the path, as a Cellix from before brokers does: it's theirs now. Or it's
        // gone, and nobody reaches this broker by it. A look that fails any other way says
        // neither, and is made again (Codex's noend review, 5).
        let ours = match std::fs::symlink_metadata(&path) {
            Ok(m) => crate::stamp(&m) == made,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            Err(_) => continue,
        };
        if !ours {
            end(false);
            return Ok(());
        }
        // The server ended of its own accord: the folder is free for the next.
        let stopped = desk
            .as_ref()
            .as_ref()
            .is_some_and(|d| d.stop.load(Ordering::Relaxed));
        if stopped {
            end(true);
            return Ok(());
        }
        let quiet = match state.lock() {
            Ok(mut state) => {
                // The server's own App is attached for as long as the server runs, so what
                // keeps the route then is the server's say, in `busy`.
                let windows = state.windows.iter().any(|w| !w.own);
                if windows || state.busy > 0 || busy() {
                    state.idle_since = None;
                    false
                } else {
                    let since = *state.idle_since.get_or_insert_with(Instant::now);
                    // Decided and done under the lock a window attaches under: one accepted
                    // as this ended was welcomed into a broker that was going, and found its
                    // socket gone at its next request. (`end`, done here as the lock is held.)
                    // Its first window is given as long to come as it gives itself to reach
                    // the broker it started: one held up past `IDLE` between the bind and its
                    // hello found the socket gone, and waited for nothing.
                    let idle = if state.reached { IDLE } else { START_MOST };
                    let quiet = since.elapsed() >= idle;
                    if quiet {
                        state.ending = true;
                        let _ = std::fs::remove_file(&path);
                    }
                    quiet
                }
            }
            Err(_) => {
                let _ = std::fs::remove_file(&path);
                true
            }
        };
        if quiet {
            return Ok(());
        }
    }
}

/// A view is read on a worker and written on another (`cellix_wire::Writers`). Closing
/// the writer must also wake a read blocked on its duplicate descriptor.
#[cfg(unix)]
struct ViewWriter(std::os::unix::net::UnixStream);

#[cfg(unix)]
impl Write for ViewWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

#[cfg(unix)]
impl Drop for ViewWriter {
    fn drop(&mut self) {
        let _ = self.0.shutdown(std::net::Shutdown::Both);
    }
}

/// One connection: a window attaching, a client of the server, or one request.
#[cfg(unix)]
fn connection(
    mut reader: impl BufRead + Send + 'static,
    out: std::os::unix::net::UnixStream,
    state: &Arc<Mutex<State>>,
    desk: &Option<Desk>,
    peer: Option<u32>,
) -> io::Result<()> {
    // Match the protected route before collecting its body. Existing window
    // protocols keep their own message formats and payload lengths.
    use std::io::Read;
    const NATIVE: &[u8] = b"harness-session ";
    let mut bytes = Vec::new();
    (&mut reader)
        .take(NATIVE.len() as u64)
        .read_until(b'\n', &mut bytes)?;
    const LEAD: &[u8] = b"harness-start ";
    if bytes == NATIVE || bytes.starts_with(LEAD) {
        // A lead grant consists of two hex digests and their space and newline.
        let max = if bytes == NATIVE {
            2049
        } else {
            LEAD.len() + 130 - bytes.len()
        };
        let count = (&mut reader)
            .take(max as u64 + 1)
            .read_until(b'\n', &mut bytes)?;
        if count == 0 || count > max || bytes.last() != Some(&b'\n') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "oversize native session request",
            ));
        }
    } else if bytes.last() != Some(&b'\n') {
        reader.read_until(b'\n', &mut bytes)?;
    }
    let line =
        String::from_utf8(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let line = line.trim_end().to_string();
    if line == VIEW {
        // Handed to the server's own listener, with what was read past this line, and the
        // binary protocol begins. A broker with no server closes it unanswered. A view is a
        // window come too: from here, the server ends `IDLE` after its last.
        if let Some(views) = desk.as_ref().and_then(|desk| desk.views.as_ref()) {
            if let Ok(mut state) = state.lock() {
                state.reached = true;
            }
            out.set_write_timeout(Some(START_TIME))?;
            let end = out.try_clone()?;
            let shut = Arc::new(move || {
                let _ = end.shutdown(std::net::Shutdown::Both);
            });
            views(Box::new(reader), Box::new(ViewWriter(out)), shut);
        }
        return Ok(());
    }
    let out = Box::new(out);
    let own = desk.as_ref().is_some_and(|d| d.views.is_some()) && peer == Some(std::process::id());
    match line.split_once(' ') {
        Some((ATTACH, said)) => attached(reader, out, state, desk, said, None, own),
        Some(("attach-runtime", body)) => {
            let (expected, said) = body
                .split_once(' ')
                .ok_or_else(|| io::Error::other("missing runtime"))?;
            attached(reader, out, state, desk, said, Some(expected), own)
        }
        _ => request(out, state, desk, &line, peer),
    }
}

/// A request from an agent, its hook or the CLI, passed to the window in front. With no
/// window, the connection closes with no answer, as no Cellix on the folder did.
fn request(
    mut out: Box<dyn Write + Send>,
    state: &Arc<Mutex<State>>,
    desk: &Option<Desk>,
    line: &str,
    peer: Option<u32>,
) -> io::Result<()> {
    let views = || {
        desk.as_ref()
            .and_then(|desk| desk.showing.lock().ok().map(|s| *s))
            .unwrap_or_default()
    };
    // A test's server from before 0.39, which didn't know this request and passed it on as
    // any other: what it said wasn't its facts.
    if line == SERVER && std::env::var_os("CELLIX_ROUTE_BEFORE_FACTS_FOR_TEST").is_none() {
        let set =
            (desk.as_ref()).and_then(|desk| desk.jobs.lock().ok().and_then(|jobs| jobs.clone()));
        let views = views();
        let mut facts = (state.lock())
            .map(|state| facts_in(&state, views, set))
            .map_err(|_| io::Error::other("poisoned"))?;
        facts.kept = desk.as_ref().and_then(|desk| desk.kept.clone());
        return writeln!(out, "{}", serde_json::to_string(&facts)?);
    }
    if line == WINDOWS {
        late_for_test();
        let views = views();
        let (showing, named) = (state.lock())
            .map(|state| showing_named_in(&state, views))
            .map_err(|_| io::Error::other("poisoned"))?;
        // The counts, and beside them what names the windows, which `Showing` alone, as an
        // older Cellix reads it, passes over.
        let mut said = serde_json::to_value(showing)?;
        said["windows"] = named.into();
        return writeln!(out, "{said}");
    }
    // An attaching window can read the welcome while attached() still holds
    // the lock and hasn't queued its choice. Wait for that handoff before
    // dispatching an agent call. A failed welcome still grants nothing.
    // Never hold the window lock while running a handler or awaiting a reply.
    if line.trim_start().starts_with("agent ") {
        drop(state.lock().map_err(|_| io::Error::other("poisoned"))?);
    }
    match desk.as_ref().and_then(|desk| (desk.own)(line, peer)) {
        Some(Own::Answer(answered)) => {
            if let Ok(mut state) = state.lock() {
                state.busy += 1;
            }
            let reply = answered.recv();
            if let Ok(mut state) = state.lock() {
                state.busy = state.busy.saturating_sub(1);
            }
            return match reply {
                Ok(reply) => writeln!(out, "{reply}"),
                Err(_) => Ok(()),
            };
        }
        Some(Own::Pass) | None => {}
    }
    let (answer, answered) = channel();
    {
        let Ok(mut state) = state.lock() else {
            return Ok(());
        };
        // A pane's input is the pane's, whichever window is in front.
        let pane = (line.starts_with("pane "))
            .then(|| state.windows.iter().rev().find(|w| w.pane).map(|w| w.id))
            .flatten();
        let Some(front) = pane.or_else(|| state.front_id()) else {
            return Ok(());
        };
        // With no visible client an open would go nowhere. The comments
        // probe is also how older windows decide whether to reopen a folder.
        if (line == "comments" || line.starts_with("open "))
            && state.windows.iter().any(|w| w.id == front && w.own)
            && views() == Showing::default()
        {
            return Ok(());
        }
        state.next += 1;
        let id = state.next;
        state.busy += 1;
        state.waiting.insert(id, (front, answer, line.to_string()));
        let request = ToWindow::Request {
            id,
            line: line.to_string(),
        };
        let to = state.windows.iter().find(|w| w.id == front);
        let told = to.is_some_and(|w| w.tell(&request));
        if !told {
            state.waiting.remove(&id);
            state.busy -= 1;
            return Ok(());
        }
    }
    let reply = answered.recv().ok().flatten();
    if let Ok(mut state) = state.lock() {
        state.busy = state.busy.saturating_sub(1);
    }
    match reply {
        Some(reply) => writeln!(out, "{reply}"),
        None => Ok(()),
    }
}

/// A window attached: it's in front now, unless passive, and answers what it's passed until
/// it leaves. What it hadn't answered then gets what its own socket gave as it closed.
fn attached(
    reader: impl BufRead,
    out: Box<dyn Write + Send>,
    state: &Arc<Mutex<State>>,
    desk: &Option<Desk>,
    said: &str,
    expected: Option<&str>,
    own: bool,
) -> io::Result<()> {
    let count = |state: &State| Heard::Windows {
        count: state.windows.len(),
        always: state.windows.iter().any(|w| w.always),
    };
    let out = Arc::new(Mutex::new(out));
    let welcome = |welcome: Welcome| -> io::Result<()> {
        let line = serde_json::to_string(&welcome)?;
        let mut out = out.lock().map_err(|_| io::Error::other("poisoned"))?;
        writeln!(out, "{line}")?;
        out.flush()
    };
    let attach: Attach = match serde_json::from_str(said) {
        Ok(attach) => attach,
        Err(e) => {
            return welcome(Welcome {
                runtime: String::new(),
                attached: false,
                protocol: PROTOCOL,
                took: false,
                error: e.to_string(),
            });
        }
    };
    // A passive look from before servers learns the identity in its own protocol's words.
    let looking = attach.passive && attach.protocol == PASSIVE_PROTOCOL;
    if attach.protocol != PROTOCOL && !looking {
        return welcome(Welcome {
            runtime: String::new(),
            attached: false,
            protocol: PROTOCOL,
            took: false,
            error: format!(
                "this folder's broker speaks protocol {PROTOCOL}, and this Cellix {}",
                attach.protocol
            ),
        });
    }
    let id = {
        let mut state = state.lock().map_err(|_| io::Error::other("poisoned"))?;
        if state.ending {
            // With its runtime, so one asking for this runtime hears it's ending, not that
            // it's another.
            let runtime = state.runtime.clone();
            drop(state);
            return welcome(Welcome {
                runtime,
                attached: false,
                protocol: PROTOCOL,
                took: false,
                error: "this folder's broker is ending".into(),
            });
        }
        // Validate on the same connection, before changing which window owns input.
        if expected.is_some_and(|id| id != state.runtime) {
            drop(state);
            return welcome(Welcome {
                runtime: String::new(),
                attached: false,
                protocol: PROTOCOL,
                took: false,
                error: "runtime mismatch".into(),
            });
        }
        let before = state.front_id();
        state.next += 1;
        let id = state.next;
        let took = !attach.passive && before.is_some();
        welcome(Welcome {
            runtime: state.runtime.clone(),
            attached: true,
            protocol: attach.protocol,
            took,
            error: String::new(),
        })?;
        state.reached |= !own;
        state.windows.push(Window {
            id,
            own,
            passive: attach.passive,
            desktop: attach.desktop,
            always: attach.always,
            pane: attach.pane,
            out: out.clone(),
        });
        if let Some(desk) = desk {
            (desk.heard)(count(&state));
        }
        // The one in front before hears it isn't; this one knows from its welcome.
        if !attach.passive
            && let Some(before) = state.windows.iter().find(|w| Some(w.id) == before)
        {
            before.tell(&ToWindow::Front { front: false });
        }
        id
    };
    for line in reader.lines() {
        let Ok(line) = line else {
            break;
        };
        match serde_json::from_str(&line) {
            Ok(FromWindow::Reply { id: asked, reply }) => {
                if let Ok(mut state) = state.lock()
                    && let Some((_, waiter, _)) = state.waiting.remove(&asked)
                {
                    let _ = waiter.send(reply);
                }
            }
            Ok(FromWindow::Word { word }) => {
                if let Some(desk) = desk {
                    (desk.heard)(Heard::Word(word));
                }
            }
            Err(_) => {}
        }
    }
    // Gone: what it was asked and didn't answer is answered as its socket closing did, and
    // the window before it is in front again.
    if let Ok(mut state) = state.lock() {
        let before = state.front_id();
        state.windows.retain(|w| w.id != id);
        let mine: Vec<u64> = (state.waiting.iter())
            .filter(|(_, (window, ..))| *window == id)
            .map(|(asked, _)| *asked)
            .collect();
        for asked in mine {
            if let Some((_, waiter, line)) = state.waiting.remove(&asked) {
                let _ = waiter.send(unanswered(&line));
            }
        }
        state.tell_front(before);
        if let Some(desk) = desk {
            (desk.heard)(count(&state));
        }
    }
    Ok(())
}

/// Whether a process holds `root`'s broker lock: a server that is starting or serving it.
/// Asked without taking the lock away from one about to.
#[cfg(unix)]
pub fn held(root: &Path) -> bool {
    held_at(&crate::socket_path(root))
}

/// `held`, of the server at `socket`.
#[cfg(unix)]
pub fn held_at(socket: &Path) -> bool {
    use std::os::unix::io::AsRawFd;
    let path = socket.with_extension("broker");
    if !in_private(&path) {
        return false;
    }
    let Ok(file) = std::fs::OpenOptions::new().read(true).open(&path) else {
        return false;
    };
    // SAFETY: flock on a descriptor this owns.
    let held = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_SH | libc::LOCK_NB) != 0 };
    // Unlocked outright, as `Lock` is: a server that starts now tries once.
    // SAFETY: as above.
    unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_UN) };
    held
}

/// Held while this process is a folder's broker, so two started at once can't both be. Unlocked as
/// it's let go of: closed alone, it stays locked while a process being started here has it open
/// still, as a server's last launch may, and the next server took the folder for served and ended.
#[cfg(unix)]
struct Lock {
    file: std::fs::File,
}

#[cfg(unix)]
impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

#[cfg(unix)]
impl Lock {
    /// None when another process holds it.
    fn take(path: &Path) -> io::Result<Option<Self>> {
        use std::os::unix::io::AsRawFd;
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)?;
        // SAFETY: flock on a descriptor this owns; released when the file closes.
        let taken = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0;
        Ok(taken.then_some(Self { file }))
    }

    /// `take`, waiting up to `most` for the process that holds it to let go: the system hands
    /// it over as that one does. None when it's still held then, or once `given_up` says so.
    fn wait(path: &Path, most: Duration, given_up: impl Fn() -> bool) -> io::Result<Option<Self>> {
        use std::os::unix::io::AsRawFd;
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)?;
        let fd = file.as_raw_fd();
        let (send, got) = channel();
        let marker = path.with_extension("after");
        let waiting = marker.clone();
        thread::spawn(move || {
            // Said just before it waits, so what started it knows it's in line (`waiting`).
            let _ = std::fs::write(&waiting, std::process::id().to_string());
            loop {
                // SAFETY: flock on a descriptor that stays open while this waits: it's let go
                // only once this has the lock, or never, as below.
                if unsafe { libc::flock(fd, libc::LOCK_EX) } == 0 {
                    let _ = send.send(());
                    return;
                }
                if io::Error::last_os_error().kind() != ErrorKind::Interrupted {
                    return;
                }
            }
        });
        // Asked now and then whether it's given up, as a signal can't end the wait itself.
        let until = std::time::Instant::now() + most;
        let taken = loop {
            let left = until.saturating_duration_since(std::time::Instant::now());
            match got.recv_timeout(left.min(Duration::from_millis(50))) {
                Ok(()) => break true,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                    if !left.is_zero() && !given_up() => {}
                Err(_) => break false,
            }
        };
        let _ = std::fs::remove_file(&marker);
        if taken {
            return Ok(Some(Self { file }));
        }
        // Still waited on: closed now, its number could be another file's by the time the
        // wait ends. It's let go with the process, which ends as this returns.
        std::mem::forget(file);
        Ok(None)
    }
}

/// A window's link to its folder's broker.
#[cfg(unix)]
pub struct Link {
    pub(crate) runtime: String,
    stream: std::os::unix::net::UnixStream,
    pub front: Arc<AtomicBool>,
    out: Words,
    /// Whether the broker went: its connection closed, as when it was ended.
    gone: Arc<AtomicBool>,
    /// The broker's process, where the system says it.
    pid: Option<i32>,
}

#[cfg(unix)]
impl Link {
    /// What tells the broker this window's words.
    pub fn words(&self) -> Words {
        self.out.clone()
    }

    /// Whether this window needs another broker: this one went, or runs on from a program an
    /// upgrade took away, which can't start the agents it's asked to.
    pub fn gone(&self) -> bool {
        self.gone.load(Ordering::Relaxed) || self.pid.is_some_and(outdated)
    }
}

/// The process at the other end of a Unix socket, where the system says.
#[cfg(target_os = "linux")]
fn peer_credentials(stream: &std::os::unix::net::UnixStream) -> Option<libc::ucred> {
    use std::os::fd::AsRawFd;
    // SAFETY: an all-zero ucred is a valid value of it, and getsockopt writes at most the
    // length it's given into it, saying how much it did.
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut length = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let done = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut cred).cast(),
            &mut length,
        )
    };
    (done == 0 && length as usize == std::mem::size_of::<libc::ucred>()).then_some(cred)
}

#[cfg(target_os = "linux")]
fn peer_pid(stream: &std::os::unix::net::UnixStream) -> Option<i32> {
    let pid = peer_credentials(stream)?.pid;
    (pid > 0).then_some(pid)
}

#[cfg(target_os = "macos")]
fn peer_pid(stream: &std::os::unix::net::UnixStream) -> Option<i32> {
    use std::os::fd::AsRawFd;
    let mut pid: libc::pid_t = 0;
    let size = std::mem::size_of_val(&pid) as libc::socklen_t;
    let mut count = size;
    // SAFETY: getsockopt receives a live socket and a pid-sized output buffer.
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            (&raw mut pid).cast(),
            &mut count,
        )
    };
    (result == 0 && count == size && pid > 0).then_some(pid)
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
fn peer_pid(_stream: &std::os::unix::net::UnixStream) -> Option<i32> {
    None
}

/// The user at the other end of a Unix socket, where the system says.
#[cfg(target_os = "linux")]
fn peer_uid(stream: &std::os::unix::net::UnixStream) -> Option<u32> {
    Some(peer_credentials(stream)?.uid)
}

#[cfg(all(unix, not(target_os = "linux")))]
fn peer_uid(stream: &std::os::unix::net::UnixStream) -> Option<u32> {
    use std::os::fd::AsRawFd;
    let (mut uid, mut gid): (libc::uid_t, libc::gid_t) = (0, 0);
    // SAFETY: getpeereid writes the two ids of a live socket into locals that outlive it.
    let done = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) };
    (done == 0).then_some(uid)
}

/// Check the socket peer before accepting any requests.
#[cfg(unix)]
pub fn same_user(stream: &std::os::unix::net::UnixStream) -> bool {
    // SAFETY: getuid has no preconditions and cannot fail.
    let own = unsafe { libc::getuid() };
    peer_uid(stream) == Some(own)
}

/// A failed view greeting alone does not identify a broker. Ask the same peer
/// about the current attach protocol and only retire a confirmed older broker.
#[cfg(unix)]
pub fn legacy_broker_pid(mut stream: &std::os::unix::net::UnixStream) -> Option<i32> {
    use std::io::Read;
    if !same_user(stream) {
        return None;
    }
    let pid = peer_pid(stream)?;
    let timeout = Some(WELCOME_TIME);
    stream.set_read_timeout(timeout).ok()?;
    stream.set_write_timeout(timeout).ok()?;
    let message = serde_json::to_string(&Attach {
        protocol: PROTOCOL,
        version: env!("CARGO_PKG_VERSION").into(),
        passive: true,
        always: false,
        pane: false,
        desktop: false,
    })
    .ok()?;
    writeln!(stream, "{ATTACH} {message}").ok()?;
    let mut line = String::new();
    BufReader::new(stream.take(4096))
        .read_line(&mut line)
        .ok()?;
    let answer: Welcome = serde_json::from_str(&line).ok()?;
    (!answer.attached && answer.protocol == PASSIVE_PROTOCOL).then_some(pid)
}

/// How a server is asked to step down before it's ended with a signal: set by Cellix, which
/// speaks its protocol, so a server whose program an upgrade took away writes its workspace's
/// state and tells its clients before it goes. Says whether the server took the request.
#[cfg(unix)]
static STEP_DOWN: std::sync::OnceLock<fn(&Path) -> bool> = std::sync::OnceLock::new();

/// Has `retire` ask a server to step down with `step_down` before it signals it.
#[cfg(unix)]
pub fn step_down_with(step_down: fn(&Path) -> bool) {
    let _ = STEP_DOWN.set(step_down);
}

/// Whether process `pid` runs from a program file an upgrade has since taken away: Linux names
/// it with " (deleted)" after its path. A broker started before `cargo install` or
/// `brew upgrade` runs on for as long as anything it watches does, and one from before 0.25.4
/// starts each agent it's asked to from that file, so each failed at once. Elsewhere the
/// system doesn't say, and the path a program was started by stays put.
#[cfg(unix)]
fn outdated(pid: i32) -> bool {
    std::fs::read_link(format!("/proc/{pid}/exe"))
        .is_ok_and(|exe| exe.to_string_lossy().ends_with(" (deleted)"))
}

/// Ends an outdated broker, so one from the program installed now takes the folder: the
/// sessions it watched run on in their hosts, and the new one watches them. Says whether it
/// ended one. A server is asked to step down, so it writes its workspace's state and tells its
/// clients; one that stays, because what it holds isn't on disk or work of its own would end,
/// or that doesn't answer, is left running, and the window attaches to it. Only a broker from
/// before servers, which can't be asked and holds nothing, is signalled (Codex's third look at
/// #107, 1); a server that stepped down is waited for, never signalled, however long it takes.
#[cfg(unix)]
fn retire(pid: Option<i32>, root: &Path) -> bool {
    // Never this process: a server's own App attaches to the route it holds.
    let own = |pid: &i32| u32::try_from(*pid).is_ok_and(|pid| pid == std::process::id());
    let Some(pid) = pid.filter(|pid| *pid > 1 && !own(pid) && outdated(*pid)) else {
        return false;
    };
    let asked = STEP_DOWN.get().is_some_and(|step_down| step_down(root));
    let legacy = || {
        crate::connect(&crate::socket_path(root))
            .ok()
            .and_then(|stream| legacy_broker_pid(&stream))
            == Some(pid)
    };
    match retire_how(asked, !asked && legacy()) {
        Retire::Leave => return false,
        // SAFETY: kill only sends a signal.
        Retire::Signal => unsafe {
            libc::kill(pid, libc::SIGTERM);
        },
        Retire::Gone => {}
    }
    // Gone once it has ended: a zombie waiting to be reaped, or no process at all. Linux stops
    // naming its program part-way through its exit, before it's a zombie its parent can reap,
    // so the name alone let a window go on while the old broker was still ending (CI saw it).
    let deadline = Instant::now() + START_TIME;
    while !ended(pid) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
    // One that said it would go and is slow to is never signalled: by now its process id may
    // name another program, and the window started next waits for the folder's route as it
    // would for any server starting (Codex's r4 look at #107, hardening).
    true
}

/// What `retire` does with an outdated process, by whether it stepped down when asked and
/// whether it's known to be a broker from before servers.
#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Retire {
    /// It went, as asked.
    Gone,
    /// A broker from before servers, which can't be asked: a signal ends it.
    Signal,
    /// A server that stayed, or didn't say: left as it is.
    Leave,
}

#[cfg(unix)]
fn retire_how(stepped_down: bool, legacy: bool) -> Retire {
    if stepped_down {
        Retire::Gone
    } else if legacy {
        Retire::Signal
    } else {
        Retire::Leave
    }
}

/// Whether process `pid` has ended: `/proc` has it as a zombie (Z) or dead (X), or not at all.
#[cfg(unix)]
fn ended(pid: i32) -> bool {
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return true;
    };
    // The state follows the command's closing bracket, which can't be in the state itself.
    stat.rsplit_once(") ")
        .and_then(|(_, rest)| rest.chars().next())
        .is_none_or(|state| matches!(state, 'Z' | 'X'))
}

/// Tells a window's broker what the window says of its own accord.
#[cfg(unix)]
#[derive(Clone)]
pub struct Words(Arc<Mutex<std::os::unix::net::UnixStream>>);

#[cfg(unix)]
impl Words {
    pub fn tell(&self, word: Word) {
        let said = FromWindow::Word { word };
        if let (Ok(line), Ok(mut out)) = (serde_json::to_string(&said), self.0.lock()) {
            let _ = writeln!(out, "{line}");
        }
    }
}

#[cfg(unix)]
impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

/// Attaches this window to `root`'s broker, starting one with `launch` if none answers.
/// Requests come on `requests` as they would on the window's own socket, and `comments` is
/// what it lists. Says whether another window was in front until now. An `AddrInUse` error
/// means a Cellix from before brokers serves the folder.
#[cfg(unix)]
pub(crate) fn attach<L: Launched>(
    root: &Path,
    comments: SharedComments,
    requests: Sender<crate::Request>,
    (passive, always, pane): (bool, bool, bool),
    expected: Option<&str>,
    launch: impl FnOnce() -> io::Result<L>,
) -> io::Result<(Link, bool)> {
    let path = crate::socket_path(root);
    if let Some(dir) = path.parent() {
        crate::private_folder(dir)?;
    }
    let attach = Attach {
        protocol: PROTOCOL,
        version: env!("CARGO_PKG_VERSION").to_string(),
        passive,
        always,
        pane,
        desktop: DESKTOP.load(Ordering::Relaxed),
    };
    // One that answers but runs from a program an upgrade took away is ended, and started
    // again from the program installed now.
    let greeted = match greet(&path, &attach, expected) {
        result if expected.is_some() => Some(result?),
        Ok(greeted) if retire(peer_pid(&greeted.0), root) => None,
        Ok(greeted) => Some(greeted),
        Err(e) if e.kind() == ErrorKind::AddrInUse => return Err(e),
        Err(_) => None,
    };
    let (stream, reader, welcome) = match greeted {
        Some(greeted) => greeted,
        None => {
            let started = launch()?;
            // Waited for while it runs, as a client waits for a server it started: given up
            // on at once if it ended, and after a minute at most.
            let began = Instant::now();
            loop {
                match greet(&path, &attach, None) {
                    Ok(greeted) => break greeted,
                    Err(e) if e.kind() == ErrorKind::AddrInUse => return Err(e),
                    Err(e) => {
                        let running = started.running();
                        if running == Some(false) {
                            // Its socket may have come as it ended.
                            match greet(&path, &attach, None) {
                                Ok(greeted) => break greeted,
                                Err(_) => {
                                    return Err(io::Error::other(format!(
                                        "the folder's broker ended as it started ({e})"
                                    )));
                                }
                            }
                        }
                        let most = if running.is_some() {
                            START_MOST
                        } else {
                            START_TIME
                        };
                        if began.elapsed() > most {
                            return Err(e);
                        }
                        thread::sleep(Duration::from_millis(20));
                    }
                }
            }
        }
    };
    let front = Arc::new(AtomicBool::new(!passive));
    let out = Arc::new(Mutex::new(stream.try_clone()?));
    let words = Words(out.clone());
    let went = Arc::new(AtomicBool::new(false));
    {
        let (front, gone) = (front.clone(), went.clone());
        thread::spawn(move || {
            for line in reader.lines() {
                let Ok(line) = line else {
                    break;
                };
                match serde_json::from_str(&line) {
                    Ok(ToWindow::Front { front: now }) => front.store(now, Ordering::Relaxed),
                    Ok(ToWindow::Note { note }) => {
                        if requests.send(crate::Request::Broker(note)).is_ok() {
                            crate::wake();
                        }
                    }
                    Ok(ToWindow::Request { id, line }) => {
                        let (comments, requests, out) =
                            (comments.clone(), requests.clone(), out.clone());
                        // One thread each, as on its own socket: a plan waits on the person.
                        thread::spawn(move || {
                            let reply = crate::answer(&line, &comments, &requests).ok();
                            let said = FromWindow::Reply { id, reply };
                            if let (Ok(line), Ok(mut out)) =
                                (serde_json::to_string(&said), out.lock())
                            {
                                let _ = writeln!(out, "{line}");
                            }
                        });
                    }
                    Err(_) => {}
                }
            }
            // The broker went: nothing reaches this window from it now.
            front.store(false, Ordering::Relaxed);
            gone.store(true, Ordering::Relaxed);
        });
    }
    let pid = peer_pid(&stream);
    Ok((
        Link {
            runtime: welcome.runtime,
            stream,
            front,
            out: words,
            gone: went,
            pid,
        },
        welcome.took,
    ))
}

/// Connects to `path`, giving up after `wait`. A connection is made at once, or refused, except
/// on Linux to a server that's hung with its backlog full: connect then waits for room that
/// never comes, and `cellix server restart` hung with it. Beside the sockets, only as
/// `crate::connect` does.
#[cfg(unix)]
pub fn connect_within(path: &Path, wait: Duration) -> io::Result<std::os::unix::net::UnixStream> {
    crate::ours(path)?;
    let (send, connected) = channel();
    let path = path.to_path_buf();
    // Left waiting if it doesn't finish: it ends with the connection, or the process.
    thread::spawn(move || {
        let _ = send.send(std::os::unix::net::UnixStream::connect(path));
    });
    connected.recv_timeout(wait).unwrap_or_else(|_| {
        Err(io::Error::new(
            ErrorKind::TimedOut,
            "its socket takes no more connections",
        ))
    })
}

/// The process listening on `root`'s socket, as the system says of a connection to it: known
/// from the moment the connection is made, before anything accepts it, so a server that's hung
/// and answers nothing is found, as is one from before it said its own process. None where the
/// system doesn't say. An error where nothing could connect: `NotFound` or `ConnectionRefused`
/// where nothing listens or its backlog is full, `TimedOut` where connecting waited past `wait`.
#[cfg(unix)]
pub fn listener_pid(root: &Path, wait: Duration) -> io::Result<Option<u32>> {
    socket_peer(&crate::socket_path(root), wait)
}

/// The process at the other end of `stream`, where the system says: of a connection already
/// made, so it's the one that answered it, whatever is at its path since.
#[cfg(unix)]
pub fn stream_peer(stream: &std::os::unix::net::UnixStream) -> Option<u32> {
    peer_pid(stream).and_then(|pid| u32::try_from(pid).ok())
}

/// `listener_pid`, of the socket at `socket`.
#[cfg(unix)]
pub fn socket_peer(socket: &Path, wait: Duration) -> io::Result<Option<u32>> {
    let stream = connect_within(socket, wait)?;
    Ok(stream_peer(&stream))
}

/// What `root`'s server says of itself, asked without attaching: None where none answers in a
/// moment, or one from before it said this.
#[cfg(unix)]
pub fn server_facts(root: &Path) -> Option<ServerFacts> {
    // A one-off look, as `cellix server ls` takes, can wait for a busy server.
    server_facts_at(&crate::socket_path(root), Duration::from_secs(2))
}

/// A folder's socket, as `every_server` found it.
#[cfg(unix)]
pub struct Found {
    pub socket: std::path::PathBuf,
    /// What its server says of itself: None where it didn't in a moment.
    pub facts: Option<ServerFacts>,
    /// What connecting came to, where it said nothing: whether that's no server's, or one's that
    /// takes no more connections, is for the asker to tell.
    pub connected: io::Result<Option<u32>>,
}

/// Each folder's socket in this user's sockets folder, whatever cache its server keeps its
/// sessions in. What a socket is named by doesn't say its project. They're asked side by side.
#[cfg(unix)]
pub fn every_server() -> io::Result<Vec<Found>> {
    const WAIT: Duration = Duration::from_millis(500);
    let entries = match std::fs::read_dir(crate::sockets_folder()) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let sockets = entries
        .collect::<io::Result<Vec<_>>>()?
        .into_iter()
        .map(|entry| entry.path())
        // A folder's own, never its browser's (`<hash>.browser.sock`).
        .filter(|path| path.extension().is_some_and(|e| e == "sock"))
        .filter(|path| {
            (path.file_stem().and_then(|s| s.to_str()))
                .is_some_and(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        });
    let asked: Vec<_> = sockets
        .map(|socket| {
            thread::spawn(move || {
                let facts = server_facts_at(&socket, WAIT);
                let connected = match &facts {
                    Some(facts) => Ok(Some(facts.pid)),
                    None => socket_peer(&socket, WAIT),
                };
                Found {
                    socket,
                    facts,
                    connected,
                }
            })
        })
        .collect();
    (asked.into_iter())
        .map(|asked| {
            asked
                .join()
                .map_err(|_| io::Error::other("a look at a socket failed"))
        })
        .collect()
}

/// `server_facts`, of the server at `socket`, given `wait` in all.
#[cfg(unix)]
fn server_facts_at(socket: &Path, wait: Duration) -> Option<ServerFacts> {
    let deadline = Instant::now() + wait;
    let mut stream = connect_within(socket, wait).ok()?;
    stream.set_write_timeout(Some(wait)).ok()?;
    writeln!(stream, "{SERVER}").ok()?;
    let line = line_by(&mut stream, deadline, 16 * 1024)?;
    serde_json::from_str(line.trim()).ok()
}

/// Has each read of `stream` wait `most` from here on, or as long as it takes. macOS refuses that on a socket whose peer
/// has closed, though all it said is still there to read, so an answer that came at once was
/// taken for none: nothing more can come then, and what's there is read without waiting.
#[cfg(unix)]
pub fn wait_at_most(
    stream: &std::os::unix::net::UnixStream,
    most: Option<Duration>,
) -> io::Result<()> {
    match stream.set_read_timeout(most) {
        Err(e) if e.kind() == ErrorKind::InvalidInput => stream.set_nonblocking(true),
        set => set,
    }
}

/// A line from `stream`, read by `deadline`, of at most `most` bytes: a peer that sent a byte
/// at a time, each inside a read's own timeout, held a look for as long as it went on, and the
/// restart looking with it never asked or said anything (restart review, 7). What came before
/// the stream ended is a line too.
#[cfg(unix)]
fn line_by(
    stream: &mut std::os::unix::net::UnixStream,
    deadline: Instant,
    most: usize,
) -> Option<String> {
    use std::io::Read;
    let mut line = Vec::new();
    let mut read = [0; 512];
    loop {
        let left = deadline
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())?;
        wait_at_most(stream, Some(left)).ok()?;
        let got = stream.read(&mut read).ok()?;
        if got == 0 {
            break;
        }
        line.extend_from_slice(&read[..got]);
        if let Some(end) = line.iter().position(|&b| b == b'\n') {
            line.truncate(end + 1);
            break;
        }
        if line.len() > most {
            return None;
        }
    }
    String::from_utf8(line).ok()
}

/// Which windows show `root`, as its broker counts them, asked without attaching: None where
/// no broker answers in a moment, or one from before it counted them.
#[cfg(unix)]
pub fn showing(root: &Path) -> Option<Showing> {
    showing_named(root).map(|(showing, _)| showing)
}

/// `showing`, and what names the windows it counts (`windows_named`), where the broker says:
/// a broker before 0.40 doesn't.
#[cfg(unix)]
pub fn showing_named(root: &Path) -> Option<(Showing, Option<String>)> {
    match look_once(root) {
        Looked::Said(showing, named) => Some((showing, named)),
        Looked::Nobody | Looked::CantTell => None,
    }
}

/// `showing_named`, telling nothing there from a broker that didn't say: one that didn't is
/// asked once more, each look given 300 ms, and is `CantTell` if it still doesn't.
#[cfg(unix)]
pub fn showing_looked(root: &Path) -> Looked {
    match look_once(root) {
        Looked::CantTell => look_once(root),
        looked => looked,
    }
}

#[cfg(unix)]
fn look_once(root: &Path) -> Looked {
    let wait = LOOK;
    let deadline = Instant::now() + wait;
    let mut stream = match connect_within(&crate::socket_path(root), wait) {
        Ok(stream) => stream,
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::NotFound | ErrorKind::ConnectionRefused
            ) =>
        {
            return Looked::Nobody;
        }
        Err(_) => return Looked::CantTell,
    };
    let said = (|| {
        stream.set_write_timeout(Some(wait)).ok()?;
        writeln!(stream, "{WINDOWS}").ok()?;
        let line = line_by(&mut stream, deadline, 16 * 1024)?;
        let said: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
        let named = said["windows"].as_str().map(String::from);
        Some(Looked::Said(serde_json::from_value(said).ok()?, named))
    })();
    said.unwrap_or(Looked::CantTell)
}

/// Discover a live broker without taking focus, retiring it or starting a replacement.
/// A broker without an identity cannot be reattached by Desktop.
#[cfg(unix)]
pub fn running_runtime(root: &Path) -> Option<String> {
    running_runtime_within(root, Duration::from_millis(250))
}

/// `running_runtime`, giving the server `wait` to answer: a one-off look, as `cellix server
/// ls` takes, can wait for a busy one.
#[cfg(unix)]
pub fn running_runtime_within(root: &Path, wait: Duration) -> Option<String> {
    runtime_at(&crate::socket_path(root), wait).map(|(runtime, _)| runtime)
}

/// `running_runtime_within`, with the process that said it, where the system says: the other end
/// of the very connection it was said on.
#[cfg(unix)]
pub fn runtime_and_peer(root: &Path, wait: Duration) -> Option<(String, Option<u32>)> {
    runtime_at(&crate::socket_path(root), wait)
}

/// `runtime_and_peer`, of the server at `socket`.
#[cfg(unix)]
fn runtime_at(socket: &Path, wait: Duration) -> Option<(String, Option<u32>)> {
    let deadline = Instant::now() + wait;
    let mut stream = connect_within(socket, wait).ok()?;
    // Asked now: once it has answered and closed its end, macOS no longer says whose that was.
    let peer = stream_peer(&stream);
    stream.set_write_timeout(Some(wait)).ok()?;
    let message = serde_json::to_string(&Attach {
        protocol: PROTOCOL,
        version: env!("CARGO_PKG_VERSION").into(),
        passive: true,
        always: false,
        pane: false,
        desktop: false,
    })
    .ok()?;
    writeln!(stream, "{ATTACH} {message}").ok()?;
    let line = line_by(&mut stream, deadline, 4096)?;
    let welcome: Welcome = serde_json::from_str(&line).ok()?;
    let id = welcome.runtime;
    (welcome.attached
        && welcome.protocol == PROTOCOL
        && id.len() == 32
        && id.bytes().all(|c| c.is_ascii_hexdigit())
        && id.bytes().any(|c| c != b'0'))
    .then_some((id, peer))
}

/// A window's connection to its broker, with what reads it: kept, as it may have read past the
/// welcome already.
#[cfg(unix)]
type Greeted = (
    std::os::unix::net::UnixStream,
    BufReader<std::os::unix::net::UnixStream>,
    Welcome,
);

/// Connects and attaches. `AddrInUse` if what answers isn't a broker.
#[cfg(unix)]
fn greet(path: &Path, attach: &Attach, expected: Option<&str>) -> io::Result<Greeted> {
    let mut stream = crate::connect(path)?;
    stream.set_read_timeout(Some(WELCOME_TIME))?;
    let message = serde_json::to_string(attach)?;
    if let Some(id) = expected {
        if id.len() != 32 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(io::Error::other("invalid runtime"));
        }
        writeln!(stream, "attach-runtime {id} {message}")?;
    } else {
        writeln!(stream, "{ATTACH} {message}")?;
    }
    let mut line = String::new();
    let mut reader = BufReader::new(stream.try_clone()?);
    reader.read_line(&mut line)?;
    let welcome: Welcome = serde_json::from_str(line.trim()).map_err(|_| {
        io::Error::new(
            ErrorKind::AddrInUse,
            "a Cellix from before brokers has this folder open",
        )
    })?;
    if expected.is_some_and(|id| id != welcome.runtime) {
        return Err(io::Error::new(ErrorKind::InvalidData, "runtime mismatch"));
    }
    if !welcome.attached {
        return Err(io::Error::other(welcome.error));
    }
    // One that has closed since is read to its end, which says that it's gone.
    wait_at_most(&stream, None)?;
    Ok((stream, reader, welcome))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;
    use std::sync::mpsc::channel;
    use std::time::Instant;

    #[test]
    fn a_failed_welcome_never_grants_always() {
        struct Broken;
        impl Write for Broken {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let (send, received) = channel();
        let desk = Some(Desk {
            own: Box::new(|_, _| None),
            heard: Box::new(move |message| send.send(message).unwrap()),
            views: None,
            showing: Default::default(),
            jobs: Default::default(),
            kept: None,
            stop: Default::default(),
        });
        let state: Arc<Mutex<State>> = Arc::default();
        let said = serde_json::to_string(&Attach {
            protocol: PROTOCOL,
            version: "0".into(),
            passive: true,
            always: true,
            pane: false,
            desktop: false,
        })
        .unwrap();
        let result = attached(
            io::empty(),
            Box::new(Broken),
            &state,
            &desk,
            &said,
            None,
            false,
        );
        assert_eq!(result.unwrap_err().kind(), ErrorKind::BrokenPipe);
        assert!(received.try_recv().is_err());
        assert!(state.lock().unwrap().windows.is_empty());
    }

    /// A peer at `socket` that takes each connection and sends it a byte every 300 ms, never
    /// ending a line.
    fn trickling(socket: &Path) {
        let listener = UnixListener::bind(socket).unwrap();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                thread::spawn(move || {
                    let mut stream = stream;
                    while stream.write_all(b"x").is_ok() {
                        thread::sleep(Duration::from_millis(300));
                    }
                });
            }
        });
    }

    /// A broker that took a window and closed at once is one that took it and then went: what it
    /// said is read, and then its end, never an attach that failed (codex-review on #373). The
    /// first says no line's end, so that its welcome is only whole once it has closed.
    #[test]
    fn an_attach_answered_then_closed_is_read_to_its_end() {
        for more in ["", "\n{\"kind\":\"note\"}\n"] {
            let dir = tempfile::tempdir_in("/tmp").unwrap();
            let path = dir.path().join("s.sock");
            let listener = UnixListener::bind(&path).unwrap();
            let broker = thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut asked = String::new();
                BufReader::new(stream.try_clone().unwrap())
                    .read_line(&mut asked)
                    .unwrap();
                let welcome = Welcome {
                    runtime: "r".into(),
                    attached: true,
                    protocol: PROTOCOL,
                    took: false,
                    error: String::new(),
                };
                let said = serde_json::to_string(&welcome).unwrap() + more;
                stream.write_all(said.as_bytes()).unwrap();
            });
            let attach = Attach {
                protocol: PROTOCOL,
                version: "0".into(),
                passive: false,
                always: false,
                pane: false,
                desktop: false,
            };
            let (_stream, mut reader, welcome) = greet(&path, &attach, None).unwrap();
            assert!(welcome.attached);
            broker.join().unwrap();
            let mut rest = String::new();
            io::Read::read_to_string(&mut reader, &mut rest).unwrap();
            assert_eq!(rest, more.trim_start(), "after {more:?}");
        }
    }

    /// A folder's lock is free as soon as its server lets it go, though a process being started
    /// then still has it open: the next server, which tries once, took the folder for served.
    #[test]
    fn a_folders_lock_is_free_once_let_go_though_a_child_has_it_open() {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let path = dir.path().join("s.broker");
        let lock = Lock::take(&path).unwrap().unwrap();
        // The same open file, as a child has it between its fork and its exec.
        let _childs = lock.file.try_clone().unwrap();
        assert!(
            Lock::take(&path).unwrap().is_none(),
            "SET-UP: it isn't held"
        );
        drop(lock);
        assert!(Lock::take(&path).unwrap().is_some(), "it's still held");
    }

    /// An answer is read whole where the server closed as soon as it had said it, however long it
    /// is: on macOS a healthy server's facts were taken for none.
    #[test]
    fn an_answer_is_read_though_its_server_has_closed() {
        for size in [100, 512, 513, 900, 3000] {
            let (mut asker, mut server) = std::os::unix::net::UnixStream::pair().unwrap();
            let said = format!("{}\n", "x".repeat(size - 1));
            server.write_all(said.as_bytes()).unwrap();
            drop(server);
            let deadline = Instant::now() + Duration::from_secs(20);
            let read = line_by(&mut asker, deadline, 16 * 1024);
            assert_eq!(read.map(|line| line.len()), Some(size), "of {size} bytes");
        }
    }

    /// A server's facts read across 0.41.5 and this both ways: what may run on is passed over by a
    /// command from before it, and is nobody where a server from before it doesn't say.
    #[test]
    fn what_may_run_on_reads_across_versions_both_ways() {
        #[derive(Serialize, Deserialize)]
        struct Before {
            pid: u32,
            version: String,
            started: u64,
            desktop: usize,
            terminal: usize,
            running: Option<Vec<String>>,
            members: Option<Vec<String>>,
            kept: Option<String>,
        }
        let new = ServerFacts {
            pid: 7,
            version: "0.41.6".into(),
            started: 1,
            desktop: 0,
            terminal: 1,
            running: Some(vec!["claude-1".into(), "lead".into()]),
            members: Some(vec!["s1".into(), "l2".into()]),
            kept: None,
            may_run_on: vec!["lead".into()],
        };
        let old: Before = serde_json::from_str(&serde_json::to_string(&new).unwrap()).unwrap();
        assert_eq!(old.running, new.running);
        assert_eq!(old.members, new.members);
        let back: ServerFacts =
            serde_json::from_str(&serde_json::to_string(&old).unwrap()).unwrap();
        assert!(back.may_run_on.is_empty());
        assert_eq!(back.running, new.running);
    }

    /// A look at a server is over by its deadline whatever the peer sends: one that trickled a
    /// byte at a time, each inside the wait, held the look for as long as it went on, and the
    /// restart that looked with it never asked or said anything (restart review, 7).
    /// The folder a server keeps its sessions in is an addition an older reader passes over, and
    /// a server that doesn't say it is read as one that didn't: this is `ServerFacts` as 0.41.1
    /// has it (#285).
    #[test]
    fn a_facts_reader_from_0_41_1_passes_over_the_sessions_folder() {
        #[derive(Debug, PartialEq, Serialize, Deserialize)]
        struct Then {
            pid: u32,
            version: String,
            started: u64,
            desktop: usize,
            terminal: usize,
            #[serde(default)]
            running: Option<Vec<String>>,
            #[serde(default)]
            members: Option<Vec<String>>,
        }
        let now = ServerFacts {
            pid: 7,
            version: "0.41.3".into(),
            started: 1,
            desktop: 2,
            terminal: 3,
            running: Some(vec!["Terminal".into()]),
            members: Some(vec!["s1".into()]),
            kept: Some("/a/b".into()),
            may_run_on: Vec::new(),
        };
        let line = serde_json::to_string(&now).unwrap();
        assert!(line.contains("/a/b"), "{line}");
        let then: Then = serde_json::from_str(&line).unwrap();
        assert_eq!(then.running, now.running);
        assert_eq!(then.members, now.members);
        let line = serde_json::to_string(&then).unwrap();
        let read: ServerFacts = serde_json::from_str(&line).unwrap();
        assert_eq!(read, ServerFacts { kept: None, ..now });
    }

    #[test]
    fn a_look_at_a_server_ends_by_its_deadline_whatever_it_trickles() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("trickles.sock");
        trickling(&socket);
        let wait = Duration::from_millis(500);
        let (said, heard) = channel();
        let at = socket.clone();
        let began = Instant::now();
        thread::spawn(move || {
            let facts = server_facts_at(&at, wait).is_none();
            let runtime = runtime_at(&at, wait).is_none();
            let _ = said.send((facts, runtime));
        });
        let answered = heard.recv_timeout(Duration::from_secs(10));
        assert_eq!(
            answered,
            Ok((true, true)),
            "a look went on past its deadline ({:?})",
            began.elapsed()
        );
        assert!(
            began.elapsed() < Duration::from_secs(3),
            "{:?}",
            began.elapsed()
        );
    }

    /// A broker no window has reached yet waits for its first for as long as a window waits
    /// for a broker it started (`START_MOST`), not `IDLE`: a window held up past 2 s between
    /// the broker's bind and its hello found the socket gone, and waited for nothing
    /// (claude-1's Linux check of batch 13). Once a window has come and gone, `IDLE` holds.
    #[test]
    fn a_broker_waits_for_its_first_window_longer_than_it_idles() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let (bound, ready) = channel();
        let served = root.clone();
        let route = thread::spawn(move || {
            serve(
                &served,
                || false,
                None,
                move |windows| {
                    let _ = bound.send(windows);
                },
            )
        });
        ready.recv_timeout(Duration::from_secs(10)).unwrap();
        let path = crate::socket_path(&root);
        let attach = Attach {
            protocol: PROTOCOL,
            version: env!("CARGO_PKG_VERSION").into(),
            passive: false,
            always: false,
            pane: false,
            desktop: false,
        };
        // The window comes only once the broker would have idled.
        thread::sleep(IDLE + Duration::from_millis(750));
        let window = greet(&path, &attach, None);
        assert!(
            window.is_ok(),
            "the socket went before its first window came: {:?}",
            window.err()
        );
        drop(window);
        // Come and gone: it lets the folder go after `IDLE`, as before.
        let over = Instant::now() + IDLE + Duration::from_secs(5);
        while !route.is_finished() && Instant::now() < over {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(route.is_finished(), "it stayed once its window had gone");
    }

    /// A server reads the windows showing its folder in its own process, and what it reads is
    /// what its route answers over the socket: a server asking its own socket under load was
    /// told nothing, and a Stop with the token it had just shown was let go for it (the Keep
    /// Running test, #107's merge). A window that goes is gone from both.
    #[test]
    fn a_server_reads_its_windows_as_its_route_answers_them() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let (bound, ready) = channel();
        let served = root.clone();
        let route = thread::spawn(move || {
            serve(
                &served,
                || false,
                None,
                move |windows| {
                    let _ = bound.send(windows);
                },
            )
        });
        let windows = ready.recv_timeout(Duration::from_secs(10)).unwrap();
        let path = crate::socket_path(&root);
        let window = |desktop: bool| Attach {
            protocol: PROTOCOL,
            version: env!("CARGO_PKG_VERSION").into(),
            passive: false,
            always: false,
            pane: false,
            desktop,
        };
        let desktop = greet(&path, &window(true), None).unwrap();
        let terminal = greet(&path, &window(false), None).unwrap();
        let views = Showing {
            desktop: 1,
            terminal: 0,
        };
        let here = windows.showing_named(views).unwrap();
        assert_eq!(
            here.0,
            Showing {
                desktop: 2,
                terminal: 1
            }
        );
        let asked = showing_named(&root).unwrap();
        assert_eq!(
            asked.0.desktop, 1,
            "the socket counts no views of a route with no desk"
        );
        assert_eq!(asked.0.terminal, 1);
        let none = Showing {
            desktop: 0,
            terminal: 0,
        };
        assert_eq!(
            windows.showing_named(none),
            Some((asked.0, asked.1.clone().unwrap())),
            "read here, as the route answers it"
        );
        drop(terminal);
        let gone = Instant::now() + Duration::from_secs(5);
        while windows.showing_named(none).unwrap().0.terminal != 0 && Instant::now() < gone {
            thread::sleep(Duration::from_millis(20));
        }
        let left = windows.showing_named(none).unwrap();
        assert_eq!(left.0.terminal, 0, "the window that went is gone");
        assert_ne!(left.1, asked.1.unwrap(), "and named otherwise");
        // Held, as a write to a window that doesn't read holds it, the route's state is waited
        // for only as long as a look is: then it can't be told, never hung on.
        let holder = windows.clone();
        let held = thread::spawn(move || holder.held_for(Duration::from_secs(3)));
        thread::sleep(Duration::from_millis(100));
        let began = Instant::now();
        assert_eq!(
            windows.showing_named(none),
            None,
            "can't be told while it's held"
        );
        assert_eq!(windows.facts(none, None), None);
        assert!(
            began.elapsed() < Duration::from_secs(2),
            "{:?}",
            began.elapsed()
        );
        held.join().unwrap();
        drop(desktop);
        // With no window left and nothing busy, the route lets the folder go.
        let over = Instant::now() + Duration::from_secs(10);
        while !route.is_finished() && Instant::now() < over {
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// The same windows of the same broker are named the same; one replaced at the same
    /// count, or another broker's, is named otherwise (Codex's r4 look at #107, 4).
    #[test]
    fn windows_are_named_by_who_they_are_not_how_many() {
        let named = |started, ids: &[u64]| windows_named(started, ids.iter().copied());
        assert_eq!(named(7, &[1, 2]), named(7, &[2, 1]));
        assert_ne!(named(7, &[1, 2]), named(7, &[1, 3]), "a window replaced");
        assert_ne!(named(7, &[1]), named(8, &[1]), "another broker");
    }

    /// An outdated process asked to step down is signalled only when it's known to be a broker
    /// from before servers: a server that refused, or didn't answer, is left running, so its
    /// refusal (unkept edits, work of its own) is never turned into a signal (Codex's third
    /// look at #107, 1).
    #[test]
    fn a_server_that_stays_is_never_signalled_away() {
        assert_eq!(retire_how(true, false), Retire::Gone);
        assert_eq!(retire_how(false, true), Retire::Signal);
        assert_eq!(
            retire_how(false, false),
            Retire::Leave,
            "a server that stayed"
        );
    }
}
