//! A workspace's server: the process that holds a workspace's `App`, with everything the
//! workspace is (agents, open files and unsaved edits, comments, Review, Compass), while
//! clients attach and detach as tmux clients do: terminal windows and Desktop tabs, each
//! with a view of its own at its own size (docs/plans/server-client.md).
//!
//! `Core` is the server's work without its transport: it takes each client's messages under
//! that client's view, polls and ticks the `App` once for the workspace, and per client draws
//! a grid and sends the change from the last one it sent, no faster than the client takes
//! them.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cellix_input::{Command, Event};
use cellix_render::{Grid, Rgb};
use cellix_wire::{
    ByeReason, Caps, ClientKind, ClientMsg, Dropped, Hello, NotifyKind, Paste, Pointer, QuitResult,
    RefuseReason, Refused, ServerConn, ServerMsg, Summary, ViewFacts, Welcome, WireCommand, grid,
    ledger,
};

use crate::App;
use crate::app::view::{Outgoing, ViewId};

#[cfg(unix)]
mod files;
#[cfg(not(unix))]
#[path = "server/files_unsupported.rs"]
mod files;
#[cfg(unix)]
mod headless;
pub mod input;
mod profile;
#[cfg(unix)]
mod serve;
mod state;
mod state_comments;
mod state_compass;
mod state_machine;
mod state_notebook;
mod state_paper;
pub(crate) use state_notebook::Book;
pub(crate) use state_paper::Read as PaperRead;
mod state_preview;
mod state_program;
mod state_review;
mod state_settings;
mod state_setup;
mod state_tree;
#[cfg(unix)]
pub use serve::{
    AFTER, Chosen, Ending, Reached, connect, launch, reach, reach_saying, run, run_after,
    step_down, step_down_ending_of, step_down_of, step_down_saying, stop, stop_agreed,
};
#[cfg(unix)]
pub(crate) use serve::{Preparing, launch_after, launch_watched};

/// How long a client waits for a server it started that still runs, or for a server it's
/// connected to to answer: a first start after an update, or on a busy machine, takes longer
/// than the 5 s a client once gave it, and failed. Desktop gives a connection as long. Kept
/// outside what only Unix builds, as a window's own wait for a session's host is this one too.
pub const START_MOST: std::time::Duration = std::time::Duration::from_secs(60);

#[cfg(not(unix))]
pub fn run(_root: &std::path::Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "a workspace's server needs Unix",
    ))
}

#[cfg(not(unix))]
pub fn run_after(root: &std::path::Path, _wait: Option<std::time::Duration>) -> io::Result<()> {
    run(root)
}

#[cfg(not(unix))]
pub const AFTER: std::time::Duration = std::time::Duration::from_secs(30);

#[cfg(unix)]
pub use headless::{run_headless, start_headless};

/// Frames a client may have unacknowledged; with this many out it's only marked as wanting
/// one, and is drawn for as it is when an ack comes.
const IN_FLIGHT: u64 = 3;
/// The least time between two frames for one client, unless answering input.
const FRAME_GAP: Duration = Duration::from_millis(16);
/// The workspace's tick: the disk look, timers, what waits.
const TICK: Duration = Duration::from_millis(500);
/// How long an ending server waits, in all, for its last words to its hosts to be written.
pub(crate) const LAST_WORDS: Duration = Duration::from_secs(2);
/// How long a stop waits, at most and for all together, for what was just started to get its tab.
const CATCH_UP: Duration = Duration::from_secs(2);
/// How often a stop about to be decided is looked at again for one that answered meanwhile.
const JOINS: usize = 8;
/// That, ended by a signal: launchd gives it five seconds in all, and it stops nothing itself,
/// so only a tab closed, or a program seen to end, just before can have left a word.
const LAST_WORDS_SIGNALLED: Duration = Duration::from_secs(1);
/// The least time between two summaries.
const SUMMARY_GAP: Duration = Duration::from_millis(500);
/// How long a connection has to say who it is.
const GREETING_TIME: Duration = Duration::from_secs(10);
/// The minor from which a client reads `ServerMsg::Staying`.
const STAYING_MINOR: u16 = 29;

/// How long a refused connection is kept, for the `Shutdown` that may follow its `Hello`.
const REFUSED_TIME: Duration = Duration::from_secs(2);
/// How long a Cellix older than the answer to its stop or step down (`NotStopped`, 1.34;
/// `Staying`, 1.29) is held open: it takes its connection closed for the server gone, and gives
/// up asking within 10 s (0.39) or 5 s a read (0.38). It keeps a refusal from reading as
/// Stopped; a 0.39 restart that then ends the server by force, as the person agreed, still can.
const LINGER: Duration = Duration::from_secs(30);

/// Whether a peer that said `said` (major, minor), refused a stop or kept waiting by `Staying`
/// it can't read (`staying`), is held for `LINGER` rather than let go. Only where holding
/// changes what it concludes: a 0.39 (1.29 to 1.33) asker takes a closed connection for the
/// server gone, and one that waits out its own time says it didn't answer. A 0.38 (before 1.29)
/// asker takes either for gone, so holding it only keeps the person waiting: it's let go at
/// once (claude-1 on #107's linger). One that said nothing, or another major, can't be known,
/// and is held.
fn held(said: Option<(u16, u16)>, staying: bool) -> bool {
    match said {
        Some((major, minor)) if major == cellix_wire::MAJOR => {
            !staying && (STAYING_MINOR..cellix_wire::STOP_CHECKED_SINCE).contains(&minor)
        }
        _ => true,
    }
}
/// How long with no client before the language servers are stopped.
const REST_AFTER: Duration = Duration::from_secs(600);
/// How often a loop looks while something in the App is timed from a moment just past.
const POLL: Duration = Duration::from_millis(50);

/// Who asked a server to stop: an attached client or a greeting, by its place in its list.
#[derive(Clone, Copy)]
enum Asker {
    Client(usize),
    Greeting(usize),
}

impl Asker {
    /// Its place among the clients, if it's one.
    fn client(self) -> Option<usize> {
        match self {
            Asker::Client(index) => Some(index),
            Asker::Greeting(_) => None,
        }
    }
}

/// Whether a stop's `expect` is of whatever runs (`STOP_WHATEVER`).
fn whatever(expect: Option<&str>) -> bool {
    expect.is_some_and(|expect| expect.starts_with(cellix_wire::STOP_WHATEVER))
}

/// Where `cellix server stop` leaves the one-time key a stop of whatever runs names: in folders
/// only this user can write, so it's proof that something running as this user asked, which a
/// client of the workspace's socket alone can't give (claude-1 on batch 13's Linux check). It
/// isn't proof that a person did. First beside the folder's socket, which the command and the
/// server share by reaching each other there; then in the folder's own cache folder, the only
/// place Cellix up to 0.41.1 left it or looked, and another one where `XDG_CACHE_HOME` or `HOME`
/// differs between the two.
#[cfg(unix)]
fn whatever_keys(root: &std::path::Path) -> [std::path::PathBuf; 2] {
    [
        cellix_agent::socket_path(root).with_extension("stop-whatever"),
        crate::hold::folder_of(root).join("stop-whatever"),
    ]
}

/// How long after it was made a key still names a stop: longer than the command waits for its
/// server, and no longer than a person would think of it as the same stop.
#[cfg(unix)]
const KEY_LASTS: Duration = Duration::from_secs(60);

#[cfg(unix)]
fn since_1970() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// A new key for a stop of whatever runs at `root`, by the server that answers as `runtime`,
/// left where that server reads it: what `server stop` names after `STOP_WHATEVER` once the
/// person agreed. It says itself which server it's for and when it was made, `token.server.time`,
/// so the file and the message stay the same words, all a server up to 0.41.1 compares. With it,
/// what came of leaving it in the cache folder too, which only such a server needs: said if one
/// refuses the stop, and no reason to give up before.
#[cfg(unix)]
pub fn mint_whatever(
    root: &std::path::Path,
    runtime: &str,
) -> io::Result<(String, io::Result<()>)> {
    let key = format!("{}.{runtime}.{}", cellix_agent::new_token()?, since_1970());
    let [beside, cached] = whatever_keys(root);
    if let Some(sockets) = beside.parent() {
        cellix_agent::private_beside(sockets)?;
    }
    leave_whatever(&beside, &key)?;
    let older = crate::private::parent(&cached).and_then(|()| leave_whatever(&cached, &key));
    Ok((key, older))
}

/// Writes `key` at `path`, whole or not at all, in a file only this user can read.
#[cfg(unix)]
fn leave_whatever(path: &std::path::Path, key: &str) -> io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt;
    let mut fresh = path.as_os_str().to_owned();
    fresh.push(format!(".{}", std::process::id()));
    let fresh = std::path::PathBuf::from(fresh);
    let _ = std::fs::remove_file(&fresh);
    let written = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&fresh)?;
        if let Some(folder) = path.parent() {
            cellix_components::private::give(&file, folder)?;
        }
        file.write_all(key.as_bytes())?;
        drop(file);
        std::fs::rename(&fresh, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&fresh);
    }
    written
}

/// Takes `key` away from where `mint_whatever` left it, once its stop came to anything or to
/// nothing: it names no later stop. Another stop's key, left there since, stays.
#[cfg(unix)]
pub fn withdraw_whatever(root: &std::path::Path, key: &str) {
    for path in whatever_keys(root) {
        if whatever_at(&path).is_some_and(|(kept, _)| kept == key) {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// Takes the key `said` that `server stop` left for `root`'s server, which answers as `runtime`,
/// or says why it names no stop. Found, it's gone from each place it was left before anything
/// else is asked of it, so it's good for one try, whatever comes of that.
#[cfg(unix)]
fn take_whatever(root: &std::path::Path, said: &str, runtime: &str) -> Result<(), String> {
    // A test's server from before the first place was, up to 0.41.1, looks in the second alone.
    let first = usize::from(
        cfg!(debug_assertions)
            && std::env::var_os("CELLIX_STOP_KEY_IN_CACHE_ONLY_FOR_TEST").is_some(),
    );
    let places = whatever_keys(root);
    let mut found = None;
    for path in places.iter().skip(first) {
        // One that can't be taken away could name a second stop, so it names none.
        if let Some((kept, written)) = whatever_at(path)
            && !said.is_empty()
            && kept == said
            && std::fs::remove_file(path).is_ok()
        {
            found = Some(written);
        }
    }
    let Some(written) = found else {
        if first == 1 {
            return Err(
                "a stop of whatever runs is taken only from `cellix server stop` on this \
                 machine, with --yes or a yes to its question"
                    .into(),
            );
        }
        let folder = |at: usize| places[at].parent().unwrap_or(&places[at]).display();
        return Err(format!(
            "a stop of whatever runs needs the one-time key `cellix server stop` leaves on this \
             machine for one stop, and this one's isn't in {} or {}, or was used. Cellix up to 0.41.1 leaves it in its own \
             cache folder alone, so where XDG_CACHE_HOME or HOME is another there, this server \
             doesn't see it",
            folder(0),
            folder(1)
        ));
    };
    // A key from Cellix up to 0.41.1 says neither which server it's for nor when it was made:
    // its file's own time stands for the second.
    let mut parts = said.split('.');
    let (_, server, made) = (parts.next(), parts.next(), parts.next());
    if server.is_some_and(|server| !server.is_empty() && server != runtime) {
        return Err(
            "the stop was for the server that ran here before this one. Run it again to stop \
             this one"
                .into(),
        );
    }
    let made = match made {
        Some(made) => made.parse().unwrap_or(0),
        None => written,
    };
    if since_1970().abs_diff(made) > KEY_LASTS.as_secs() {
        return Err(format!(
            "the stop was agreed to more than {} s ago. Run it again if you still mean it",
            KEY_LASTS.as_secs()
        ));
    }
    Ok(())
}

/// Nothing leaves a key where there's no `cellix server stop`.
#[cfg(not(unix))]
fn take_whatever(_: &std::path::Path, _: &str, _: &str) -> Result<(), String> {
    Err("a stop of whatever runs needs Unix".into())
}

/// The key in the file at `path` and when it was written, in seconds since 1970: only a plain
/// file of this user's that no one else can read or write, in a folder of theirs no one else can
/// enter. Each is asked of what's open, never by a name that could be another's by then, no
/// link is followed, and a pipe put there holds nothing up.
#[cfg(unix)]
fn whatever_at(path: &std::path::Path) -> Option<(String, u64)> {
    use std::io::Read as _;
    use std::os::fd::{AsRawFd as _, FromRawFd as _};
    use std::os::unix::ffi::OsStrExt as _;
    use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
    // SAFETY: getuid has no failure and touches no memory.
    let me = unsafe { libc::getuid() };
    let folder = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path.parent()?)
        .ok()?;
    let meta = folder.metadata().ok()?;
    if meta.uid() != me || meta.mode() & 0o077 != 0 {
        return None;
    }
    let name = std::ffi::CString::new(path.file_name()?.as_bytes()).ok()?;
    let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;
    // SAFETY: the folder is open and the name ends in a zero for as long as the call lasts.
    let file = unsafe { libc::openat(folder.as_raw_fd(), name.as_ptr(), flags) };
    if file < 0 {
        return None;
    }
    // SAFETY: just opened, and owned by nothing else.
    let file = unsafe { std::fs::File::from_raw_fd(file) };
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.uid() != me || meta.mode() & 0o7777 != 0o600 {
        return None;
    }
    let mut kept = String::new();
    file.take(1024).read_to_string(&mut kept).ok()?;
    Some((kept, u64::try_from(meta.mtime()).ok()?))
}

/// What `Core::step` says: when it wants to step again at the latest, and whether it ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub next: Option<Instant>,
    pub ended: bool,
}

/// The protocol's major this server claims: its own, or for a test another
/// (`CELLIX_WIRE_MAJOR_FOR_TEST`), to stand for a server of another version.
fn major() -> u16 {
    std::env::var("CELLIX_WIRE_MAJOR_FOR_TEST")
        .ok()
        .and_then(|m| m.parse().ok())
        .unwrap_or(cellix_wire::MAJOR)
}

/// The version this server says it is: its own, or for a test another
/// (`CELLIX_VERSION_FOR_TEST`), to stand for a server an older Cellix started (#109).
fn version() -> String {
    std::env::var("CELLIX_VERSION_FOR_TEST").unwrap_or_else(|_| env!("CARGO_PKG_VERSION").into())
}

/// A new identity, where the App isn't attached to a route that has one.
fn new_runtime() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::with_capacity(32);
    for n in 0..2u64 {
        let mut hash = std::collections::hash_map::RandomState::new().build_hasher();
        hash.write_u64(n);
        hash.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        hash.write_u32(std::process::id());
        out.push_str(&format!("{:016x}", hash.finish()));
    }
    out
}

/// A stop asked over a connection, from when it's asked until it's decided (#347's gate).
struct Stopping {
    /// Its own number, by which the ledger knows it.
    stop: u64,
    /// The number of the connection that asked.
    asker: u64,
    end_unheld: bool,
    expect: Option<String>,
    /// When it no longer waits for what was just started: from the first step that settles it, by
    /// that step's clock, as a window's Stop and Quit waits.
    by: Option<Instant>,
}

/// What a stop goes through without, as it was decided: what may run on after it.
struct Without {
    #[cfg(unix)]
    left: Vec<crate::ledger::Left>,
}

/// How deciding a stop went.
enum Decided {
    Yes(Without),
    /// One answered meanwhile: it gets its tab, and it's looked at again.
    #[cfg_attr(not(unix), allow(dead_code))]
    Answered,
    #[cfg_attr(not(unix), allow(dead_code))]
    Changed,
}

/// A window's Stop and Quit, from when it's agreed to until it's decided.
struct Quitting {
    stop: u64,
    /// The number of the connection whose window asked. None where there's none, which decides
    /// nothing: a stop is somebody's.
    asker: Option<u64>,
    by: Instant,
    /// It waits, with `App.quit` taken back meanwhile.
    held: bool,
}

/// A connection that hasn't said who it is, or was refused and may yet ask the server to
/// step down.
struct Greeting {
    conn: ServerConn,
    /// The connection's own number, which it keeps as a client: its place in a list changes.
    number: u64,
    since: Instant,
    refused: bool,
    /// The protocol major and minor its `Hello` said, refused or not.
    said: Option<(u16, u16)>,
}

/// A window whose greeting has been sent and isn't known to have been written: nothing of the
/// workspace changes for it until it is, so one that never gets it takes no other's place (#411).
struct Arriving {
    client: Client,
    /// What becomes of the last of its greeting.
    greeting: cellix_wire::Receipt,
}

/// What the server keeps for one attached client.
struct Client {
    conn: ServerConn,
    /// `Greeting::number`.
    number: u64,
    view: ViewId,
    kind: ClientKind,
    /// The machine it runs on, where it said, or this one over a local link (#108).
    machine: Option<String>,
    /// The window it is, the same through its reconnects, where it said (#108).
    window: Option<u64>,
    caps: Caps,
    /// The protocol minor it said in its `Hello`.
    minor: u16,
    /// Its link to the workspace is another machine's.
    link_remote: bool,
    /// Its files, copied between it and the workspace: one upload and one download at a time (#106).
    files: files::Files,
    /// The grid it holds: the last one sent, with the number of the frame that made it.
    sender: grid::Sender,
    facts: Option<ViewFacts>,
    acked: u64,
    /// The last frame its window has truly shown: what an acknowledgement itself named, of a
    /// frame made since its last resize or redraw. `acked` only counts credit, which those give
    /// back for frames nobody saw; everything a press or a command goes by goes by this one
    /// (codex-review on ada17e45f, 1 and 5).
    shown: u64,
    /// The last frame made before that resize or redraw: none up to it shows anything now.
    void: u64,
    /// The workspace's question as a frame sent to it showed it: that frame's number and the
    /// question's id. Its window has seen the question once it acknowledges that frame.
    showing: Option<(u64, cellix_wire::state::ObjectId)>,
    /// The question the last frame sent to it showed, by its id. One asked again can look
    /// just as the last did, so the first frame drawn with it is sent whole, never skipped
    /// as unchanged: only its own frame's acknowledgement says the window has it.
    question_sent: Option<cellix_wire::state::ObjectId>,
    /// The dialog layouts frames sent to it drew, as (the frame's number, the layout's): its
    /// window shows one once it acknowledges that frame (`App::dialog_shown`).
    dialogs: Vec<(u64, u64)>,
    /// The draws frames sent to it were made from, as (the frame's number, the draw's): its
    /// window shows a draw once it acknowledges that frame (`App::draw_shown`).
    draws: Vec<(u64, u64)>,
    /// The question of the last dialog layout a frame carried to it: a new one needs a frame
    /// of its own, even in the same pixels (Codex's final recheck, 2).
    dialog_question: Option<u64>,
    /// What the window said of its next input (`ClientMsg::Seen`).
    seen: Option<(u64, u32)>,
    sent: ledger::Sent,
    /// Something changed since the last frame drawn for it.
    stale: bool,
    /// A key, press or wheel event wants its echo at once.
    echo: bool,
    last_frame: Option<Instant>,
    summary: Option<Summary>,
    last_input: u64,
    /// Which new inbox rows this client may announce on its next snapshot.
    announce: Vec<String>,
    summary_at: Option<Instant>,
    disconnected: bool,
    /// Its summary was passed over this turn, as it was behind: nothing is drawn for it before
    /// the next, so a change its tile or bar shows never comes after the screen that shows it.
    passed_over: bool,
    /// Once let go, its connection is held open for `LINGER`, not closed: it's from before
    /// 1.34 and was refused a stop it can't read why of.
    linger: bool,
    /// The view that stood for a window as this one was greeted, and how many files had been
    /// brought to it (`App::hand_over_brought`).
    stood: Option<(ViewId, u64)>,
    /// A remote Desktop may return after its transport vanishes.
    recoverable: bool,
    profile: Option<profile::Storage>,
    pointer: Option<Pointer>,
    /// Its window is in front of the person.
    focused: bool,
    /// Its window can't be seen: it said so (`ClientMsg::Covered`, 1.44), or, not saying, its
    /// focus went. No row it shows stands its time meanwhile (#185).
    covered: bool,
    /// Seen again: the frame, made after, whose acknowledgement shows it so, once it's made.
    /// Until then it's still covered, and a frame it acknowledges from under the cover shows
    /// nothing as read (codex-106).
    fresh: Option<Option<u64>>,
    /// It asked to quit: its own quit's result is in its summaries.
    quit: QuitResult,
    /// Clipboard reads asked of it, for their numbers.
    reads: u32,
    /// It draws its own grid from the workspace's data (#115): no frames are drawn for it.
    state: Option<state::Link>,
}

impl Client {
    /// The frames on their way to it show nothing, whatever it says of them after this: only
    /// one made from now does. What it had truly shown before stays shown.
    fn forget_sent(&mut self) {
        self.void = self.sender.seq();
        self.draws.clear();
    }

    /// Whether its window can't be seen, or is seen again and hasn't acknowledged the frame
    /// that shows it so (#185).
    fn unseen(&self) -> bool {
        self.covered || self.fresh.is_some()
    }

    /// Whether this window answers a request from its Notifications: a terminal's, that said
    /// so and negotiated a minor that has it. Any other gets no request's words and is
    /// refused an answer (#172; codex-106 on 6aaa16f3, 8).
    fn answers_from_list(&self) -> bool {
        self.caps.list_answers
            && self.minor >= cellix_wire::LIST_ANSWERS_SINCE
            && self.kind == ClientKind::Terminal
    }

    fn in_flight(&self) -> u64 {
        self.sender.seq().saturating_sub(self.acked)
    }

    /// Whether it's still to be heard: not where the answers that wait for a batch are more than
    /// is kept for it, which lets go of it (#411).
    fn has_room(&mut self) -> bool {
        if let Some(link) = self.state.as_mut() {
            self.disconnected |= self.conn.over(link.waits_once());
        }
        !self.disconnected
    }

    fn send(&mut self, msg: &ServerMsg) -> bool {
        self.disconnected |= self.conn.send(msg).is_err();
        !self.disconnected
    }

    /// How it stands among the connections of its own window, the highest being the one the
    /// person has: one that lives before one that has gone or failed, then one with its greeting
    /// before one still waiting for it, then the newer. Every question of which of two stays is
    /// answered by this alone (#411).
    fn rank(&self, greeted: bool) -> (bool, bool, u64) {
        let lives = !self.disconnected && !self.failed() && !self.conn.gone();
        (lives, greeted, self.number)
    }

    /// Whether something sent to it surely never went, and so nothing after it does.
    fn failed(&self) -> bool {
        self.conn.receipt().went() == cellix_wire::Went::Failed
    }
}

/// A workspace's server, with no transport of its own: what it says goes on each client's
/// connection, and `step` does everything that's due.
pub struct Core {
    app: App,
    server: Option<cellix_agent::Server>,
    root: PathBuf,
    runtime: String,
    greetings: Vec<Greeting>,
    /// Connections held open, unread, until their asker lets go or `LINGER` passes.
    lingering: Vec<(ServerConn, Instant)>,
    clients: Vec<Client>,
    /// Those to be clients once their greeting is written, in the order they came.
    arriving: Vec<Arriving>,
    /// Connections so far, and stops: each has a number no other had.
    numbers: u64,
    /// The stops asked over a connection, each waiting its turn.
    stopping: std::collections::VecDeque<Stopping>,
    /// The window's quit that's being decided.
    quitting: Option<Quitting>,
    input_order: u64,
    /// The broker also counts legacy windows attached without the view protocol.
    showing: Option<std::sync::Arc<std::sync::Mutex<cellix_agent::route::Showing>>>,
    /// Where the route reads what stopping this server ends, for `cellix server ls`.
    jobs: Option<std::sync::Arc<std::sync::Mutex<Option<cellix_agent::route::StopSet>>>>,
    /// The route's windows, read in this process: what a stop is checked against, never asked
    /// of its own socket (`may_end`).
    windows: Option<cellix_agent::route::Windows>,
    tick_at: Instant,
    /// A session out of sight printed. Refresh its tab on the next tick.
    behind: bool,
    /// The App's tick mark when its state was last kept, and frames last drawn.
    kept_mark: Option<u64>,
    drawn_mark: Option<u64>,
    /// Since when no client has been attached, and whether the language servers rest.
    alone_since: Option<Instant>,
    resting: bool,
    waiting_for_remote: bool,
    /// The last window went away. The next one finds out what survived.
    returning: bool,
    /// Why it ended, once it has.
    ended: Option<ByeReason>,
    /// Connections and clients, shared with whatever hands connections over, which counts
    /// one as it comes: the folder's route, which lives while any is attached.
    count: Option<std::sync::Arc<std::sync::atomic::AtomicUsize>>,
    /// What the server keeps for all state clients: who made the edits they sent, the tree's
    /// folders and the workspace's question.
    shared: state::Shared,
    /// Numbers for state connections, and the state epochs.
    links: u64,
    /// Grids drawn for clients: with only state clients attached, it stays where it was.
    grid_draws: u64,
}

impl Core {
    /// A server for `app`, answering what reaches it through `server`: the folder's route,
    /// attached to in-process, or a socket of its own.
    pub fn new(mut app: App, server: Option<cellix_agent::Server>) -> Core {
        let root = app.workspace.root().to_path_buf();
        #[cfg(unix)]
        let runtime = server
            .as_ref()
            .and_then(cellix_agent::Server::runtime)
            .map(str::to_string);
        #[cfg(not(unix))]
        let runtime: Option<String> = None;
        // Drawn for clients, whose windows aren't this process's: nothing here blinks.
        app.view.in_front = true;
        // And what they're drawn, a question or a dialog's placement, is theirs once they've
        // acknowledged the frame drawn with it.
        app.client_windows = true;
        // A test's App on the state route is drawn by a state window; a server's draws frames.
        #[cfg(test)]
        app.route.set(false);
        // What runs is stopped for a quit here, once the workspace is on disk.
        app.served = true;
        Core {
            app,
            server,
            root,
            runtime: runtime.unwrap_or_else(new_runtime),
            greetings: Vec::new(),
            arriving: Vec::new(),
            lingering: Vec::new(),
            clients: Vec::new(),
            numbers: 0,
            stopping: std::collections::VecDeque::new(),
            quitting: None,
            input_order: 0,
            showing: None,
            jobs: None,
            windows: None,
            tick_at: Instant::now() + TICK,
            behind: false,
            kept_mark: None,
            drawn_mark: None,
            alone_since: Some(Instant::now()),
            resting: false,
            waiting_for_remote: false,
            returning: false,
            ended: None,
            count: None,
            shared: state::Shared::default(),
            links: 0,
            grid_draws: 0,
        }
    }

    /// Grids drawn for clients so far. A state client never adds to it (#115).
    pub fn grid_draws(&self) -> u64 {
        self.grid_draws
    }

    /// Only a test supplies a made-up process table and its clock.
    #[cfg(test)]
    pub(crate) fn feed_machine(
        &mut self,
        watch: crate::machine::Watch,
        started: fn(u32) -> Option<u64>,
    ) {
        self.shared.machine.feed(watch, started);
    }

    /// Clients on the state route.
    pub fn state_clients(&self) -> usize {
        self.clients.iter().filter(|c| c.state.is_some()).count()
    }

    /// Has the server count its connections in `count` as they go; whatever hands them over
    /// counts each as it comes.
    pub fn count_in(&mut self, count: std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        self.count = Some(count);
    }

    fn uncount(&self) {
        if let Some(count) = &self.count {
            use std::sync::atomic::Ordering::SeqCst;
            let mut now = count.load(SeqCst);
            while now > 0 {
                match count.compare_exchange(now, now - 1, SeqCst, SeqCst) {
                    Ok(_) => break,
                    Err(was) => now = was,
                }
            }
        }
    }

    pub fn app(&self) -> &App {
        &self.app
    }

    pub fn app_mut(&mut self) -> &mut App {
        &mut self.app
    }

    /// What a card's Stop names of this workspace as client `index`'s window would read it in
    /// this process (`App::stop_ends`).
    #[cfg(test)]
    pub(crate) fn stop_ends_for_client(&mut self, index: usize) -> String {
        let view = self.clients[index].view;
        self.app.with_view(view, |app| app.stop_ends())
    }

    /// The server's identity for its lifetime.
    pub fn runtime(&self) -> &str {
        &self.runtime
    }

    /// Clients attached.
    pub fn clients(&self) -> usize {
        self.clients.len()
    }

    /// Keep a lost remote workspace addressable by its original runtime.
    /// The route otherwise reaps an idle folder after just two seconds,
    /// often before even the first SSH retry reaches it.
    /// Whether the server must stay: sessions or a notebook's cells run, a remote window may
    /// come back, or unsaved edits couldn't be written, whose only copy it holds (#107).
    pub fn running(&self) -> bool {
        self.app.has_session()
            || self.app.cells_run()
            || self.waiting_for_remote
            || self.app.holds_unkept()
    }

    #[cfg(not(unix))]
    pub(crate) fn greeting_pending(&self) -> bool {
        !self.greetings.is_empty() || !self.arriving.is_empty()
    }

    pub fn ended(&self) -> bool {
        self.ended.is_some()
    }

    /// Takes a client's connection: its `Hello` is answered as soon as it has come, here if
    /// it has already.
    pub fn connect(&mut self, conn: ServerConn) -> io::Result<()> {
        if self.ended.is_some() {
            self.uncount();
            return Err(io::Error::other("the workspace's server has ended"));
        }
        let number = self.number();
        self.greetings.push(Greeting {
            conn,
            number,
            since: Instant::now(),
            refused: false,
            said: None,
        });
        self.greet(Instant::now());
        Ok(())
    }

    /// The terminal loop already wakes on the tick, synchronized with its
    /// caret. Only ask it to wake sooner for work between ticks.
    pub(crate) fn step_in_window(&mut self, now: Instant, tick: bool) -> Option<Instant> {
        if tick {
            self.tick_at = now;
        }
        let step = self.step(now);
        step.next.filter(|at| *at < self.tick_at)
    }

    /// Does everything that's due at `now`, and says when it next wants to.
    pub fn step(&mut self, now: Instant) -> Step {
        if self.ended.is_none() {
            self.greet(now);
            self.arrive();
            let app = &self.app;
            for link in self.clients.iter_mut().filter_map(|c| c.state.as_mut()) {
                link.reached(|| app.state_clock());
            }
            self.hear();
            self.settle_stops(now);
            self.drop_gone(now);
            // Read, though what comes is dropped unread: only a read sees its asker go.
            self.lingering.retain_mut(|(conn, since)| {
                while conn.try_recv().is_some() {}
                !conn.closed() && now.saturating_duration_since(*since) < LINGER
            });
        }
        if self.ended.is_some() {
            return Step {
                next: None,
                ended: true,
            };
        }
        let said = self.app.said_count().0;
        let mut changed = self.serve();
        self.tell_all(said);
        let mut delivering = false;
        for client in &mut self.clients {
            if let Some(link) = client.state.as_mut()
                && link.ask.active()
            {
                client.stale |= self.app.with_view(client.view, |app| link.ask.poll(app));
            }
            if let Some(link) = client.state.as_mut()
                && link.comments.delivering()
            {
                changed |= self
                    .app
                    .with_view(client.view, |app| link.poll_comment_delivery(app));
                delivering |= link.comments.delivering();
            }
        }
        // One non-blocking read for every terminal watching Machine. The
        // reply to a stop stays on its own link, even after the layer closes.
        let watchers = self.clients.iter().filter_map(|client| {
            let link = client.state.as_ref()?;
            Some((link.key, link.machine.as_ref()?.watching()?))
        });
        let reading = self.shared.machine.poll(watchers, now);
        for client in &mut self.clients {
            if let Some(machine) = client.state.as_mut().and_then(|link| link.machine.as_mut()) {
                client.stale |= machine.poll_stop() || (reading && machine.watching().is_some());
            }
        }
        // What a look at the folders state clients watch found, as soon as it has.
        changed |= self.shared.folders.poll(&self.app);
        // Pixel clients can receive paper figures and comment thumbnails independently.
        for client in &mut self.clients {
            if let Some(link) = client.state.as_mut()
                && (link.poll_pictures()
                    | link.turns.poll()
                    | link.maps.poll()
                    | link.follows.poll())
            {
                client.stale = true;
            }
        }
        if now >= self.tick_at {
            self.tick_at = now + TICK;
            let sizing = self.app.sizing_view();
            let said = self.app.said_count().0;
            self.app.with_view(sizing, |app| app.handle(Event::Tick));
            self.tell_all(said);
            self.tell_jobs(None);
            let mark = self.app.tick_mark();
            // The tabs and edits were kept by the tick, on a mark of their own that knows
            // each editor, and tried again while they can't be (Codex's recheck of #107, 7).
            // The comments not yet sent go when anything changed.
            if self.kept_mark != Some(mark) {
                self.app.keep_comments();
                self.kept_mark = Some(mark);
            }
            changed |= self.behind || self.drawn_mark != Some(mark);
            changed |= self.look_for_state(now);
        }
        if changed {
            self.behind = false;
            self.stale_all();
        }
        self.settle_quit(now);
        if self.ended.is_some() {
            return Step {
                next: None,
                ended: true,
            };
        }
        self.relay();
        self.notify();
        self.rest(now);
        // The workspace bar can give back a row when Resume disappears.
        // Send its new state before the dialog, so a client waking after
        // either message waits for the frame at the right height.
        let mut next = self.tick_at;
        let waits = (self.stopping.front().and_then(|stop| stop.by))
            .into_iter()
            .chain(self.quitting.as_ref().map(|quit| quit.by));
        for by in waits {
            next = next.min(by);
        }
        if let Some(at) = self.summarize(now) {
            next = next.min(at);
        }
        for index in 0..self.clients.len() {
            if let Some(at) = self.draw_for(index, now) {
                next = next.min(at);
            }
        }
        self.drop_gone(now);
        if self.app.soon()
            || delivering
            || self
                .clients
                .iter()
                .any(|c| c.profile.as_ref().is_some_and(profile::Storage::pending))
        {
            next = next.min(now + POLL);
        }
        if let Some(at) = self.app.update_deadline() {
            next = next.min(at);
        }
        Step {
            next: Some(next),
            ended: false,
        }
    }

    /// Whether a `Shutdown` is refused: one keeping sessions, while something runs that would
    /// end with this server, as an ACP agent's conversation or a terminal no host holds, and
    /// the asker didn't say to end those. A restart then never ends them unasked (restart
    /// review, 3). What would end, in the person's words, said in the windows and the log too.
    fn stays(&mut self, keep_sessions: bool, end_unheld: bool) -> Option<Vec<String>> {
        if !keep_sessions || end_unheld {
            return None;
        }
        let mut ending = self.app.sessions_ending_with_server();
        let kernels = [self.app.kernels_busy(), self.app.kernels_idle()];
        ending.extend(kernels.into_iter().flatten().map(|(name, _)| name));
        if ending.is_empty() {
            return None;
        }
        self.app.note_staying(&ending);
        Some(ending)
    }

    /// Ends the server once nothing only it holds would go with it, the one way it ends,
    /// whatever asks: a stop or a step down, a signal, its route letting go, its folder gone
    /// (Codex's third look at #107, 1 and 2). Its sessions are ended unless `keep_sessions`,
    /// in which case they run on in their hosts, and it stays rather than end work of its own.
    /// It ends only once the workspace's tabs, unsaved edits and comments are on disk, as this
    /// process wrote them now; then every client is told why, and Ok. Otherwise it stays and
    /// says why, and a later ask is tried afresh: a refusal is never turned into an end.
    pub fn leave(&mut self, keep_sessions: bool, reason: ByeReason) -> Result<(), String> {
        self.leave_ending(keep_sessions, false, reason)
    }

    /// `leave`, where `end_unheld` lets what runs in this server itself end with it though its
    /// sessions are kept: a restart the person agreed would end those (1.29, `stays`).
    pub fn leave_ending(
        &mut self,
        keep_sessions: bool,
        end_unheld: bool,
        reason: ByeReason,
    ) -> Result<(), String> {
        if self.ended.is_some() {
            return Ok(());
        }
        self.release(keep_sessions, end_unheld)?;
        self.end(reason);
        Ok(())
    }

    /// Ends the server as a signal asks, the system or the person ending the process, as at a
    /// logout, where what follows a refusal is SIGKILL, which loses more: the workspace's
    /// edits and state are written first, so even an end cut short keeps them; then what runs
    /// in this process itself ends, each said for the next open (`App::end_unhosted_said`),
    /// while sessions in hosts of their own run on; then every client is told. Where the write
    /// fails it stays, to try again, unless `at_once`, a second signal: then it ends after the
    /// try (claude-1's ruling for 0.40).
    pub fn leave_signalled(&mut self, at_once: bool) -> Result<(), String> {
        if self.ended.is_some() {
            return Ok(());
        }
        if let Err(e) = self.app.finish_said()
            && !at_once
        {
            return Err(format!("its unsaved edits couldn't be kept on disk ({e})"));
        }
        // What the cells printed last is kept too, with the edits, before anything else ends.
        if let Err(why) = self.end_kernels() {
            if !at_once {
                return Err(why);
            }
            self.app.note_results(false);
        }
        self.app.end_unhosted_said();
        self.end_within(ByeReason::Shutdown, LAST_WORDS_SIGNALLED);
        Ok(())
    }

    /// `leave_ending`, telling `asker` first what it ended where the stop was of whatever runs
    /// (`STOP_WHATEVER`): counted once the person agreed, and before anything ends, as the
    /// listing they agreed from couldn't be.
    fn leave_telling(
        &mut self,
        keep_sessions: bool,
        end_unheld: bool,
        reason: ByeReason,
        whatever: bool,
        asker: Asker,
    ) -> Result<(), String> {
        if self.ended.is_some() {
            return Ok(());
        }
        let ended = whatever.then(|| self.ends_with_stop().names);
        self.release(keep_sessions, end_unheld)?;
        if let Some(ended) = ended {
            let said = ServerMsg::Ended { ended };
            match asker {
                Asker::Client(index) => {
                    if let Some(client) = self.clients.get_mut(index) {
                        client.send(&said);
                    }
                }
                Asker::Greeting(index) => {
                    if let Some(greeting) = self.greetings.get_mut(index) {
                        let _ = greeting.conn.send(&said);
                    }
                }
            }
        }
        self.end(reason);
        Ok(())
    }

    /// What `leave` does before it ends the server: what it holds kept, or why not.
    fn release(&mut self, keep_sessions: bool, end_unheld: bool) -> Result<(), String> {
        self.keep(keep_sessions, end_unheld)?;
        // The kernels first: what their cells printed last is kept with the edits, as they were.
        self.end_kernels()?;
        if !keep_sessions {
            self.app.stop_sessions();
        }
        Ok(())
    }

    /// `release`, with nothing stopped yet.
    fn keep(&mut self, keep_sessions: bool, end_unheld: bool) -> Result<(), String> {
        // Kept sessions run on in their hosts; one of the server's own would end with it,
        // which a step down promises it doesn't (Codex's recheck of #107, 15), unless the
        // person agreed it would (`end_unheld`, 1.29).
        let own = self.app.unhosted();
        if keep_sessions && !end_unheld && !own.is_empty() {
            let one = own.len() == 1 && !own[0].starts_with(crate::app::CELLS_IN);
            return Err(format!(
                "{} {} in this server itself and would end with it: stop {} first, or stop the \
                 server",
                own.join(", "),
                if one { "runs" } else { "run" },
                if one { "it" } else { "them" },
            ));
        }
        // Written before anything is stopped: a stop whose write fails ends nothing (Codex's
        // fourth look at #107, 3).
        self.app
            .finish_said()
            .map_err(|e| format!("its unsaved edits couldn't be kept on disk ({e})"))
    }

    fn number(&mut self) -> u64 {
        self.numbers += 1;
        self.numbers
    }

    /// A stop asked over the connection `asker`: decided in this step where nothing was just
    /// started, else once that has its tab (`settle_stops`).
    fn stop_asked(&mut self, asker: u64, end_unheld: bool, expect: Option<String>) {
        if self.stopping.iter().any(|stop| stop.asker == asker) {
            return;
        }
        let stop = self.number();
        self.stopping.push_back(Stopping {
            stop,
            asker,
            end_unheld,
            expect,
            by: None,
        });
    }

    /// Where the connection numbered `number` is, while it's still there.
    fn asker(&self, number: u64) -> Option<Asker> {
        let client = (self.clients.iter())
            .position(|c| c.number == number && !c.disconnected && !c.conn.gone());
        client.map(Asker::Client).or_else(|| {
            (self.greetings.iter())
                .position(|g| g.number == number && !g.conn.gone())
                .map(Asker::Greeting)
        })
    }

    /// Whether what was just started has its tab, or there's nothing such: one nothing waits for
    /// any more isn't waited for here either.
    fn caught_up(&self) -> bool {
        #[cfg(unix)]
        {
            self.app.stop_left().iter().all(|left| left.aside)
        }
        #[cfg(not(unix))]
        {
            true
        }
    }

    /// Whether launches wait for the stop `stop` alone now (`Ledger::shut`).
    fn shut(&self, stop: u64) -> bool {
        #[cfg(unix)]
        {
            self.app.ledger.shut(stop)
        }
        #[cfg(not(unix))]
        {
            let _ = stop;
            true
        }
    }

    fn open(&self, stop: u64) {
        #[cfg(unix)]
        self.app.ledger.open(stop);
        #[cfg(not(unix))]
        let _ = stop;
    }

    /// Decides the stops asked over connections, each in its turn (#347's gate). Nothing starts
    /// while one is decided, and the loop goes on: other windows type through it.
    fn settle_stops(&mut self, now: Instant) {
        for asked in &mut self.stopping {
            asked.by.get_or_insert(now + CATCH_UP);
        }
        while self.ended.is_none()
            && let Some(asked) = self.stopping.pop_front()
        {
            let Some(asker) = self.asker(asked.asker) else {
                self.open(asked.stop);
                continue;
            };
            let late = asked.by.is_some_and(|by| now >= by);
            let turn = self.shut(asked.stop);
            if !turn && !late {
                self.stopping.push_front(asked);
                return;
            }
            let decided = if !turn {
                Err((
                    false,
                    "another stop of it is being decided, so nothing was stopped".to_string(),
                ))
            } else if !late && !self.caught_up() {
                // What wasn't listed is refused at once; what was is waited for.
                let of_whatever = whatever(asked.expect.as_deref());
                let client = asker.client();
                let may = if of_whatever {
                    Ok(())
                } else {
                    self.may_end(asked.expect.as_deref(), false, client)
                };
                match may {
                    Ok(()) => {
                        self.stopping.push_front(asked);
                        return;
                    }
                    refused => refused,
                }
            } else {
                self.stop_by(&asked)
            };
            if let Err((changed, why)) = decided {
                self.open(asked.stop);
                if let Some(asker) = self.asker(asked.asker) {
                    self.refuse_stop(asker, changed, why, now);
                }
            }
        }
    }

    /// Ends the server as `asked` says, or says why not. The workspace is on disk first; then
    /// what would end is compared with what was agreed to and decided in one step with it, so
    /// what came meanwhile is in that look or is never started.
    fn stop_by(&mut self, asked: &Stopping) -> Result<(), (bool, String)> {
        self.keep(false, asked.end_unheld)
            .map_err(|why| (false, why))?;
        let of_whatever = whatever(asked.expect.as_deref());
        for look in 0..JOINS {
            #[cfg(unix)]
            self.app.join_answered();
            let gone = || (false, "whoever asked went".to_string());
            let asker = self.asker(asked.asker).ok_or_else(gone)?;
            // A key for a stop of whatever runs is taken as it's looked at, once.
            if look == 0 || !of_whatever {
                self.may_end(asked.expect.as_deref(), false, asker.client())?;
            }
            let listed = self.ends_with_stop();
            // Agreed to unseen, a stop of whatever runs named none of these to anybody.
            let unnamed: Vec<String> = (listed.may_run_on().iter())
                .map(|left| crate::hold::shown(&left.name))
                .collect();
            if of_whatever && !unnamed.is_empty() {
                let (is, isnt) = match unnamed.len() {
                    1 => ("is", "isn't"),
                    _ => ("are", "aren't"),
                };
                return Err((
                    true,
                    format!(
                        "{} {is} still starting, or {isnt} answering: list the server again, and \
                         stop it",
                        unnamed.join(", "),
                    ),
                ));
            }
            let without = match self.decide(asked.stop, &listed, asked.asker, || true) {
                Decided::Yes(without) => without,
                Decided::Answered => continue,
                Decided::Changed => {
                    return Err((true, "what it would end changed since it was listed".into()));
                }
            };
            // The kernels only now, as a stop that's refused ends no cell; and before any agent is
            // told, as the server stays, with them, where what the cells printed can't be kept.
            if let Err(why) = self.end_kernels() {
                #[cfg(unix)]
                self.app.ledger.reopen();
                return Err((false, why));
            }
            self.note_without(&without);
            if of_whatever {
                let said = ServerMsg::Ended {
                    ended: listed.names,
                };
                match asker {
                    Asker::Client(index) => {
                        self.clients[index].send(&said);
                    }
                    Asker::Greeting(index) => {
                        let _ = self.greetings[index].conn.send(&said);
                    }
                }
            }
            self.app.stop_sessions();
            self.end(ByeReason::Shutdown);
            return Ok(());
        }
        Err((
            false,
            "what was just started is still answering, so nothing was stopped: stop it again"
                .into(),
        ))
    }

    /// Decides the stop `stop`, where what may run with no tab is still what `listed` has, and
    /// the connection numbered `asker` is still there: one step, after which nothing starts. Gives
    /// which of them may run on, by what was decided and not by an earlier look, to be noted
    /// once the stop is sure (`note_without`).
    /// `last` is done once all that agrees, and where it fails nothing is decided. It may take a
    /// while, so whether that connection is there is looked at again after it (codex-review on
    /// #347's gate).
    fn decide(
        &self,
        stop: u64,
        listed: &crate::app::StopListed,
        asker: u64,
        last: impl FnOnce() -> bool,
    ) -> Decided {
        #[cfg(unix)]
        {
            use crate::ledger::{Left, Undecided};
            let agreed = |now: &[Left]| {
                self.asker(asker).is_some()
                    && now
                        .iter()
                        .map(|l| &l.id)
                        .eq(listed.left.iter().map(|l| &l.id))
                    && last()
                    && self.asker(asker).is_some()
            };
            match self.app.ledger.commit(stop, agreed) {
                Ok(left) => Decided::Yes(Without { left }),
                Err(Undecided::Answered) => Decided::Answered,
                Err(Undecided::Changed) => Decided::Changed,
            }
        }
        #[cfg(not(unix))]
        {
            let _ = (stop, listed);
            match last() && self.asker(asker).is_some() {
                true => Decided::Yes(Without {}),
                false => Decided::Changed,
            }
        }
    }

    /// Says for the next open which agents a stop that's sure went through without.
    fn note_without(&self, without: &Without) {
        #[cfg(unix)]
        self.app.note_left(&without.left);
        #[cfg(not(unix))]
        let _ = without;
    }

    /// Decides the window's quit, `kept` saying whether the workspace is on disk, looking from
    /// `view`, the window that asked: what runs, and the windows showing the workspace, all of it
    /// (Codex on #107's Stop fix, 3). Says whether all it leaves is on disk, whether it stops, and
    /// if not, what changed or can't be read.
    fn decide_quit(
        &mut self,
        kept: bool,
        view: Option<ViewId>,
    ) -> (bool, bool, crate::app::Still, Option<String>) {
        use crate::app::Still;
        for _ in 0..JOINS {
            #[cfg(unix)]
            self.app.join_answered();
            let (still, listed) = match view {
                Some(view) => self.app.with_view(view, |app| app.quit_still()),
                None => self.app.quit_still(),
            };
            // Nor where what resumes an agent it would keep can't be read (Codex's 0efc280e
            // review, 7).
            let unread = self.app.unread_resume();
            if !kept || still != Still::Same || unread.is_some() {
                return (kept, false, still, unread);
            }
            // Whoever asked may go at any moment until it's decided, also while the workspace is
            // written: nothing ends for them then (codex-review on #347's gate).
            let Some((stop, asker)) =
                (self.quitting.as_ref()).and_then(|quit| Some((quit.stop, quit.asker?)))
            else {
                break;
            };
            if !self.shut(stop) {
                break;
            }
            // What Don't Save threw away goes from the disk last, with all else sure: thrown away
            // before, a stop that's then refused had lost it.
            let thrown = std::cell::Cell::new(true);
            let last = || {
                let still = || self.asker(asker).is_some();
                let went = self.app.throw_discarded_said(&still);
                thrown.set(went.is_ok());
                went.unwrap_or(false)
            };
            match self.decide(stop, &listed, asker, last) {
                Decided::Yes(without) => {
                    self.note_without(&without);
                    return (true, true, still, None);
                }
                Decided::Answered => {}
                Decided::Changed if !thrown.get() => return (false, false, still, None),
                Decided::Changed => break,
            }
        }
        (kept, false, Still::Changed, None)
    }

    /// Tells `asker` why nothing was stopped. One from before 1.34 can't read why, and takes its
    /// connection closed for the server gone: a 0.39 stop says Stopped. It's held open until it
    /// gives up (`held`; claude-life's review of #107's merge, 1); a 0.39 restart then told
    /// nothing can still end it by force with `--force` or the person's yes.
    fn refuse_stop(&mut self, asker: Asker, changed: bool, why: String, now: Instant) {
        let said = ServerMsg::NotStopped { changed, why };
        match asker {
            Asker::Client(index) => {
                let client = &mut self.clients[index];
                client.send(&said);
                client.recoverable = false;
                client.disconnected = true;
                client.linger = held(Some((cellix_wire::MAJOR, client.minor)), false);
            }
            Asker::Greeting(index) => {
                let greeting = &mut self.greetings[index];
                let _ = greeting.conn.send(&said);
                if held(greeting.said, false) {
                    let greeting = self.greetings.remove(index);
                    self.lingering.push((greeting.conn, now));
                    self.uncount();
                } else {
                    greeting.refused = true;
                    greeting.since = now;
                }
            }
        }
    }

    /// Whether a window's Stop and Quit still waits for what was just started. While it does,
    /// `App.quit` is taken back, as it has every window's input dropped. A second quit meanwhile
    /// ends the first attempt, and never uses its consent.
    fn quit_waits(&mut self, now: Instant) -> bool {
        if self.quitting.is_none() {
            let stop = self.number();
            let owner = self.app.quit_by();
            let asker = (self.clients.iter())
                .find(|client| Some(client.view) == owner)
                .map(|client| client.number);
            self.quitting = Some(Quitting {
                stop,
                asker,
                by: now + CATCH_UP,
                held: false,
            });
        }
        if self.quit_ready(now) {
            return false;
        }
        if let Some(quit) = &mut self.quitting {
            quit.held = true;
            self.app.hold_quit(quit.stop);
        }
        true
    }

    fn quit_ready(&self, now: Instant) -> bool {
        (self.quitting.as_ref())
            .is_some_and(|quit| (self.shut(quit.stop) && self.caught_up()) || now >= quit.by)
    }

    /// The quit `stop`, held, goes on in the window that asked, unless the one check stops it.
    fn quit_goes_on(&mut self, stop: u64) {
        if let Some(quit) = &mut self.quitting {
            quit.held = false;
        }
        let goes = match self.app.quit_by() {
            Some(view) => self.app.with_view(view, |app| app.resume_quit(stop)),
            None => self.app.resume_quit(stop),
        };
        if !goes {
            self.quit_over();
        }
    }

    /// A quit that waited is over where another question came up meanwhile, such as a tab's close
    /// that stops its cells: that question stays, with what it goes on with, and only the window
    /// that asked for the quit is told (codex-review on #347's gate).
    fn quit_gives_way(&mut self, asker: Option<u64>) {
        let view = self.app.quit_by();
        self.app.retire_quit();
        self.app.take_stop_by();
        self.quit_over();
        if let Some(view) = view {
            self.app.with_view(view, |app| {
                app.stop_let_go(
                    "Another question came up while the Stop waited, so nothing was stopped: \
                     answer it, then stop again",
                );
            });
        }
        if let Some(Asker::Client(index)) = asker.and_then(|number| self.asker(number)) {
            self.clients[index].quit = QuitResult::Cancelled;
        }
    }

    /// The window's quit is decided, or came to nothing: launches may begin again unless it was.
    fn quit_over(&mut self) {
        if let Some(quit) = self.quitting.take() {
            self.open(quit.stop);
        }
    }

    /// Ends the notebooks' kernels and keeps what their cells printed last with the unsaved
    /// edits. Where that can't be written, why, and what was stopped by then: the results are here
    /// still, so nothing is noted of them for the next open unless the server goes all the same.
    fn end_kernels(&mut self) -> Result<(), String> {
        let cells = self.app.cells_run();
        let idle = !self.app.kernels_idle().is_empty();
        self.app.end_kernels();
        if let Err(e) = self.app.finish_said() {
            let what = if cells {
                "its notebooks' cells were stopped, but their results"
            } else if idle {
                "its notebooks' kernels were stopped, but its unsaved edits"
            } else {
                "its unsaved edits"
            };
            return Err(format!("{what} couldn't be kept on disk ({e})"));
        }
        self.app.note_results(true);
        Ok(())
    }

    /// Ends the server, once `leave` has kept what it holds.
    fn end(&mut self, reason: ByeReason) {
        self.end_within(reason, LAST_WORDS);
    }

    /// `end`, waiting `within` at most for the last words to its hosts to be written.
    fn end_within(&mut self, reason: ByeReason, within: Duration) {
        if self.ended.is_some() {
            return;
        }
        self.ended = Some(reason);
        #[cfg(unix)]
        self.app.ledger.ends();
        self.stopping.clear();
        self.quitting = None;
        // Before anyone is told it went, and so before this process can go.
        self.app.finish_last_words(within);
        let bye = ServerMsg::Bye { reason };
        for client in &mut self.clients {
            client.send(&bye);
        }
        for greeting in &mut self.greetings {
            greeting.conn.send(&bye).ok();
        }
        for coming in &mut self.arriving {
            coming.client.send(&bye);
        }
        for (conn, _) in &mut self.lingering {
            conn.send(&bye).ok();
        }
        for _ in 0..self.clients.len() + self.greetings.len() + self.arriving.len() {
            self.uncount();
        }
        self.clients.clear();
        self.arriving.clear();
        self.tell_showing();
        self.greetings.clear();
        self.lingering.clear();
        drop(self.app.ide.take());
        // The App's link to the folder's route goes, so nothing more is passed to it.
        drop(self.server.take());
    }

    /// Answers each connection's `Hello`, and takes a `Shutdown` from any, refused or not:
    /// any two Cellixes can ask the other to step down.
    fn greet(&mut self, now: Instant) {
        let mut index = 0;
        while index < self.greetings.len() {
            let mut attached = None;
            let mut shutdown = None;
            {
                let greeting = &mut self.greetings[index];
                while let Some(msg) = greeting.conn.try_recv() {
                    match msg {
                        ClientMsg::Hello(hello) if !greeting.refused => {
                            greeting.said = Some((hello.major, hello.minor));
                            match answer(&hello, &self.runtime) {
                                Ok(welcome) => {
                                    attached = Some((hello, welcome));
                                    break;
                                }
                                Err(refused) => {
                                    let _ = greeting.conn.send(&ServerMsg::Refused(refused));
                                    greeting.refused = true;
                                    greeting.since = now;
                                }
                            }
                        }
                        ClientMsg::Shutdown {
                            keep_sessions,
                            end_unheld,
                            expect,
                        } => {
                            shutdown = Some((keep_sessions, end_unheld, expect));
                            break;
                        }
                        _ => {}
                    }
                }
            }
            // Asked before attaching, it isn't one of the windows counted. Nothing ends that
            // wasn't listed, or before what it holds is kept: if so, it says so and stays
            // (Codex on #107, 1 and 11).
            if let Some((false, end_unheld, expect)) = shutdown {
                let number = self.greetings[index].number;
                self.stop_asked(number, end_unheld, expect);
                index += 1;
                continue;
            }
            if let Some((keep, end_unheld, expect)) = shutdown {
                // One that hasn't said who it is, or another major's, may not read why the
                // server stays: it's told, then held open until it gives up (`held`), never
                // closed as if the server went, and the server's windows say why (codex-106 on
                // #107's linger, 2).
                if let Some(ending) = self.stays(keep, end_unheld) {
                    let mut greeting = self.greetings.remove(index);
                    let _ = greeting.conn.send(&ServerMsg::Staying { ending });
                    if held(greeting.said, true) {
                        self.lingering.push((greeting.conn, now));
                    }
                    self.uncount();
                    return;
                }
                // What says it went is a goodbye, which ending sends every connection, this
                // one too; not a connection closed (14).
                let reason = if keep {
                    ByeReason::Upgrading
                } else {
                    ByeReason::Shutdown
                };
                let whatever = whatever(expect.as_deref());
                let left = (self.may_end(expect.as_deref(), keep, None)).and_then(|()| {
                    (self.leave_telling(keep, end_unheld, reason, whatever, Asker::Greeting(index)))
                        .map_err(|why| (false, why))
                });
                if let Err((changed, why)) = left {
                    let greeting = &mut self.greetings[index];
                    let _ = greeting.conn.send(&ServerMsg::NotStopped { changed, why });
                    // One from before 1.34 can't read why, and takes its connection closed for
                    // the server gone: a 0.39 stop says Stopped. It's held open until it gives
                    // up (`held`; claude-life's review of #107's merge, 1); a 0.39 restart then
                    // told nothing can still end it by force with `--force` or the person's yes.
                    if held(greeting.said, false) {
                        let greeting = self.greetings.remove(index);
                        self.lingering.push((greeting.conn, now));
                        self.uncount();
                        continue;
                    }
                    greeting.refused = true;
                    greeting.since = now;
                    index += 1;
                    continue;
                }
                return;
            }
            if let Some((hello, welcome)) = attached {
                let greeting = self.greetings.remove(index);
                self.attach(greeting.conn, greeting.number, hello, welcome);
                continue;
            }
            let greeting = &self.greetings[index];
            let wait = if greeting.refused {
                REFUSED_TIME
            } else {
                GREETING_TIME
            };
            // One that asked for a stop waits for its answer.
            let asks = self
                .stopping
                .iter()
                .any(|stop| stop.asker == greeting.number);
            let long = !asks && now.saturating_duration_since(greeting.since) > wait;
            if greeting.conn.closed() || long {
                self.greetings.remove(index);
                self.uncount();
                continue;
            }
            index += 1;
        }
    }

    /// A client said who it is and may talk: it's given a view of its own, at its size.
    fn attach(&mut self, mut conn: ServerConn, number: u64, hello: Hello, mut welcome: Welcome) {
        conn.set_deflate(hello.display.link == cellix_wire::Link::Remote);
        if hello.caps.grid_history {
            conn.enable_grid_history();
        }
        let view = self.app.add_view(&hello.display);
        self.app.with_view(view, |app| {
            app.view.arriving = true;
            app.view.draws_previews =
                state::offered(&hello) && hello.minor >= cellix_wire::preview::SINCE;
            if app.view.draws_previews {
                app.state_initial_image();
            }
            app.view.draws_setup =
                state::offered(&hello) && hello.minor >= cellix_wire::state::SETUP_SINCE;
            app.view.direct_desktop = hello.client == ClientKind::Desktop;
            app.view.native_browser = app.view.direct_desktop && hello.caps.browser;
            app.view.files_to_client =
                hello.client == ClientKind::Desktop && hello.minor >= cellix_wire::files::SINCE;
            app.view.files_remote = hello.display.link == cellix_wire::Link::Remote;
            app.view.browser_actions = app.view.native_browser && hello.minor >= 6;
            app.view.browser_computer = app.view.native_browser && hello.minor >= 11;
            app.view.browser_checks = app.view.native_browser && hello.minor >= 22;
            app.view.browser_audits =
                app.view.native_browser && hello.minor >= cellix_wire::AUDITS_SINCE;
            app.view.terminal_clipboard = hello.caps.clipboard_read
        });
        welcome.view = view;
        welcome.folder = self.root.display().to_string();
        // Acknowledge this view's own settings. The previous window may be a
        // different client, on a machine with a different theme and font.
        let settings = ServerMsg::Display(self.app.with_view(view, |app| app.display_settings()));
        if conn.send(&ServerMsg::Welcome(welcome)).is_err() || conn.send(&settings).is_err() {
            self.app.remove_view(view);
            self.uncount();
            return;
        }
        // A client that offered state is sent the workspace's data from here on, never frames.
        let mut link = None;
        let mut stood = None;
        if state::offered(&hello) {
            self.links += 1;
            let mut new =
                state::Link::for_minor(self.links, self.links, hello.minor, hello.display.link);
            if !matches!(hello.client, ClientKind::Terminal | ClientKind::Test) {
                new.machine = None;
            }
            let rows = hello.display.rows;
            let shared = &mut self.shared;
            let sizing = self.app.sizing_view();
            let before = self.app.with_view(sizing, |app| app.state_brought().0);
            stood = Some((sizing, before));
            let first = self.app.with_view(view, |app| new.first(app, shared, rows));
            if conn.send(&ServerMsg::StateStart(new.start())).is_err()
                || conn.send(&ServerMsg::Snapshot(first)).is_err()
            {
                self.app.remove_view(view);
                self.uncount();
                return;
            }
            link = Some(new);
        }
        let recoverable =
            hello.client == ClientKind::Desktop && hello.display.link == cellix_wire::Link::Remote;
        let greeting = conn.receipt();
        greeting.watch();
        if let Some(link) = link.as_mut() {
            link.named(&greeting, || self.app.state_clock());
        }
        let client = Client {
            linger: false,
            stood,
            recoverable,
            profile: (recoverable && hello.caps.browser && hello.minor >= 12)
                .then(profile::Storage::default),
            conn,
            number,
            view,
            kind: hello.client,
            // Only a label crosses to other windows, never a path or an account (#108).
            machine: (hello.display.machine.as_deref())
                .and_then(cellix_wire::machine_label)
                .or_else(|| {
                    (hello.display.link == cellix_wire::Link::Local).then(crate::app::machine_name)
                }),
            window: hello.display.window,
            caps: hello.caps,
            minor: hello.minor,
            link_remote: hello.display.link == cellix_wire::Link::Remote,
            files: files::Files::default(),
            sender: grid::Sender::new(),
            facts: None,
            acked: 0,
            showing: None,
            question_sent: None,
            dialogs: Vec::new(),
            draws: Vec::new(),
            shown: 0,
            void: 0,
            dialog_question: None,
            seen: None,
            sent: ledger::Sent::new(hello.display.link),
            stale: true,
            echo: true,
            last_frame: None,
            summary: None,
            last_input: 0,
            announce: Vec::new(),
            summary_at: None,
            disconnected: false,
            passed_over: false,
            pointer: None,
            focused: true,
            // One that says when it's covered is until it says it isn't (#185).
            covered: hello.caps.covers && hello.minor >= cellix_wire::COVERED_SINCE,
            fresh: None,
            quit: QuitResult::Idle,
            reads: 0,
            state: link,
        };
        self.arriving.push(Arriving { client, greeting });
        self.arrive();
    }

    /// Takes in each window whose greeting is written, and lets go of one whose never will be.
    fn arrive(&mut self) {
        use cellix_wire::Went;
        let mut index = 0;
        while let Some(coming) = self.arriving.get(index) {
            match coming.greeting.went() {
                Went::Written => match self.outranked_by(index) {
                    Some(lower) => {
                        let coming = self.arriving.remove(index);
                        self.admit(coming.client, &lower);
                        // It may have let go of others that were coming.
                        index = 0;
                    }
                    None => self.turn_back(index),
                },
                Went::Waiting if !coming.client.conn.gone() => index += 1,
                Went::Waiting | Went::Failed => self.turn_back(index),
            }
        }
    }

    /// Which connections of its window the one coming at `index`, which has its greeting, puts
    /// out, by number; or None where it takes no place, as another ranks higher. Each is looked
    /// at once, here, before anything changes: one may go at any moment, and what's decided of
    /// it then holds, or two of a window would both be heard (codex-review on e94f4dd86).
    fn outranked_by(&self, index: usize) -> Option<Vec<u64>> {
        let coming = &self.arriving[index].client;
        let mut lower = Vec::new();
        if coming.window.is_none() {
            return Some(lower);
        }
        let rank = coming.rank(true);
        for there in self.clients.iter().filter(|c| c.window == coming.window) {
            let its = there.rank(true);
            if its > rank {
                return None;
            }
            // One that has gone goes by itself, once what it sent is heard.
            let (lives, _, number) = its;
            if lives {
                lower.push(number);
            }
        }
        for (at, other) in self.arriving.iter().enumerate() {
            if at == index || other.client.window != coming.window {
                continue;
            }
            let (lives, _, number) = other.client.rank(false);
            if (lives, false, number) > rank {
                return None;
            }
            // One that would yield to this one once it has its greeting needn't wait for it.
            if (lives, true, number) < rank {
                lower.push(number);
            }
        }
        Some(lower)
    }

    /// Lets go of a window that was coming, as if it never had.
    fn turn_back(&mut self, index: usize) {
        let gone = self.arriving.remove(index);
        self.app.remove_view(gone.client.view);
        self.uncount();
    }

    /// A window has its greeting: it's a client from now, in the place of what stood for it and
    /// of its connections numbered `lower` (`outranked_by`).
    fn admit(&mut self, client: Client, lower: &[u64]) {
        let view = client.view;
        self.app.with_view(view, |app| app.view.arriving = false);
        // An App always has one view, even when nobody is attached. Replace that
        // placeholder only once the first client has received its greeting.
        if self.clients.is_empty() {
            let stood = self.app.sizing_view();
            // What opened while this window was on its way went to the view that stood for it.
            if let Some((_, before)) = client.stood.filter(|(of, _)| *of == stood) {
                self.app.hand_over_brought(stood, before, view);
            }
            self.app.remove_view(stood);
            if std::mem::take(&mut self.returning) {
                self.app.welcome_back();
            }
        }
        if client.state.is_some() {
            self.app.used_last(view);
        }
        // Desktop has no workspace bar and never sends Chrome.
        if client.kind == ClientKind::Desktop {
            self.app.with_view(view, |app| {
                app.view.in_front = true;
                app.place_keys();
                app.tell_keys();
            });
        }
        if self.resting {
            self.resting = false;
            self.app.wake_language_servers();
        }
        self.alone_since = None;
        if client.recoverable {
            self.waiting_for_remote = false;
        }
        // A window attaching again replaces its earlier connection, which may not have
        // closed yet: it isn't counted twice, nor among its own others (#108).
        for earlier in &mut self.clients {
            earlier.disconnected |= lower.contains(&earlier.number);
        }
        while let Some(at) =
            (self.arriving.iter()).position(|coming| lower.contains(&coming.client.number))
        {
            self.turn_back(at);
        }
        // A key from a window that acknowledges frames as it takes them may have been decided
        // under anything: its buttons answer the question, and Escape (Codex's final recheck, 8).
        let keys = client.caps.acks_shown || client.state.is_some();
        let stamps = client.caps.acks_shown;
        let covered = client.covered;
        self.clients.push(client);
        self.app.with_view(view, |app| {
            app.view.keys_answer_dialogs = keys;
            app.view.stamps_input = stamps;
            if covered {
                app.rows_unseen();
            }
        });
        self.tell_showing();
    }

    /// Whether this server may end as `Shutdown` asked: a stop that ends what runs names it,
    /// and what it would end is still what was listed under that token, as the live server
    /// counts it now (Codex on #107, 11, and its third look, 8). A step down, which ends
    /// nothing, needs none. If not, why, and whether it was what it ends that changed.
    /// `asker` is the attached client asking, which wasn't there when it was listed. Whether
    /// what it holds lets it end is `leave`'s to say.
    fn may_end(
        &mut self,
        expect: Option<&str>,
        keep_sessions: bool,
        asker: Option<usize>,
    ) -> Result<(), (bool, String)> {
        let Some(expect) = expect else {
            return if keep_sessions {
                Ok(())
            } else {
                Err((
                    false,
                    "a stop must name what it ends: list the server again, and stop it by what \
                     it was listed as"
                        .into(),
                ))
            };
        };
        // Agreed to whatever runs, where it couldn't be listed: that word covers it, as `server
        // stop`, run as this user, says by the key it left, and what it holds
        // is `leave`'s to keep, as for any stop (claude-1 on batch 13's Linux check).
        if let Some(key) = expect.strip_prefix(cellix_wire::STOP_WHATEVER) {
            return take_whatever(&self.root, key, &self.runtime).map_err(|why| (false, why));
        }
        self.tell_jobs(asker);
        // Read here, as the route answers `cellix server ls`: a server asking its own socket
        // under load was told nothing, and a stop it had listed was refused as changed
        // (claude-5 on #107's merge).
        let views = (self.showing.as_ref())
            .and_then(|showing| showing.lock().ok().map(|showing| *showing))
            .unwrap_or_default();
        let set =
            (self.jobs.as_ref()).and_then(|jobs| jobs.lock().ok().and_then(|set| set.clone()));
        let facts = (self.windows.as_ref()).and_then(|windows| windows.facts(views, set));
        let now = facts.map(|mut facts| {
            if let Some(asker) = asker.and_then(|index| self.clients.get(index)) {
                if asker.kind == ClientKind::Desktop {
                    facts.desktop = facts.desktop.saturating_sub(1);
                } else {
                    facts.terminal = facts.terminal.saturating_sub(1);
                }
            }
            cellix_agent::route::stop_token(
                &self.runtime,
                Some(facts.pid),
                Some(facts.desktop + facts.terminal),
                facts.running.as_deref(),
                facts.members.as_deref(),
            )
        });
        self.tell_jobs(None);
        // One that can't tell what it would end stays, and says so: never ends on a guess.
        let Some(now) = now else {
            return Err((
                false,
                "it couldn't tell what stopping it would end, so nothing was stopped".into(),
            ));
        };
        if now != expect {
            return Err((true, "what it would end changed since it was listed".into()));
        }
        Ok(())
    }

    /// Tells the route what stopping this server would end now, by name and by identity: what
    /// runs, and each window but `leaving_out`'s (Codex on #107, 12, and its recheck, 10).
    fn tell_jobs(&self, leaving_out: Option<usize>) {
        if let Some(jobs) = &self.jobs
            && let Ok(mut jobs) = jobs.lock()
        {
            // The windows as `tell_showing` counts them: one gone isn't among them.
            let views = (self.clients.iter().enumerate())
                .filter(|(index, client)| Some(*index) != leaving_out && !client.disconnected)
                .map(|(_, client)| format!("v{}", client.view));
            // From one look: a listing names all that its token stands for.
            let listed = self.ends_with_stop();
            let mut members = listed.members.clone();
            members.extend(views);
            let may_run_on = listed
                .may_run_on()
                .into_iter()
                .map(|left| left.name)
                .collect();
            *jobs = Some(cellix_agent::route::StopSet {
                running: listed.names,
                members,
                may_run_on,
            });
        }
    }

    /// What a stop of this server ends, by name and by identity: what quitting would, and the
    /// idle kernels, whose variables only this asks about.
    fn ends_with_stop(&self) -> crate::app::StopListed {
        let mut listed = self.app.stop_listed();
        let (names, ids): (Vec<String>, Vec<String>) = self.app.kernels_idle().into_iter().unzip();
        listed.names.extend(names);
        listed.members.extend(ids);
        listed
    }

    /// Tells each view which other windows are attached (#108), and the route how many of
    /// each kind there are.
    fn tell_showing(&mut self) {
        let all: Vec<cellix_wire::Elsewhere> = (self.clients.iter())
            .filter(|client| !client.disconnected)
            .map(|client| cellix_wire::Elsewhere {
                view: client.view,
                kind: client.kind,
                machine: client.machine.clone(),
            })
            .collect();
        for client in &mut self.clients {
            let others: Vec<_> = (all.iter())
                .filter(|other| other.view != client.view)
                .cloned()
                .collect();
            self.app
                .with_view(client.view, |app| app.view.others = others);
            client.stale = true;
        }
        if let Some(showing) = &self.showing
            && let Ok(mut showing) = showing.lock()
        {
            showing.desktop = all.iter().filter(|c| c.kind == ClientKind::Desktop).count();
            showing.terminal = all.len() - showing.desktop;
        }
        // Which windows they are changes with how many: told together, a listing between
        // ticks names the same windows it counts.
        self.tell_jobs(None);
    }

    /// Takes what each client sent, in the order it came, under its own view.
    fn hear(&mut self) {
        for index in 0..self.clients.len() {
            let client = &mut self.clients[index];
            if let Some(reply) = client.profile.as_mut().and_then(profile::Storage::poll) {
                client.send(&ServerMsg::Profile(reply));
            }
            // Looked at before each: what it asks for is answered, and past what's kept for it
            // nothing more it sent is done.
            while self.clients[index].has_room()
                && let Some(msg) = self.clients[index].conn.try_recv()
            {
                self.take(index, msg);
                if self.ended.is_some() {
                    return;
                }
            }
        }
    }

    /// Lets go of clients whose connections closed.
    fn drop_gone(&mut self, now: Instant) {
        let mut index = 0;
        while index < self.clients.len() {
            let client = &self.clients[index];
            if client.disconnected || client.failed() || client.conn.closed() {
                let gone = self.clients.remove(index);
                if gone.recoverable
                    && !matches!(gone.quit, QuitResult::Kept | QuitResult::Stopped)
                    && !self.clients.iter().any(|client| client.recoverable)
                {
                    self.waiting_for_remote = true;
                }
                self.tell_showing();
                self.app.remove_view(gone.view);
                self.uncount();
                if gone.linger {
                    self.lingering.push((gone.conn, now));
                }
                // What's shared may have been laid out for it: the others draw again.
                self.stale_all();
            } else {
                index += 1;
            }
        }
        if self.clients.is_empty() && self.alone_since.is_none() {
            self.alone_since = Some(now);
            self.returning = true;
        }
    }

    fn stale_all(&mut self) {
        for client in &mut self.clients {
            client.stale = true;
        }
    }

    /// Takes a client's message, whatever it is. For a state window everything it does to the
    /// App goes by what that window last showed (`App::stand_for`), said here once, so no
    /// message can go round it; what the App says of one that isn't an action, whose reply
    /// says it, goes to the window that sent it.
    fn take(&mut self, index: usize, msg: ClientMsg) {
        let view = self.clients[index].view;
        let Some(behalf) = self.clients[index].state.as_ref().map(state::Link::behalf) else {
            return self.take_message(index, msg);
        };
        let told = matches!(
            msg,
            ClientMsg::Input(_)
                | ClientMsg::Paste(_)
                | ClientMsg::Drop { .. }
                | ClientMsg::ClipboardAnswer { .. }
                | ClientMsg::Transfer(_)
                | ClientMsg::Act(cellix_wire::state::Act {
                    action: cellix_wire::state::Action::Answer(_)
                        | cellix_wire::state::Action::AnswerSeen { .. },
                    ..
                })
                | ClientMsg::Command(
                    WireCommand::Run(_)
                        | WireCommand::Shortcut(_)
                        | WireCommand::Say(_)
                        | WireCommand::OpenWorkspace
                        | WireCommand::SetupProjectHarness
                        | WireCommand::AdoptProjectHarness
                        | WireCommand::ManageProjectHarness
                        | WireCommand::OpenProjectCompass(_)
                )
        );
        let before = told.then(|| self.app.take_said());
        let undo = self.app.state_undo_token();
        self.app.take_refused();
        let launch = match &msg {
            ClientMsg::Act(act) if state::launches(&act.action) => Some(act.serial),
            _ => None,
        };
        let was = self.app.stand_for(view, Some(behalf));
        self.take_message(index, msg);
        let acted = self.app.stand_for(view, was);
        if let Some(id) = acted.and_then(|window| window.program) {
            let client = &mut self.clients[index];
            if let Some(link) = &mut client.state {
                if let Some(serial) = launch
                    && client.minor >= cellix_wire::state::LAUNCHED_SINCE
                {
                    link.programs
                        .pending
                        .push(cellix_wire::state::Change::Launched { id, serial });
                } else if client.minor >= cellix_wire::state::OPEN_PROGRAM_SINCE {
                    link.programs
                        .pending
                        .push(cellix_wire::state::Change::Opened { id, line: None });
                } else {
                    link.tell("Update this window to open an agent's terminal".into());
                }
                client.stale = true;
            }
        }
        let Some(before) = before else {
            return;
        };
        let said = self.app.take_said();
        // A refusal is that window's alone: the bar the frame windows share says what it did.
        let shared = !said.is_empty() && !self.app.take_refused();
        self.app.say(if shared { &said } else { &before });
        // The window says itself what can be undone, with the key it has for it.
        let undoable = self.app.state_undo_token() > undo;
        if !said.is_empty()
            && !undoable
            && let Some(link) = &mut self.clients[index].state
        {
            link.tell(said);
        }
    }

    fn take_message(&mut self, index: usize, msg: ClientMsg) {
        // Once a window has let go, or the workspace's last quit is decided, nothing changes
        // it: what was kept as it let go is what there is, by keys or the state route alike
        // (Codex's recheck of #107, 6, and its third look, 9). Only what changes nothing is
        // taken: the connection's own upkeep, and its going.
        let leaving = self.app.quit
            || self
                .app
                .with_view(self.clients[index].view, |app| app.letting_go());
        let upkeep = matches!(
            &msg,
            ClientMsg::Resize(_)
                | ClientMsg::Focus(_)
                | ClientMsg::Look { .. }
                | ClientMsg::Ack { .. }
                | ClientMsg::Redraw
                | ClientMsg::Watch(_)
                | ClientMsg::WatchFigures(_)
                | ClientMsg::Applied { .. }
                | ClientMsg::Resync(_)
                | ClientMsg::Shutdown { .. }
                | ClientMsg::Profile(_)
                | ClientMsg::Forwards(_)
                | ClientMsg::Command(WireCommand::Detach)
        );
        if leaving && !upkeep {
            return;
        }
        // Focus changes, hover, heartbeat and frame acknowledgements are
        // not evidence of where the person is working.
        let acted = match &msg {
            ClientMsg::Input(cellix_wire::Input::Mouse {
                kind: cellix_wire::MouseKind::Move,
                ..
            }) => false,
            ClientMsg::Input(_)
            | ClientMsg::Paste(_)
            | ClientMsg::Drop { .. }
            | ClientMsg::AttachPictures { .. }
            | ClientMsg::StorePagePicture { .. }
            | ClientMsg::StorePaste { .. } => true,
            ClientMsg::Command(command) => matches!(
                command,
                WireCommand::Shortcut(_)
                    | WireCommand::Run(_)
                    | WireCommand::OpenFile(_)
                    | WireCommand::OpenSettings(_)
                    | WireCommand::Attend(_)
                    | WireCommand::Dismiss(_)
                    | WireCommand::Answer { .. }
                    | WireCommand::ShowAgent { .. }
                    | WireCommand::StartAgent(_)
                    | WireCommand::ElementComment { .. }
                    | WireCommand::BrowserTaken(true)
                    | WireCommand::LookAtAgent(_)
                    | WireCommand::FoldAgent(_)
                    | WireCommand::ReviveAll
                    | WireCommand::OpenProjectCompass(_)
                    | WireCommand::ScheduleBrief { .. }
                    | WireCommand::SetBranch(_)
                    | WireCommand::OpenWorkspace
                    | WireCommand::CloseWorkspace
                    | WireCommand::SetupProjectHarness
                    | WireCommand::AdoptProjectHarness
                    | WireCommand::ManageProjectHarness
                    | WireCommand::ClearFinished
                    | WireCommand::DismissShown { .. }
                    | WireCommand::ClearShown(_)
                    | WireCommand::AnswerShown { .. }
            ),
            _ => false,
        };
        if acted {
            self.input_order += 1;
            self.clients[index].last_input = self.input_order;
        }
        let view = self.clients[index].view;
        let comment = matches!(&msg, ClientMsg::AttachPictures { .. });
        // A test's crash: the server ends at the first thing typed, its sessions running on.
        let typed = match &msg {
            ClientMsg::Input(_) => true,
            ClientMsg::Act(act) => matches!(
                act.action,
                cellix_wire::state::Action::Edit { .. }
                    | cellix_wire::state::Action::Typed { .. }
                    | cellix_wire::state::Action::Marked { .. }
            ),
            _ => false,
        };
        if typed && std::env::var_os("CELLIX_SERVER_PANIC_FOR_TEST").is_some() {
            panic!("CELLIX_SERVER_PANIC_FOR_TEST");
        }
        match msg {
            ClientMsg::Hello(_) | ClientMsg::Unknown => return,
            ClientMsg::Covered(covered) => self.set_covered(index, covered),
            ClientMsg::Profile(request) => {
                let client = &mut self.clients[index];
                if let Some(store) = &mut client.profile {
                    if !store.submit(request) {
                        client.disconnected = true;
                    }
                } else {
                    client.send(&ServerMsg::Profile(cellix_wire::profile::Reply::Failed));
                }
            }
            ClientMsg::Ack { seq } => {
                let client = &mut self.clients[index];
                crate::input_trace::note(|| {
                    format!(
                        "server ack {seq}, acked {} of {} sent",
                        client.acked,
                        client.sender.seq()
                    )
                });
                let named = seq.min(client.sender.seq());
                client.acked = client.acked.max(named);
                if named <= client.void {
                    return;
                }
                client.shown = client.shown.max(named);
                // The frame made after it was seen again is on its screen: from now, what it
                // shows stands its time (#185).
                if let Some(Some(fresh)) = client.fresh
                    && client.shown >= fresh
                {
                    client.fresh = None;
                    self.app.with_view(view, App::rows_seen_again);
                }
                self.question_acked(index);
                self.dialog_acked(index);
                self.draw_acked(index);
                return;
            }
            ClientMsg::WatchFigures(watch) => {
                let client = &mut self.clients[index];
                if let Some(link) = &mut client.state {
                    link.watch_figures(watch);
                    client.stale = true;
                }
                return;
            }
            ClientMsg::Watch(watch) => {
                let client = &mut self.clients[index];
                if let Some(link) = &mut client.state {
                    link.watch(watch);
                    client.stale = true;
                }
                // A program watched is numbered from now, before anything is sent of it.
                self.count_watched();
                return;
            }
            ClientMsg::Applied { seq } => {
                let client = &mut self.clients[index];
                if let Some(link) = &mut client.state {
                    link.applied(seq);
                    client.stale = true;
                }
                return;
            }
            ClientMsg::Resync(_) => {
                let client = &mut self.clients[index];
                if let Some(link) = &mut client.state {
                    link.resync();
                    client.stale = true;
                }
                return;
            }
            ClientMsg::Act(act) => {
                // What it is and no more: a typed or pasted text stays out of the trace.
                crate::input_trace::note(|| {
                    let action = format!("{:?}", act.action);
                    let name = action.split(|c: char| !c.is_alphanumeric()).next();
                    format!("server takes act {}", name.unwrap_or_default())
                });
                let Core {
                    app,
                    clients,
                    shared,
                    ..
                } = self;
                let Some(link) = clients[index].state.as_mut() else {
                    return;
                };
                let person = !state::by_itself(&act.action);
                app.with_view(view, |app| link.act(app, shared, act));
                if person {
                    app.used_last(view);
                    self.input_order += 1;
                    self.clients[index].last_input = self.input_order;
                }
                self.clients[index].echo = true;
            }
            ClientMsg::Redraw => {
                let client = &mut self.clients[index];
                client.sender.restart();
                client.facts = None;
                client.sent.clear();
                // Frames it lost show it nothing: only the whole one coming does.
                client.dialogs.clear();
                client.acked = client.sender.seq();
                client.forget_sent();
                client.stale = true;
                return;
            }
            ClientMsg::Shutdown {
                keep_sessions,
                end_unheld,
                expect,
            } => {
                // A test's hung server: it answers nothing more, and doesn't go.
                if std::env::var_os("CELLIX_SERVER_HANG_FOR_TEST").is_some() {
                    loop {
                        std::thread::sleep(Duration::from_secs(3600));
                    }
                }
                if !keep_sessions {
                    let number = self.clients[index].number;
                    self.stop_asked(number, end_unheld, expect);
                    return;
                }
                if let Some(ending) = self.stays(keep_sessions, end_unheld) {
                    let client = &mut self.clients[index];
                    if client.minor >= STAYING_MINOR {
                        client.send(&ServerMsg::Staying { ending });
                    } else {
                        // A peer from before 1.29 reads nothing that says so, and waits for
                        // the server to go: it's let go now, and the windows say why. Held, it
                        // would conclude the same 5 s later (0.38's step down).
                        client.disconnected = true;
                    }
                    return;
                }
                let reason = if keep_sessions {
                    ByeReason::Upgrading
                } else {
                    ByeReason::Shutdown
                };
                // Nothing ends that wasn't listed, or before what it holds is kept (Codex on
                // #107, 1 and 11). This client is one of the windows counted.
                let whatever = whatever(expect.as_deref());
                let left =
                    (self.may_end(expect.as_deref(), keep_sessions, Some(index))).and_then(|()| {
                        (self.leave_telling(
                            keep_sessions,
                            end_unheld,
                            reason,
                            whatever,
                            Asker::Client(index),
                        ))
                        .map_err(|why| (false, why))
                    });
                match left {
                    Ok(()) => {}
                    Err((changed, why)) => {
                        let client = &mut self.clients[index];
                        client.send(&ServerMsg::NotStopped { changed, why });
                        client.recoverable = false;
                        client.disconnected = true;
                        // As a refused greeting is: held open for one that can't read why.
                        client.linger = held(Some((cellix_wire::MAJOR, client.minor)), false);
                    }
                }
                return;
            }
            ClientMsg::Input(input) => {
                crate::input_trace::note(|| {
                    format!("server takes {}", crate::input_trace::input(&input))
                });
                let size = self.app.with_view(view, |app| app.size());
                let immediate = !matches!(
                    input,
                    cellix_wire::Input::Mouse {
                        kind: cellix_wire::MouseKind::Move | cellix_wire::MouseKind::Drag,
                        ..
                    }
                );
                // How long the dialog had stood on the window as it read this input.
                let seen = self.clients[index].seen.take();
                for event in input::events(input, size) {
                    self.app.with_view(view, |app| {
                        app.view.seen = seen;
                        app.handle(event);
                        app.view.seen = None;
                    });
                }
                self.clients[index].echo |= immediate;
            }
            ClientMsg::Seen { dialog, ms } => {
                self.clients[index].seen = Some((dialog, ms));
            }
            ClientMsg::Resize(display) => {
                self.clients[index]
                    .conn
                    .set_deflate(display.link == cellix_wire::Link::Remote);
                self.app.set_display(view, &display);
                // A terminal's window says it again, the same, as it changes with a button down:
                // what this view drags is let go of. Not a Desktop's, which sizes its panes as
                // it lays them out, its own dividers' drags among the reasons.
                if self.clients[index].kind == ClientKind::Terminal {
                    self.app.with_view(view, App::let_go_of_drags);
                }
                // A new size, font or interface size moves what was drawn, even in the same
                // cells: what the window took before shows nothing to answer, and its
                // acknowledgements after this only give their credit back (Codex's final
                // recheck, 5).
                // And it shows the dialog again with a whole frame, even where its pixels
                // are those it had (Codex's recheck of ad643bff, 5).
                let client = &mut self.clients[index];
                client.dialogs.clear();
                client.dialog_question = None;
                client.forget_sent();
                client.sender.restart();
                client.stale = true;
                self.app.with_view(view, App::forget_dialog_layouts);
                // And its cards and rows: a press waits for a frame shown at the new size
                // (codex-106's recheck of 0.39.2).
                self.app.with_view(view, App::forget_shown_rows);
            }
            ClientMsg::Focus(focused) => {
                self.clients[index].focused = focused;
                // A window that doesn't say when it's covered is while it's behind (#185).
                if !self.clients[index].caps.covers {
                    self.set_covered(index, !focused);
                }
                self.app.with_view(view, |app| {
                    app.set_window_focused(focused);
                    if focused {
                        app.window_returned();
                    } else {
                        // Saving on focus change saves as the window is left, as VS Code does.
                        app.window_left();
                    }
                });
            }
            ClientMsg::Look { light, background } => {
                self.app.with_view(view, |app| {
                    app.follow_terminal_theme(Some(light));
                    let Rgb(r, g, b) = background;
                    app.match_terminal_background(Some((r, g, b)));
                });
            }
            // A paste, a drop, the clipboard's answer to a paste and a kitty transfer are the
            // person's own acts, by routes of their own: a question one puts stands in front
            // (`App::put_question`).
            // A state window's selection and program live on the client.
            // Never route an older client's unaddressed paste through App.
            ClientMsg::Paste(_) | ClientMsg::Drop { .. } | ClientMsg::ClipboardAnswer { .. }
                if self.clients[index].state.is_some() =>
            {
                self.app.with_view(view, |app| {
                    if !app.page_keeps_paste() {
                        app.refuse("No destination was given, so nothing was pasted");
                    }
                });
            }
            ClientMsg::StorePagePicture {
                number,
                document,
                picture,
            } => {
                let client = &mut self.clients[index];
                if client.state.is_some() {
                    let stored = self.app.with_view(view, |app| {
                        if app.page_keeps_paste() {
                            return Err(app.take_said());
                        }
                        app.store_page_picture(document, &picture)
                    });
                    let (paths, warning) = match stored {
                        Ok(path) => (vec![path], None),
                        Err(why) => (Vec::new(), Some(why)),
                    };
                    client.send(&ServerMsg::StoredPaste {
                        number,
                        paths,
                        warning,
                    });
                }
            }
            ClientMsg::AttachPictures { number, paste }
            | ClientMsg::StorePaste { number, paste } => {
                let client = &mut self.clients[index];
                let since = if comment {
                    cellix_wire::ATTACH_PICTURES_SINCE
                } else {
                    cellix_wire::STORE_PASTE_SINCE
                };
                if client.state.is_some() && client.minor >= since {
                    // Copied on the person's computer: kitty hands them over, and the window is
                    // answered once they're here.
                    let fetched = match &paste {
                        cellix_wire::Paste::Paths(copied)
                            if client.minor >= cellix_wire::FETCH_COPIED_SINCE =>
                        {
                            self.app.with_view(view, |app| {
                                !app.page_keeps_paste()
                                    && app.fetch_for_window(number, comment, copied)
                            })
                        }
                        _ => false,
                    };
                    if !fetched {
                        let (paths, warning) = self.app.with_view(view, |app| {
                            if app.page_keeps_paste() {
                                (Vec::new(), Some(app.take_said()))
                            } else if comment {
                                app.store_comment_pictures(paste)
                            } else {
                                app.store_paste(paste)
                            }
                        });
                        client.send(&ServerMsg::StoredPaste {
                            number,
                            paths,
                            warning,
                        });
                    }
                }
            }
            ClientMsg::Paste(paste) => self
                .app
                .with_view(view, |app| app.as_person(|app| paste_into(app, paste))),
            ClientMsg::Drop { x, y, items } => {
                let size = self.app.with_view(view, |app| app.size());
                let to = cellix_wire::Input::Mouse {
                    steps: 1,
                    kind: cellix_wire::MouseKind::Move,
                    x,
                    y,
                    mods: cellix_wire::Mods::default(),
                };
                self.app.with_view(view, |app| {
                    app.as_person(|app| {
                        if app.page_keeps_paste() {
                            return;
                        }
                        for event in input::events(to, size) {
                            app.handle(event);
                        }
                        let mut paths = Vec::new();
                        let mut files = Vec::new();
                        for item in items {
                            match item {
                                Dropped::Path(path) => paths.push(path),
                                Dropped::File(file) => files.push(file),
                                Dropped::Text(text) => app.handle(Event::Paste(text)),
                            }
                        }
                        if !paths.is_empty() {
                            app.paste_copied_files(paths);
                        }
                        if !files.is_empty() {
                            app.paste_files(files);
                        }
                    })
                });
            }
            ClientMsg::ClipboardAnswer { id, picture } => {
                let client = &self.clients[index];
                if !client.caps.clipboard_read || id == 0 || id != client.reads {
                    return;
                }
                self.app.with_view(view, |app| {
                    app.as_person(|app| {
                        if !app.asking_clipboard() {
                            return;
                        }
                        match picture {
                            Some(picture)
                                if picture.mime.starts_with("image/")
                                    && picture.bytes.len() <= 20 * 1024 * 1024 =>
                            {
                                app.paste_picture(&picture.bytes, &picture.mime)
                            }
                            _ => app.clipboard_refused(),
                        }
                    })
                });
            }
            ClientMsg::Transfer(body) => self
                .app
                .with_view(view, |app| app.as_person(|app| app.transfer_message(&body))),
            // From a client older than the message, never sent: ignored if one is.
            ClientMsg::Forwards(_) if self.clients[index].minor < cellix_wire::FORWARDS_SINCE => {}
            ClientMsg::Forwards(forwards) => self.app.with_view(view, |app| {
                app.view.forwards = forwards.into_iter().map(|f| (f.remote, f.local)).collect();
            }),
            // From a client older than the messages, never sent: ignored if one is.
            ClientMsg::Files(_) if self.clients[index].minor < cellix_wire::files::SINCE => {}
            ClientMsg::Files(request) => {
                // An upload lands where the Explorer has a folder chosen, else the workspace's.
                let dest = match request {
                    cellix_wire::files::Request::Upload { .. } => {
                        self.app.with_view(view, |app| app.upload_dir())
                    }
                    _ => self.root.clone(),
                };
                let client = &mut self.clients[index];
                let reply = client.files.request(&self.root, &dest, request);
                let published = client.files.take_published();
                if let Some(reply) = reply {
                    client.send(&ServerMsg::Files(reply));
                }
                if let Some(path) = published {
                    self.app.with_view(view, |app| app.uploaded(&path));
                }
            }
            ClientMsg::Chrome(chrome) => self.app.set_chrome(view, &chrome),
            ClientMsg::Command(command) => self.command(index, command),
        }
        // What's shared changed for everyone; each client's own frame shows it.
        self.stale_all();
    }

    /// A window's command, the person's own act: a question it puts stands in front of one
    /// up, where what the server does by itself doesn't (`App::put_question`).
    fn command(&mut self, index: usize, command: WireCommand) {
        let bidden = self.app.bid(true);
        self.command_bidden(index, command);
        self.app.bid(bidden);
    }

    fn command_bidden(&mut self, index: usize, command: WireCommand) {
        let view = self.clients[index].view;
        match command {
            WireCommand::Detach => {
                self.clients[index].recoverable = false;
                self.clients[index].disconnected = true;
            }
            WireCommand::RequestQuit
            | WireCommand::Quit
            | WireCommand::KeepRunning
            | WireCommand::Stop
            | WireCommand::StopShown(_)
            | WireCommand::CloseWorkspace => {
                // With other clients attached, a quit only lets this one go, asking nothing.
                // The last one lets it go too, unless something runs (`App::detach_served`).
                // One that has let go doesn't count, until it's gone: two quits leave one of
                // them the last, which keeps the edits (Codex on #107, 3, and its recheck, 6).
                // A window lets go by its view's word, whichever way it quit: by key, by the
                // command, or already relayed.
                let others: Vec<ViewId> = (self.clients.iter().enumerate())
                    .filter(|(i, c)| *i != index && !c.disconnected)
                    .map(|(_, c)| c.view)
                    .collect();
                let staying = (others.into_iter())
                    .filter(|other| !self.app.with_view(*other, |app| app.letting_go()))
                    .count();
                // Each request is answered, though its answer is the one before's: a window
                // that set its own back to waiting never waits on one skipped as unchanged
                // (Codex on #107's Stop fix, 5).
                self.clients[index].summary = None;
                let stop = matches!(command, WireCommand::Stop | WireCommand::StopShown(_));
                // A Stop isn't taken for a close here because a window came since it was
                // shown: nothing is stopped, and the window that asked is told it runs on
                // (Codex on #107's Stop fix, 4).
                if staying > 0 && stop {
                    self.app.with_view(view, |app| {
                        app.stop_let_go(
                            "Another window shows this workspace now, so nothing was stopped: \
                             it runs on there. Close here to leave it running, or stop it from \
                             that window",
                        );
                    });
                    self.clients[index].quit = QuitResult::Cancelled;
                    return;
                }
                if staying > 0 {
                    self.app.with_view(view, App::let_go);
                    self.clients[index].quit = QuitResult::Kept;
                    return;
                }
                let keep = !matches!(command, WireCommand::Stop | WireCommand::StopShown(_));
                self.app.closing_workspace = matches!(command, WireCommand::CloseWorkspace);
                let desktop = self.app.with_view(view, |app| app.view.desktop);
                // A Stop ends only what the window showed it would: by its token, which a Stop
                // without one lacks, so that one is asked about (Codex's third look at #107, 6).
                let shown = match &command {
                    WireCommand::StopShown(token) => Some(token.as_str()),
                    _ => None,
                };
                let asked = self.app.with_view(view, |app| {
                    let chosen = matches!(
                        command,
                        WireCommand::KeepRunning | WireCommand::Stop | WireCommand::StopShown(_)
                    );
                    if desktop && chosen {
                        app.view.page = None;
                        app.request_desktop_quit(keep, shown)
                    } else if chosen {
                        app.quit_choosing(keep, shown)
                    } else {
                        app.run(Command::Quit);
                        true
                    }
                });
                self.clients[index].quit = if asked {
                    QuitResult::Pending
                } else {
                    QuitResult::Cancelled
                };
            }
            WireCommand::OpenFile(named) => {
                let (path, line) = named_file(&self.root, &named);
                // Asked for by name, it has the keyboard, as a file named to `cellix` has.
                let opened = self.app.with_view(view, |app| match app.open(&path) {
                    Ok(()) => {
                        if let Some(line) = line {
                            app.go_to_line_in_front(line);
                        }
                        app.keep_keys_in_file();
                        app.state_id_of(&path)
                    }
                    Err(e) => {
                        app.say(format!("Could not open {}: {e}", path.display()));
                        None
                    }
                });
                // A state window puts it in front itself, at the line, told which document
                // it is, as for a Ctrl+press on a program's output (1.33).
                let client = &mut self.clients[index];
                if let (Some(id), Some(link)) = (opened, client.state.as_mut())
                    && link.opens_from
                {
                    let line = line.and_then(|line| u32::try_from(line).ok());
                    (link.programs.pending).push(cellix_wire::state::Change::Opened { id, line });
                    client.stale = true;
                }
            }
            WireCommand::BrowserAnswer { id, result } => self
                .app
                .with_view(view, |app| app.browser_answer(id, result)),
            WireCommand::BrowserTaken(taken) => self
                .app
                .with_view(view, |app| app.view.browser_taken = taken),
            WireCommand::ElementComment {
                url,
                selector,
                text,
            } => self
                .app
                .with_view(view, |app| app.element_comment(&url, &selector, &text)),
            WireCommand::PageEvidence { url, png } => self
                .app
                .with_view(view, |app| app.page_evidence(&url, &png)),
            WireCommand::Unknown => {}
            WireCommand::OpenSettings(scope) => self
                .app
                .with_view(view, |app| app.open_settings_scope(scope)),
            WireCommand::ShowCompass(show) => {
                let client = &mut self.clients[index];
                if let Some(link) = &mut client.state
                    && client.kind != ClientKind::Desktop
                {
                    link.show_compass(show);
                }
                self.app
                    .with_view(view, |app| app.set_compass_visible(show))
            }
            WireCommand::Say(text) => self.app.with_view(view, |app| app.say(text)),
            WireCommand::LookAtAgent(session) | WireCommand::ShowAgent { session, .. } => {
                self.app.with_view(view, |app| app.look_at_agent(&session))
            }
            WireCommand::FoldAgent(session) => {
                self.app.with_view(view, |app| app.fold_agent(&session))
            }
            WireCommand::Attend(key) => self.app.with_view(view, |app| app.attend(&key)),
            // A window before 1.34 names what it lets go of by key alone, which can't say which
            // of two under one key it showed: nothing is done, and it's told why, in words it
            // can draw (#107, 8).
            WireCommand::Dismiss(_) | WireCommand::ClearFinished => self
                .app
                .with_view(view, |app| app.say(crate::above::OLDER_WINDOW)),
            WireCommand::DismissShown { key, occurrence } => {
                if !self.app.dismiss_shown(&key, occurrence) {
                    self.app
                        .with_view(view, |app| app.say(crate::above::CHANGED));
                }
            }
            // The window says how many it left, of every workspace it cleared at once.
            WireCommand::ClearShown(shown) => {
                self.app.clear_shown(&shown);
            }
            WireCommand::Answer { key, allow } => self
                .app
                .with_view(view, |app| app.answer_from_list(&key, allow)),
            // Only a window that keeps each button's time itself answers from its list; what it
            // pressed is checked and answered in one call, and it alone is told what came of it
            // (#172; codex-106).
            WireCommand::AnswerShown {
                press,
                key,
                occurrence,
                allow,
                shown,
                ms,
                whole,
            } => {
                let outcome = if self.clients[index].answers_from_list() && occurrence != 0 {
                    self.app.with_view(view, |app| {
                        app.answer_shown(&key, occurrence, allow, shown, ms, whole)
                    })
                } else {
                    cellix_wire::ListOutcome::Refused
                };
                self.clients[index].send(&ServerMsg::ListAnswered { press, outcome });
            }
            WireCommand::ReviveAll => {
                self.app.with_view(view, App::revive_all);
            }
            // A project's page, which only frames can draw from here: a state window opens its
            // own.
            WireCommand::OpenProjectCompass(_) if self.clients[index].state.is_some() => {
                let why = "Opening a project's Compass isn't something this window can do yet";
                self.app.with_view(view, |app| app.refuse(why));
            }
            WireCommand::OpenProjectCompass(root) => self
                .app
                .with_view(view, |app| app.open_project_compass(root.into())),
            WireCommand::ScheduleBrief { revision, ids } => self
                .app
                .with_view(view, |app| app.schedule_brief(revision, ids)),
            // The test window supplies a branch without a repository. In a real
            // workspace the server reads the branch from the repository itself.
            WireCommand::SetBranch(_branch) => {
                #[cfg(test)]
                self.app.set_branch(&_branch);
            }
            WireCommand::Unpoint => self.app.with_view(view, App::unpoint),
            WireCommand::Shortcut(name) => {
                self.clients[index].echo = true;
                self.app.with_view(view, |app| app.shortcut(&name));
            }
            WireCommand::Keyboard(keys) => self.app.with_view(view, |app| app.use_keyboard(keys)),
            WireCommand::Imported(data) => self.app.with_view(view, |app| app.client_import(data)),
            WireCommand::Run(name) => {
                if let Some((_, cmd)) = crate::palette::COMMANDS
                    .iter()
                    .find(|(label, _)| *label == name)
                {
                    self.app.with_view(view, |app| app.run(*cmd));
                } else if self.clients[index].state.is_some() {
                    let unknown = format!("This workspace doesn't know the command {name}");
                    self.app.with_view(view, |app| app.refuse(unknown));
                }
            }
            WireCommand::OpenWorkspace => self
                .app
                .with_view(view, |app| app.run(Command::OpenWorkspace)),
            WireCommand::SetupProjectHarness => self
                .app
                .with_view(view, |app| app.run(Command::SetupProjectHarness)),
            WireCommand::AdoptProjectHarness => self
                .app
                .with_view(view, |app| app.run(Command::AdoptProjectHarness)),
            WireCommand::ManageProjectHarness => self
                .app
                .with_view(view, |app| app.run(Command::ManageProjectHarness)),
            WireCommand::StartAgent(program) => {
                self.app.with_view(view, |app| app.open_agent(&program))
            }
            WireCommand::KeepKeysInFile => self.app.with_view(view, App::keep_keys_in_file),
        }
    }

    /// Tells every state window what the workspace has said by itself since `before`
    /// (`App::said_count`), as the bar the frame windows share shows it.
    fn tell_all(&mut self, before: u64) {
        let (count, words) = self.app.said_count();
        if count == before || words.is_empty() {
            return;
        }
        for client in &mut self.clients {
            if let Some(link) = &mut client.state {
                link.tell(words.clone());
                client.stale = true;
            }
        }
    }

    /// Takes what the route passed on: agents' and the CLI's requests, as a window answers
    /// them, and polls the App. Says whether anything changed.
    fn serve(&mut self) -> bool {
        let sizing = self.app.sizing_view();
        let mut changed = false;
        let requests: Vec<cellix_agent::Request> = match &self.server {
            Some(server) => server.requests.try_iter().collect(),
            None => Vec::new(),
        };
        for request in requests {
            self.app.with_view(sizing, |app| app.serve(request));
            changed = true;
        }
        changed |= self.app.with_view(sizing, App::poll);
        let (printed, behind) = self.app.take_printed();
        self.behind |= behind;
        changed || printed
    }

    /// Where a quit asked in a client has got to: stopped, the server ends with its sessions;
    /// kept running, the clients go and the server stays while anything runs.
    fn settle_quit(&mut self, now: Instant) {
        let held = (self.quitting.as_ref()).filter(|quit| quit.held);
        if let Some((stop, asker)) = held.map(|quit| (quit.stop, quit.asker)) {
            // Its window gone, or going with what it sent not yet read, it's taken back.
            let gone = asker.is_none_or(|number| self.asker(number).is_none());
            if gone {
                self.app.retire_quit();
            }
            if !self.app.holds_quit(stop) {
                self.quit_over();
            } else if self.quit_ready(now) {
                // Inside that one look: the broker may settle the last launch between two.
                if self.app.asking() {
                    self.quit_gives_way(asker);
                } else {
                    self.quit_goes_on(stop);
                }
            }
        }
        let asking = self.app.asking();
        match self.app.take_quit() {
            Some(false) if self.quit_waits(now) => {}
            // Stopped, it ends once what it holds is on disk; until then the windows keep their
            // question, and the stop is asked again (Codex's third look at #107, 1).
            // The workspace is put on disk first, then what runs is looked at once more, and
            // only then is it stopped, once: what came since the quit was asked, such as an
            // agent the route joined, isn't stopped for it. A quit that can't be kept, or no
            // longer holds, is let go, stopping nothing, and isn't tried again unasked
            // (Codex's fourth look at #107, 3).
            Some(false) => {
                let kept = self.app.finish_said().is_ok();
                let mut asked: Vec<ViewId> = Vec::new();
                let pending = (self.clients.iter())
                    .filter(|client| client.quit == QuitResult::Pending)
                    .map(|client| client.view);
                let by = (self.app.take_stop_by().into_iter()).chain(self.app.quit_by());
                for view in by.chain(pending) {
                    if !asked.contains(&view) {
                        asked.push(view);
                    }
                }
                let quit = self.decide_quit(kept, asked.first().copied());
                let (kept, stopped, still, unread) = quit;
                self.quit_over();
                let kept = if stopped {
                    self.app.stop_for_quit();
                    kept
                } else {
                    self.app.quit_let_go() && kept
                };
                // Let go, it's said, and each window that asked is told why: a Desktop's
                // dialog comes back with it, a terminal asks again.
                for view in asked.into_iter().filter(|_| !stopped) {
                    self.app.with_view(view, |app| {
                        if kept {
                            app.stop_let_go(unread.as_deref().unwrap_or(still.why()));
                        } else if app.view.desktop {
                            // A terminal says why its files weren't kept as it always has.
                            app.stop_let_go(
                                "What it leaves couldn't be put on disk, so nothing was stopped",
                            );
                        }
                    });
                }
                for client in &mut self.clients {
                    client.quit = if stopped {
                        QuitResult::Stopped
                    } else {
                        QuitResult::Cancelled
                    };
                }
                self.summarize(now);
                if stopped {
                    self.end(ByeReason::Stopped);
                }
            }
            // Kept running, the windows go once what they leave is on disk.
            Some(true) => {
                self.quit_over();
                let kept = self.app.finish_said();
                let quit =
                    match kept.and_then(|()| self.app.throw_discarded_said(&|| true).map(|_| ())) {
                        Ok(()) => QuitResult::Kept,
                        Err(_) => {
                            self.app.quit_let_go();
                            QuitResult::Cancelled
                        }
                    };
                for client in &mut self.clients {
                    client.quit = quit;
                }
                self.app.cancel_desktop_quit();
                self.app.take_stop_by();
            }
            // It waits for what was just started: Pending all along.
            None if self.quitting.as_ref().is_some_and(|quit| quit.held) => {}
            None => {
                for client in &mut self.clients {
                    if client.quit == QuitResult::Pending && !asking {
                        client.quit = QuitResult::Cancelled;
                        self.app.cancel_desktop_quit();
                        self.app.take_stop_by();
                    }
                }
            }
        }
    }

    /// Hands each client what goes back to it: a copy, kitty's packets, the pointer's shape,
    /// a display setting chosen; and what the workspace asks of a client's workspaces, to the
    /// client that acted last.
    fn relay(&mut self) {
        let sizing = self.app.sizing_view();
        let ask = self.app.take_workspace_ask();
        let views: Vec<ViewId> = self.clients.iter().map(|client| client.view).collect();
        let outs: Vec<Outgoing> = (views.into_iter())
            .map(|view| self.app.take_outgoing(view))
            .collect();
        let none = cellix_wire::DisplayChange::default();
        let root = self.root.clone();
        for (client, out) in self.clients.iter_mut().zip(outs) {
            if out.detach {
                client.quit = QuitResult::Kept;
            }
            if let Some(task) = out.browser_action
                && client.caps.browser
            {
                client.send(&ServerMsg::BrowserAction(task));
            }
            // Only a client of 1.24 or later reports forwards, so only it can stop one.
            if let Some(port) = out.stop_forward
                && client.minor >= cellix_wire::FORWARDS_SINCE
            {
                client.send(&ServerMsg::StopForward(port));
            }
            if let Some((action, path)) = out.file_offer
                && client.minor >= cellix_wire::files::SINCE
            {
                let reply = if client.link_remote {
                    client.files.offer(&root, action, path, None)
                } else {
                    // Its computer is this one: it opens the path itself.
                    cellix_wire::files::Reply::Open {
                        action,
                        target: path.display().to_string(),
                    }
                };
                client.send(&ServerMsg::Files(reply));
            }
            if let Some((url, driver)) = out.page_request
                && client.caps.browser
            {
                client.send(&ServerMsg::Browser { url, driver });
            }
            if let Some(text) = out.clipboard {
                client.send(&ServerMsg::Clipboard(text));
            }
            // The terminal can reply as soon as the first packet is
            // flushed. The view's transfer state must precede that packet
            // even while its next frame waits for an acknowledgement.
            if client.kind == ClientKind::Terminal
                && client.facts.as_ref().is_some_and(|facts| facts.transfer) != out.transfer
            {
                let mut facts = client.facts.clone().unwrap_or_default();
                facts.transfer = out.transfer;
                client.send(&ServerMsg::View(facts.clone()));
                client.facts = Some(facts);
            }
            for (number, paths, warning) in out.stored {
                client.send(&ServerMsg::StoredPaste {
                    number,
                    paths,
                    warning,
                });
            }
            for packet in out.terminal {
                if packet == cellix_term::clipboard::read_request(".", None)
                    && client.caps.clipboard_read
                {
                    client.reads = client.reads.wrapping_add(1).max(1);
                    client.send(&ServerMsg::ReadClipboard { id: client.reads });
                } else if client.kind == ClientKind::Terminal {
                    client.send(&ServerMsg::Transfer(packet));
                }
            }
            if client.pointer != Some(out.pointer) {
                client.pointer = Some(out.pointer);
                client.send(&ServerMsg::Pointer(out.pointer));
            }
            if out.display != none {
                client.send(&ServerMsg::Display(out.display));
            }
            if client.view == sizing
                && let Some(ask) = ask.clone()
            {
                client.send(&ServerMsg::Workspace(ask));
            }
        }
    }

    /// Deliver once to the last window to act. A newly attached but idle
    /// window is a fallback. Only the chosen client's focus and local
    /// preference matter, including when another machine is left unlocked.
    fn notify(&mut self) {
        let fresh = self.app.inbox.take_fresh();
        if fresh.is_empty() {
            return;
        }
        let title = self
            .root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        for item in fresh {
            let msg = ServerMsg::Notify {
                title: title.clone(),
                body: item.title.clone(),
                kind: if item.kind.needs_you() {
                    NotifyKind::NeedsYou
                } else {
                    NotifyKind::News
                },
            };
            while let Some(client) = self
                .clients
                .iter_mut()
                .filter(|c| !c.disconnected && !c.failed() && !c.conn.closed())
                .max_by_key(|c| c.last_input)
            {
                if client.focused {
                    break;
                }
                client.send(&msg);
                // One it may not have had yet is told to nobody else, unless it surely never
                // goes: being slow never makes another window the last to act (#105, #411).
                let receipt = client.conn.receipt();
                receipt.watch();
                let went = receipt.went();
                if went == cellix_wire::Went::Waiting {
                    self.app.inbox.sent(item.clone(), receipt);
                }
                if went != cellix_wire::Went::Failed {
                    // Terminal windows consume Notify. Desktop (including
                    // the embedded PTY) coalesces the matching inbox rows.
                    // As the summary names it, with its request (0.39.2).
                    let key = self.app.listed_key(&item.key);
                    if !client.announce.contains(&key) {
                        if client.announce.len() >= 100 {
                            client.announce.remove(0);
                        }
                        client.announce.push(key);
                    }
                    break;
                }
            }
        }
    }

    /// Stops the language servers once no client has been attached for a while: a server
    /// holding agents with no window needn't hold rust-analyzer as well.
    fn rest(&mut self, now: Instant) {
        let alone = self
            .alone_since
            .is_some_and(|since| now.saturating_duration_since(since) >= REST_AFTER);
        if alone && !self.resting {
            self.resting = true;
            self.app.rest_language_servers();
        }
    }

    /// Draws for one client and sends the change, if it's due and the client can take it.
    /// Gives when it's due next, if it waits on the pace.
    fn draw_for(&mut self, index: usize, now: Instant) -> Option<Instant> {
        let client = &mut self.clients[index];
        if let Some(link) = client.state.as_mut() {
            // It may go on asking while it reads nothing: past what's kept for it, it's let go.
            let waits = link.waits_once() + self.app.program_copies_waiting(client.view);
            if client.conn.over(waits) {
                client.disconnected = true;
                return None;
            }
        }
        // It may have read since: then the next turn is now, its summary first.
        if client.passed_over {
            return (!client.conn.behind()).then_some(now);
        }
        // Behind, nothing is begun for it: it stays stale, and is drawn for as things are once
        // it has read what waits, which wakes the loop.
        if client.conn.behind() {
            return None;
        }
        if self.clients[index].state.is_some() {
            self.state_for(index);
            return None;
        }
        let client = &self.clients[index];
        if client.stale && client.in_flight() >= IN_FLIGHT {
            crate::input_trace::note(|| {
                format!(
                    "server waits: {} frames unacked, acked {}",
                    client.in_flight(),
                    client.acked
                )
            });
        }
        if !client.stale || client.in_flight() >= IN_FLIGHT {
            return None;
        }
        if !client.echo
            && let Some(last) = client.last_frame
            && now < last + FRAME_GAP
        {
            return Some(last + FRAME_GAP);
        }
        let view = client.view;
        let mut next = Grid::new(1, 1, cellix_render::Style::default());
        self.app.draw_view(view, &mut next);
        self.grid_draws += 1;
        let draw = self.app.with_view(view, |app| app.draw_number());
        if !client.caps.regions {
            next.clear_regions();
        }
        let scroll = self
            .app
            .with_view(view, App::take_scroll)
            .map(|(area, rows)| cellix_wire::ScrollHint { area, rows });
        self.drawn_mark = Some(self.app.tick_mark());
        let client = &mut self.clients[index];
        client.stale = false;
        client.echo = false;
        let facts = self.app.with_view(view, |app| app.view_facts());
        if client.facts.as_ref() != Some(&facts) {
            client.send(&ServerMsg::View(facts.clone()));
            client.facts = Some(facts);
        }
        let drawn = self.app.question_drawn(view);
        let client = &mut self.clients[index];
        if drawn.is_some() && drawn != client.question_sent {
            // A question new to this window gets a frame of its own, though no pixel differs
            // from the last question's (Codex's batch 8 review, 1).
            client.sender.restart();
        }
        if self.app.with_view(view, |app| app.wants_frame()) {
            client.sender.restart();
        }
        let mut made = client.sender.frame_owned(next, scroll, &mut client.sent);
        if let Some(id) = drawn
            && made.is_some()
        {
            // The earliest frame that showed it: the window has it once it acknowledges that.
            if client.showing.is_none_or(|(_, showing)| showing != id) {
                client.showing = Some((client.sender.seq(), id));
            }
            client.question_sent = Some(id);
        }
        if drawn.is_some() {
            self.question_acked(index);
        }
        let carried = self.app.dialog_drawn(view);
        // The frame names the dialog placement it draws, for a window that times it.
        if let (Some((frame, _)), Some((_, _, placement))) = (&mut made, carried)
            && self.clients[index].caps.acks_shown
        {
            frame.dialog = Some(placement);
        }
        if carried.is_none() && made.is_some() {
            // A frame without the dialog, as under a layer, hides what the window showed of
            // it: only a frame with it shows it again, and an acknowledgement of this one
            // shows none before it (Codex's recheck of ad643bff, 3).
            self.clients[index].dialogs.clear();
            self.app.with_view(view, App::forget_dialog_layouts);
        }
        if let Some((question, number, _)) = carried {
            let client = &mut self.clients[index];
            if made.is_some() {
                // The frame just made carries it.
                client.dialogs.push((client.sender.seq(), number));
                client.dialog_question = Some(question);
            } else if client.dialog_question != Some(question) {
                // A new question in the pixels already sent: no frame carries it, so a whole
                // one goes, and it's shown once that's acknowledged.
                // It answers what changed the question, so it goes at once.
                client.sender.restart();
                client.stale = true;
                client.echo = true;
            }
            self.dialog_acked(index);
        }
        let framed = made.is_some();
        self.app.with_view(view, |app| app.draw_made(draw, framed));
        let client = &mut self.clients[index];
        let (frame, heads) = made?;
        client.draws.push((client.sender.seq(), draw));
        // The first frame made since it was seen again: its acknowledgement shows it so.
        if client.fresh == Some(None) {
            client.fresh = Some(Some(client.sender.seq()));
        }
        if client.draws.len() > 16 {
            client.draws.remove(0);
        }
        let forget = client.sent.take_forget();
        let mut sent = true;
        if !forget.is_empty() {
            sent &= client.send(&ServerMsg::ForgetBitmaps(forget));
        }
        for mut head in heads {
            head.for_minor(client.minor);
            sent &= client.send(&ServerMsg::Bitmap(head));
        }
        crate::input_trace::note(|| {
            let (cols, rows) = frame.size;
            format!(
                "server sends frame {} on {} at {cols}x{rows}",
                frame.seq, frame.base
            )
        });
        sent &= client.send(&ServerMsg::Frame(frame));
        if sent {
            client.last_frame = Some(now);
        }
        None
    }

    /// Window `index` can't be seen, or is seen again (#185). Covered, no row's time runs from
    /// now, with or without a frame. Seen again, a whole frame goes, though its pixels be those
    /// it had, and its time starts once that's acknowledged: one acknowledged on its way from
    /// under the cover credits nothing (codex-106).
    fn set_covered(&mut self, index: usize, covered: bool) {
        let client = &mut self.clients[index];
        if client.covered == covered {
            return;
        }
        client.covered = covered;
        let view = client.view;
        if covered {
            client.fresh = None;
            // What it had of a dialog goes with it, as after a resize, and what it stamped: an
            // answer waits for the dialog shown again, from a window that doesn't stamp its
            // inputs too (codex-106 5).
            client.dialogs.clear();
            client.dialog_question = None;
            client.seen = None;
            self.app.with_view(view, |app| {
                app.rows_unseen();
                app.forget_dialog_layouts();
            });
        } else if client.state.is_some() {
            // A state window never acknowledges a server frame. Its
            // Covered(false) follows its own presentation. Restart the
            // server's lower bound on permission timing at that point.
            self.app.with_view(view, App::rows_seen_again);
        } else {
            client.fresh = Some(None);
            client.sender.restart();
            client.stale = true;
            client.echo = true;
        }
    }

    /// Tells the workspace a frame window has seen the question a frame showed it, once the
    /// window has acknowledged that frame.
    fn question_acked(&mut self, index: usize) {
        let client = &mut self.clients[index];
        // Not seen while it's covered: the frame that shows it again does (#185).
        if client.unseen() {
            return;
        }
        let Some((seq, id)) = client.showing else {
            return;
        };
        if client.shown >= seq {
            client.showing = None;
            self.app.question_shown(client.view, id);
        }
    }

    /// Tells the workspace which draw a frame window shows: the last whose frame it has
    /// acknowledged, so a press on a row goes by what the person saw (`crate::rows_shown`).
    fn draw_acked(&mut self, index: usize) {
        let client = &mut self.clients[index];
        let shown = client.shown;
        let Some(at) = client.draws.iter().rposition(|(seq, _)| *seq <= shown) else {
            return;
        };
        let (_, number) = client.draws[at];
        client.draws.drain(..=at);
        let view = client.view;
        self.app.draw_shown(view, number);
        // Presenting the final row of a hunk can light its Keep button.
        client.stale |= self.app.with_view(view, |app| app.wants_frame());
    }

    /// Tells the workspace which dialog layout a frame window shows: the last drawn with a
    /// frame it has acknowledged. Until then its keys and presses answer nothing (Codex's
    /// recheck of b57541d0, 2).
    fn dialog_acked(&mut self, index: usize) {
        let client = &mut self.clients[index];
        let shown = client.shown;
        let Some(at) = client.dialogs.iter().rposition(|(seq, _)| *seq <= shown) else {
            return;
        };
        // Not shown while it's covered, its newest kept for the frame that shows it again
        // (#185).
        if client.unseen() {
            client.dialogs.drain(..at);
            return;
        }
        let (_, number) = client.dialogs[at];
        client.dialogs.drain(..=at);
        let view = client.view;
        self.app.dialog_shown(view, number);
    }

    /// Numbers the lines of the programs state clients watch, and only those (1.30).
    fn count_watched(&mut self) {
        let watched: std::collections::HashSet<_> = (self.clients.iter())
            .filter_map(|c| c.state.as_ref())
            .flat_map(|link| link.programs.watching())
            .collect();
        self.app.state_count(&watched);
        let pages = (self.clients.iter())
            .filter_map(|c| c.state.as_ref())
            .flat_map(|link| link.watching())
            .collect();
        self.app.state_proofread(pages);
    }

    /// Starts listing again the folders state clients watch, and looks at the workspace's
    /// question. Says whether that changed, or an agent's finished turn was seen.
    fn look_for_state(&mut self, now: Instant) -> bool {
        self.count_watched();
        let shown = (self.clients.iter())
            .filter_map(|c| c.state.as_ref())
            .flat_map(|link| link.programs.watching())
            .collect();
        let seen = self.app.state_saw(&shown);
        let watched: std::collections::HashSet<_> = (self.clients.iter())
            .filter_map(|c| c.state.as_ref())
            .flat_map(|link| link.tree.watching())
            .collect();
        self.shared.folders.look(&self.app, &watched, now);
        self.shared.asking.moved(&self.app) | seen
    }

    /// Sends a state client what changed in what it watches, as soon as it has room.
    fn state_for(&mut self, index: usize) {
        let Core {
            app,
            clients,
            shared,
            ..
        } = self;
        let client = &mut clients[index];
        if !client.stale {
            return;
        }
        let view = client.view;
        let Some(link) = client.state.as_mut() else {
            return;
        };
        // What comes late, as a language server's answer, goes by what the window shows too.
        let was = app.stand_for(view, Some(link.behalf()));
        let (out, owed) = app.with_view(view, |app| {
            for (id, text) in app.take_program_copies(view) {
                link.programs
                    .pending
                    .push(cellix_wire::state::Change::Copy { id, text });
            }
            link.follow(app);
            link.due(app, shared)
        });
        app.stand_for(view, was);
        client.stale = owed;
        for msg in &out {
            if !client.send(msg) {
                break;
            }
            if matches!(msg, ServerMsg::Snapshot(_) | ServerMsg::Delta(_))
                && let Some(link) = client.state.as_mut()
            {
                link.named(&client.conn.receipt(), || app.state_clock());
            }
        }
    }

    /// Pace ordinary changes, but send a transition into or out of NeedsYou
    /// before the frame that shows it. Otherwise a permission can be on the
    /// Agents list while its workspace tile still says Working.
    fn summarize(&mut self, now: Instant) -> Option<Instant> {
        let mut next = None;
        let mut needs_you = None;
        for client in &mut self.clients {
            client.passed_over = client.conn.behind();
            if client.passed_over {
                continue;
            }
            if let Some(at) = client.summary_at
                && now < at + SUMMARY_GAP
                && let Some(previous) = &client.summary
                && previous.quit.result == client.quit
                && (!client.stale
                    || (previous.tile == cellix_wire::TileState::NeedsYou)
                        == *needs_you.get_or_insert_with(|| self.app.needing_you() > 0))
            {
                let due = at + SUMMARY_GAP;
                next = Some(next.map_or(due, |previous: Instant| previous.min(due)));
                continue;
            }
            // The clients age items themselves. Compare at the previous send time,
            // then report the current ages only if something actually changed.
            let minor = client.minor;
            let answers = client.answers_from_list();
            // Desktop's window closed Compass itself: asked for again since, the page is news,
            // though the last summary said it was open too.
            let closed = client.kind == ClientKind::Desktop
                && (client.state.as_ref()).is_some_and(state::Link::closed_compass);
            let update = self.app.with_view(client.view, |app| {
                if let Some(at) = client.summary_at
                    && !closed
                {
                    let mut previous = app.summary_at(at);
                    for_peer(&mut previous, minor);
                    for_answers(&mut previous, answers);
                    previous.quit.result = client.quit;
                    if client.announce.is_empty() && client.summary.as_ref() == Some(&previous) {
                        return None;
                    }
                }
                let mut own = app.summary_at(now);
                for_peer(&mut own, minor);
                for_answers(&mut own, answers);
                own.quit.result = client.quit;
                Some(own)
            });
            if let Some(mut summary) = update {
                let again = closed && summary.compass;
                if client.kind == ClientKind::Desktop
                    && let Some(link) = &mut client.state
                {
                    if again {
                        link.told_compass(false);
                    }
                    client.stale |= link.told_compass(summary.compass);
                }
                if again {
                    // Told first that it went, as the window opens it only by a change.
                    let mut went = summary.clone();
                    went.compass = false;
                    went.announce = Some(Vec::new());
                    client.send(&ServerMsg::Summary(went));
                }
                // Delivery is an effect, excluded from snapshot equality so
                // consuming it never schedules another wake or summary.
                client.summary = Some(summary.clone());
                summary.announce = Some(std::mem::take(&mut client.announce));
                client.send(&ServerMsg::Summary(summary));
                client.summary_at = Some(now);
            }
        }
        next
    }
}

/// A summary as a peer of `minor` reads it: before 1.21 an agent's question is sent as a
/// request for leave, which such a peer raises as needing you (#127).
/// A request's words and offers go only to a window that answers from its list itself
/// (`Caps::list_answers`, #172): any other is drawn Go to Tab.
fn for_answers(summary: &mut cellix_wire::Summary, answers: bool) {
    if answers {
        return;
    }
    for item in &mut summary.inbox {
        item.words.clear();
        item.allow_once = false;
        item.reject_once = false;
    }
}

fn for_peer(summary: &mut Summary, minor: u16) {
    for item in &mut summary.inbox {
        item.kind = item.kind.for_minor(minor);
    }
    // Its dialog says Stop ends each of these, and knows no others: which it may not reach is said
    // with the name (codex-review on #347's gate).
    if minor < cellix_wire::MAY_RUN_ON_SINCE {
        let quit = &mut summary.quit;
        for left in std::mem::take(&mut quit.may_run_on) {
            if let Some(end) = quit.ends.iter_mut().rfind(|end| **end == left.name) {
                let how = if left.starting {
                    "still starting"
                } else {
                    "not answering"
                };
                *end = format!("{} ({how}, may run on)", left.name);
            }
        }
    }
    // The line over an ended lead's helpers would be one more agent there: they stand on their
    // own, as they did (#250).
    if minor < cellix_wire::LEADS_SINCE {
        let lines: Vec<String> = (summary.agents.iter())
            .filter(|row| row.heading)
            .map(|row| row.session.clone())
            .collect();
        summary.agents.retain(|row| !row.heading);
        for row in &mut summary.agents {
            row.parent = row.parent.take().filter(|over| !lines.contains(over));
        }
    }
}

/// Whether a client may attach, by its `Hello`: the same major, and this server if it asked
/// for one by its identity.
pub(crate) fn answer(hello: &Hello, runtime: &str) -> Result<Welcome, Refused> {
    let major = major();
    let refuse = |reason| Refused {
        reason,
        major,
        minor: cellix_wire::MINOR,
        version: version(),
    };
    if hello.major < major {
        return Err(refuse(RefuseReason::TooOld));
    }
    if hello.major > major {
        return Err(refuse(RefuseReason::TooNew));
    }
    if hello
        .runtime
        .as_deref()
        .is_some_and(|asked| asked != runtime)
    {
        return Err(refuse(RefuseReason::WrongRuntime));
    }
    Ok(Welcome {
        major,
        minor: cellix_wire::MINOR,
        version: version(),
        runtime: runtime.to_string(),
        view: 0,
        folder: String::new(),
    })
}

/// One frame read whole, as it came: its kind, its length and its payload.
pub(crate) fn read_raw(r: &mut impl io::Read) -> io::Result<Option<Vec<u8>>> {
    let mut head = [0u8; 5];
    let mut got = 0;
    while got < head.len() {
        match r.read(&mut head[got..]) {
            Ok(0) if got == 0 => return Ok(None),
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    let length = u32::from_be_bytes([head[1], head[2], head[3], head[4]]);
    if length > cellix_wire::MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not the server's protocol",
        ));
    }
    let mut frame = head.to_vec();
    frame.resize(5 + length as usize, 0);
    r.read_exact(&mut frame[5..])?;
    Ok(Some(frame))
}

fn paste_into(app: &mut App, paste: Paste) {
    if app.page_keeps_paste() {
        return;
    }
    match paste {
        Paste::Text(text) => app.handle(Event::Paste(text)),
        Paste::Picture(picture) => app.paste_picture(&picture.bytes, &picture.mime),
        Paste::Files(files) => app.paste_files(files),
        Paste::Paths(paths) => app.paste_copied_files(paths),
    }
}

/// The file a client names, and the line after it, as a shell prints one: `src/a.rs:12` or
/// `src/a.rs:12:5`, from the workspace's folder, or `~/` from home. A file whose own name
/// ends that way is that file.
fn named_file(root: &Path, named: &str) -> (PathBuf, Option<usize>) {
    let at = |name: &str| match name.strip_prefix("~/").zip(std::env::var_os("HOME")) {
        Some((rest, home)) => PathBuf::from(home).join(rest),
        None => root.join(name),
    };
    if at(named).exists() {
        return (at(named), None);
    }
    let mut name = named;
    let mut line = None;
    for _ in 0..2 {
        match name.rsplit_once(':') {
            Some((head, tail)) if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) => {
                line = tail.parse().ok();
                name = head;
            }
            _ => break,
        }
    }
    (at(name), line)
}

#[cfg(test)]
mod state_agents_tests;
#[cfg(test)]
mod state_ask_tests;
#[cfg(test)]
mod state_branches_tests;
#[cfg(test)]
mod state_build_tests;
#[cfg(test)]
mod state_comments_tests;
#[cfg(test)]
mod state_compass_tests;
#[cfg(test)]
mod state_consent_tests;
#[cfg(test)]
mod state_context_tests;
#[cfg(test)]
mod state_explorer_menu_tests;
#[cfg(test)]
mod state_explorer_tests;
#[cfg(test)]
mod state_folds_tests;
#[cfg(test)]
mod state_git_tests;
#[cfg(test)]
pub(crate) mod state_harness;
#[cfg(test)]
mod state_hidden_tests;
#[cfg(test)]
mod state_language_tests;
#[cfg(test)]
mod state_machine_tests;
#[cfg(test)]
mod state_map_tests;
#[cfg(test)]
mod state_names_tests;
#[cfg(test)]
mod state_offer_tests;
#[cfg(test)]
mod state_outline_tests;
#[cfg(test)]
mod state_output_tests;
#[cfg(test)]
mod state_page_tests;
#[cfg(test)]
mod state_palette_tests;
#[cfg(test)]
mod state_paper_tests;
#[cfg(test)]
mod state_plan_tests;
#[cfg(test)]
mod state_ports_tests;
#[cfg(test)]
mod state_problems_tests;
#[cfg(test)]
mod state_program_find_tests;
#[cfg(test)]
mod state_program_tests;
#[cfg(test)]
mod state_question_tests;
#[cfg(test)]
mod state_review_list_tests;
#[cfg(test)]
mod state_review_tests;
#[cfg(test)]
mod state_said_tests;
#[cfg(test)]
mod state_settings_tests;
#[cfg(test)]
mod state_setup_tests;
#[cfg(test)]
mod state_source_tests;
#[cfg(test)]
mod state_stacked_tests;
#[cfg(test)]
mod state_start_tests;
#[cfg(test)]
mod state_tab_menu_tests;
#[cfg(test)]
mod state_tab_move_tests;
#[cfg(test)]
mod state_tabs_tests;
#[cfg(test)]
mod state_task_page_tests;
#[cfg(test)]
mod state_task_tests;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
mod state_timeline_tests;
#[cfg(test)]
mod state_todo_tests;
#[cfg(test)]
mod state_tree_tests;
#[cfg(test)]
mod state_turns_tests;
#[cfg(test)]
mod state_vim_tests;
#[cfg(test)]
mod state_worktree_tests;
#[cfg(test)]
mod state_wrap_tests;
#[cfg(test)]
mod state_zoom_tests;
#[cfg(test)]
mod tests;
