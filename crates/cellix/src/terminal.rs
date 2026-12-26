use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
#[cfg(unix)]
use std::sync::atomic::AtomicU8;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use base64::Engine;
use cellix_input::{Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::{CellMeasure, FontMeasure, Grid, Measure, SoftwareRasterizer};
use cellix_term::{
    Backend, Bleed, CellBackend, DEFAULT_QUOTA, PixelBackend, Placement, Smooth, Tier, TileFiles,
    detect, select_tier,
};
use crossterm::event::{
    self as ct, DisableBracketedPaste, DisableFocusChange, DisableMouseCapture,
    EnableBracketedPaste, EnableFocusChange, EnableMouseCapture, KeyCode, KeyEventKind,
    KeyModifiers, MouseButton, MouseEventKind,
};
#[cfg(not(windows))]
use crossterm::event::{
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::style::Print;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode, size,
    window_size,
};

use crate::App;
use crate::client::Space;
use crate::prof::{Cause, Causes, Phase};
use crate::workspaces::{Workspace, Workspaces};

/// Set when the terminal hangs up or Cellix is asked to stop. Left to their default, those
/// signals end the process on the spot and leave the workspace socket behind.
static STOPPED: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
extern "C" fn stop(_: libc::c_int) {
    STOPPED.store(true, Ordering::Relaxed);
}

/// How often the watch looks at whether the terminal is still there.
#[cfg(unix)]
const TERMINAL_LOOK: Duration = Duration::from_secs(1);

/// Whether the terminal Cellix reads has gone: closed at its other end, or taken away. It
/// still answers as a terminal then, so it's asked the way a reader finds out, without
/// reading anything.
#[cfg(unix)]
fn terminal_gone() -> bool {
    let mut input = libc::pollfd {
        fd: libc::STDIN_FILENO,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one descriptor, in a struct that outlives the call, and no waiting.
    let found = unsafe { libc::poll(&mut input, 1, 0) };
    found > 0 && input.revents & (libc::POLLHUP | libc::POLLNVAL | libc::POLLERR) != 0
}

/// How long crossterm is given to look at what's come, where the loop means "now". Zero was
/// never looked with on Linux: crossterm's /dev/tty source (`use-dev-tty`, Linux only) loops
/// while time is left, so given none it read nothing from the terminal and handed over none
/// of what it had already read. Waking on a terminal that had a key, the loop asked it,
/// heard nothing, and went round again for ever: no key reached Cellix, and 28 of the PTY
/// tests failed on CI's Linux. The look after a frame is written went by zero till 0.41.2: a key
/// that came during the write wasn't found, and the new frame was acknowledged before it, so a
/// press on what was there answered what had come (codex-review on ada17e45f, 6). No look for
/// input goes by zero. Elsewhere it's a tenth of a millisecond more to wait at most.
const LOOK: Duration = Duration::from_micros(100);

/// Waits so long for input, or looks for it where that's no time at all (`LOOK`).
fn look(wait: Duration) -> io::Result<bool> {
    ct::poll(wait.max(LOOK))
}

/// Waits up to `wait` for a key, or, where `woken`, for a session on screen to print
/// (`wake.rs`). Says whether input is waiting. crossterm keeps what it has read and not yet
/// handed over, so it's asked first; then the terminal and the pipe are waited on together.
fn wait_for_input(wait: Duration, woken: bool) -> io::Result<bool> {
    #[cfg(unix)]
    if woken {
        if ct::poll(LOOK)? {
            return Ok(true);
        }
        note_begun();
        // That look may have read an Esc alone, which goes as a key when its time is up.
        let wait = ct::lone_esc().map_or(wait, |until| {
            wait.min(until.saturating_duration_since(Instant::now()))
        });
        let woke = crate::wake::wait(libc::STDIN_FILENO, wait)?;
        return if woke.input {
            let got = ct::poll(LOOK)?;
            if !got {
                crate::input_trace::note(|| {
                    "window: the terminal's input woke the wait, crossterm read nothing".into()
                });
            }
            Ok(got)
        } else {
            Ok(false)
        };
    }
    #[cfg(not(unix))]
    let _ = woken;
    // Something due already leaves no time to wait, and still a look to take.
    look(wait)
}

/// Notes, before a wait, how much of an input has been read whose rest hasn't come: where a read
/// was cut, and never what's in it.
fn note_begun() {
    if crate::input_trace::on() && ct::begun() > 0 {
        crate::input_trace::note(|| format!("window waits {} bytes into an input", ct::begun()));
    }
}

/// How long the rest of an input that has begun is waited for: past any link's cut between two
/// packets, and short enough that a window whose rest never comes goes on.
const UNFINISHED_FOR: Duration = Duration::from_secs(1);

/// How much longer to wait for the rest of a key or a press whose first bytes have been read.
/// It was made under the screen before the one just written, so that one isn't acknowledged
/// before it; a look finds nothing of it (codex-review on 33769ec8a, 2). Once the time is up a
/// press is dropped as it ends, by the parser that has its start: nobody can say what it was for.
fn unfinished() -> Option<Duration> {
    let left = UNFINISHED_FOR.saturating_sub(ct::partial()?.elapsed());
    if left.is_zero() {
        ct::expire_partial();
        crate::input_trace::note(|| {
            "window gives up on an input whose end hasn't come: a press is dropped".into()
        });
        return None;
    }
    Some(left)
}

/// Attaches this window to the folder's broker, started if none runs, which holds the folder's
/// socket apart from this terminal, so agents keep reaching Cellix, and each other, after the
/// connection drops. Gives the server and whether another window was in front until now, or
/// None to hold the socket here as before brokers: for an editor for another program, on a
/// folder a Cellix from before brokers has open, or where no broker could be reached.
#[cfg(unix)]
fn attach_broker(
    root: &Path,
    app: &App,
    wait: bool,
) -> Option<(Option<cellix_agent::Server>, bool)> {
    if wait || !crate::broker::wanted() {
        return None;
    }
    let launch = || crate::broker::launch(root);
    let modes = (false, app.agents_may_start(), false);
    let (server, took) = cellix_agent::attach(root, app.comments.clone(), modes, launch).ok()?;
    Some((Some(server), took))
}

#[cfg(not(unix))]
fn attach_broker(
    _root: &Path,
    _app: &App,
    _wait: bool,
) -> Option<(Option<cellix_agent::Server>, bool)> {
    None
}

/// Hangs up and stops end the loop, so they leave the way Quit does.
///
/// A stop that lands while crossterm waits for input is retried inside crossterm, and if the
/// terminal then closes, crossterm reads its end over and over and never returns, so the loop
/// never sees the stop. A watch outside the loop ends Cellix after a moment in that case,
/// clearing `left` (the socket and the like) as the loop would have.
///
/// A terminal can also go with no hang-up reaching Cellix at all, when Cellix isn't in the
/// terminal's own session. Its input then reads as ended for ever and crossterm reads that for
/// ever: one Cellix was found a week later, still using a whole core. So the watch also looks
/// at whether the terminal is still there, and counts its going as a stop.
#[cfg(unix)]
fn catch_stops(left: Left) {
    use std::io::IsTerminal;
    for signal in [libc::SIGHUP, libc::SIGTERM] {
        // SAFETY: the handler only stores to an atomic, which is safe in a signal handler.
        unsafe {
            libc::signal(signal, stop as *const () as libc::sighandler_t);
        }
    }
    // Started on a terminal, so one that's gone can be told from one that never was.
    let on_terminal = io::stdin().is_terminal();
    std::thread::spawn(move || {
        let mut looked = Instant::now();
        while !STOPPED.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(100));
            if on_terminal && looked.elapsed() >= TERMINAL_LOOK {
                looked = Instant::now();
                if terminal_gone() {
                    STOPPED.store(true, Ordering::Relaxed);
                }
            }
        }
        // The loop sees a stop as soon as it wakes, which this makes it do; leaving normally
        // ends this thread with it.
        crate::wake::poke();
        std::thread::sleep(Duration::from_secs(2));
        // A save under way, or what the loop keeps as it ends, isn't cut short: the watch
        // waits for it, for a few seconds at most, before it touches the terminal or ends
        // Cellix. Which of the two ends Cellix is claimed once, so the loop never begins to
        // keep what the watch then cuts short. Where the loop never sees the stop, the watch
        // claims the end and doesn't wait. Once kept, the loop gives the terminal back
        // itself, so the watch doesn't do it a second time, and it ends Cellix itself, which
        // the watch waits a moment more for.
        let kept = keeping_done(KEEPING);
        if kept {
            let _ = waited(&ENDED, KEEPING);
        } else {
            // In case the terminal is still there after all, it gets itself back.
            let _ = disable_raw_mode();
            let _ = write!(io::stdout(), "\x1b[?1049l\x1b[?25h");
            if cellix_term::cursor_styled() {
                let _ = write!(io::stdout(), "{}", cellix_term::CURSOR_DEFAULT);
            }
            let _ = io::stdout().flush();
        }
        if let Ok(left) = left.lock() {
            for path in &left.paths {
                let _ = std::fs::remove_file(path);
                let _ = std::fs::remove_dir_all(path);
            }
            for socket in &left.sockets {
                socket.remove();
            }
        }
        // And the gits it read with, which no hang-up reaches.
        cellix_review::end_helpers();
        std::process::exit(0);
    });
}

/// Set once each workspace has kept what it must, as Cellix ends: a stop's watch waits for it
/// rather than end Cellix during a save.
#[cfg(unix)]
static KEPT: AtomicBool = AtomicBool::new(false);

/// Who ends Cellix after a stop, claimed once: no one yet, the loop, which keeps each
/// workspace first, or the stop's watch, which doesn't. Two flags left a moment, between the
/// loop seeing the stop and beginning to keep, where the watch ended Cellix during the keeping
/// (claude-desk's review of 45627b4c).
#[cfg(unix)]
static CLAIM: AtomicU8 = AtomicU8::new(UNCLAIMED);
#[cfg(unix)]
const UNCLAIMED: u8 = 0;
#[cfg(unix)]
const LOOP_KEEPS: u8 = 1;
#[cfg(unix)]
const WATCH_ENDS: u8 = 2;

/// Claims the end for the loop, as soon as it has seen the stop or the quit. Whether it's the
/// loop's: not where the stop's watch has claimed it, and is ending Cellix.
#[cfg(unix)]
fn loop_keeps() -> bool {
    match CLAIM.compare_exchange(UNCLAIMED, LOOP_KEEPS, Ordering::SeqCst, Ordering::SeqCst) {
        Ok(_) => true,
        Err(claimed) => claimed == LOOP_KEEPS,
    }
}

/// The stop's watch, its 2 s up: lets a save under way finish, then claims the end, unless
/// the loop has, and then waits for the loop's keeping; `most` at most for each, so a long
/// save leaves the keeping its own time. Whether the loop kept what it must.
#[cfg(unix)]
fn keeping_done(most: Duration) -> bool {
    let wait_while = |busy: &dyn Fn() -> bool| {
        let deadline = Instant::now() + most;
        while busy() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    wait_while(&crate::durable::saving);
    let claimed = CLAIM.compare_exchange(UNCLAIMED, WATCH_ENDS, Ordering::SeqCst, Ordering::SeqCst);
    if claimed.is_ok() {
        // A save the loop begins from here on is written aside and renamed over the last,
        // so one cut short leaves what was kept before it.
        return false;
    }
    wait_while(&|| !KEPT.load(Ordering::SeqCst));
    KEPT.load(Ordering::SeqCst)
}

/// Set once the loop has given the terminal back, as it ends after keeping what it must.
#[cfg(unix)]
static ENDED: AtomicBool = AtomicBool::new(false);

/// How long a stop's watch waits for the loop to keep what it must, and again for it to end.
#[cfg(unix)]
const KEEPING: Duration = Duration::from_secs(3);

/// Whether `flag` was set within `most`, looking every 10 ms.
#[cfg(unix)]
fn waited(flag: &AtomicBool, most: Duration) -> bool {
    let deadline = Instant::now() + most;
    while !flag.load(Ordering::SeqCst) {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

/// Set once Cellix has kept what it must and cleared what it leaves, so a closing console
/// can let Windows end it.
#[cfg(windows)]
static FINISHED: AtomicBool = AtomicBool::new(false);

/// How long a closing console waits for Cellix to finish. Windows ends the process at about
/// five seconds whatever the handler is doing.
#[cfg(windows)]
const CLOSE_GRACE: Duration = Duration::from_millis(4500);

/// Closing the window, logging off or shutting down ends the loop as Quit does, and Windows
/// waits while it finishes, since it ends the process as soon as this returns.
#[cfg(windows)]
unsafe extern "system" fn console_closing(kind: u32) -> windows_sys::core::BOOL {
    use windows_sys::Win32::System::Console::{
        CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT,
    };
    if !matches!(
        kind,
        CTRL_CLOSE_EVENT | CTRL_LOGOFF_EVENT | CTRL_SHUTDOWN_EVENT
    ) {
        return 0;
    }
    STOPPED.store(true, Ordering::Relaxed);
    let started = Instant::now();
    while !FINISHED.load(Ordering::Relaxed) && started.elapsed() < CLOSE_GRACE {
        std::thread::sleep(Duration::from_millis(20));
    }
    1
}

/// Windows has no hang-up signal: a closing console calls a handler instead. The loop finishes
/// as it would on Quit, so unsent comments are kept and the socket and lock files go.
#[cfg(windows)]
fn catch_stops(_left: Left) {
    // SAFETY: the handler only touches atomics and sleeps, which any thread may do.
    unsafe {
        windows_sys::Win32::System::Console::SetConsoleCtrlHandler(Some(console_closing), 1);
    }
}

#[cfg(not(any(unix, windows)))]
fn catch_stops(_left: Left) {}

/// What a stop must clear if the loop can't: each workspace's socket and the like.
type Left = std::sync::Arc<std::sync::Mutex<Leftovers>>;

#[derive(Default)]
struct Leftovers {
    /// Files and folders that are this Cellix's alone.
    paths: Vec<PathBuf>,
    /// The workspaces' sockets, each taken only while it's still this Cellix's: one opened
    /// later on the same folder takes it over.
    sockets: Vec<cellix_agent::Leftover>,
}

/// How each new workspace is made to look, as the terminal said, and kept up as it changes.
struct Look {
    #[cfg(unix)]
    preparing: Option<crate::server::Preparing>,
    measure: Rc<dyn Measure>,
    wheel_lines: isize,
    light: Option<bool>,
    background: Option<(u8, u8, u8)>,
    /// The same as a workspace's server is told it, but for the size each workspace has.
    wire: cellix_wire::Display,
}

/// Where the terminal client's workspaces are held (`CELLIX_SERVER`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    /// Each `App` in this process, as before there was a server.
    Local,
    /// Each by a `server::Core` in this process, through the protocol's encoder and decoder
    /// (`inproc`): what a server elsewhere does, without its socket.
    InProcess,
    /// Each by the folder's server, `cellix serve`, over the folder's socket (`process`).
    Process,
}

impl Held {
    fn chosen() -> Self {
        match std::env::var("CELLIX_SERVER").as_deref() {
            Ok("inproc") => Self::InProcess,
            Ok("local") => Self::Local,
            _ if crate::broker::wanted() => Self::Process,
            _ => Self::Local,
        }
    }
}

/// Makes a folder's workspace: its socket for agents and the IDE, what it left unsaved and
/// running last time, and the terminal's look.
fn start_workspace(
    root: PathBuf,
    size: (u16, u16),
    (look, left): (&mut Look, &Left),
    wait: bool,
) -> Workspace {
    // Held by the folder's server, apart from this window: the window shows its frames, and
    // the server makes the workspace, with what it left unsaid and running, as it starts.
    #[cfg(unix)]
    let mut note = None;
    #[cfg(unix)]
    if Held::chosen() == Held::Process && !wait {
        let mut display = look.wire.clone();
        (display.cols, display.rows) = size;
        match crate::client::Remote::opening(&root, &display, look.preparing.take()) {
            Ok(remote) => {
                return Workspace {
                    space: Space::Remote(Box::new(remote)),
                    server: None,
                };
            }
            Err(e) => {
                note = Some(format!(
                    "Couldn't reach this workspace's server, so this window holds it: {e}"
                ))
            }
        }
    }
    let app = App::new(root, size);
    #[cfg(unix)]
    if let Some(note) = note {
        app.say(note);
    }
    let attached = attach_broker(app.workspace.root(), &app, wait);
    finish_workspace(app, look, left, wait, attached)
}

fn finish_workspace(
    mut app: App,
    look: &Look,
    left: &Left,
    wait: bool,
    attached: Option<(Option<cellix_agent::Server>, bool)>,
) -> Workspace {
    // The loop keeps the caret's blink: the harness's tour holds it still, for pictures that
    // don't change from one take to the next.
    if std::env::var("CELLIX_CURSOR_BLINK").as_deref() != Ok("0") {
        app.keep_blink_time();
    }
    // As an editor for another program, only the file it asked for opens.
    if wait {
        app.edit_for_another();
    } else {
        app.restore_state();
    }
    // The Cellix opened last on a folder serves its agents: it's the one in front of the
    // person, and one opened before may be running out of sight, in tmux or behind an SSH
    // link that dropped, telling agents it opened their file or had no such comment. That one
    // takes the folder back when this closes. As an editor for another program, Cellix is
    // gone in a moment, and leaves the folder's agents where they are. Anything else that
    // stops agents reaching this one is said, not swallowed.
    let root = app.workspace.root().to_path_buf();
    let (server, took) = match attached {
        Some(attached) => attached,
        None => match cellix_agent::start(&root, app.comments.clone()) {
            Ok(server) => (Some(server), false),
            Err(e) if e.kind() == io::ErrorKind::AddrInUse && wait => {
                app.say("Another Cellix has this folder open, so agents reach that one");
                (None, false)
            }
            Err(e) if e.kind() == io::ErrorKind::AddrInUse => {
                match cellix_agent::take_over(&root, app.comments.clone()) {
                    Ok(server) => (Some(server), true),
                    Err(e) => {
                        app.say(format!("Agents can't reach this Cellix: {e}"));
                        (None, false)
                    }
                }
            }
            Err(e) => {
                app.say(format!("Agents can't reach this Cellix: {e}"));
                (None, false)
            }
        },
    };
    // Attached to the folder's broker, its agents' team runs there.
    #[cfg(unix)]
    if let Some(words) = server.as_ref().and_then(cellix_agent::Server::words) {
        app.attach_team(words);
    }
    if took {
        app.say("Another Cellix had this folder open. Its agents reach this one now");
    }
    if server.is_some() {
        app.restore_unsent();
    }
    app.ide = server.as_ref().and_then(|_| {
        // The port noted for this folder is the other Cellix's while it's open.
        if took {
            return cellix_agent::ide::IdeServer::start(&root).ok();
        }
        let kept = crate::hold::folder_of(&root).join("ide.json");
        cellix_agent::ide::IdeServer::start_kept(&root, &kept).ok()
    });
    if let Ok(mut left) = left.lock() {
        left.sockets
            .extend(server.as_ref().map(cellix_agent::Server::leftover));
        left.paths
            .extend(app.ide.as_ref().map(|ide| ide.lock().to_path_buf()));
    }
    // terminal-browser in the side pane asks this window for a pane. As an editor for another
    // program, it's gone in a moment and answers nothing.
    #[cfg(unix)]
    if server.is_some() && !wait {
        let path = crate::browser_socket::path_for(&root);
        if let Err(e) = app.answer_terminal_browser(&path) {
            app.say(format!(
                "terminal-browser can't open pages in the side pane: {e}"
            ));
        }
    }
    app.set_measure(look.measure.clone());
    app.view.wheel_lines = look.wheel_lines;
    app.follow_terminal_theme(look.light);
    app.rejoin_sessions();
    app.match_terminal_background(look.background);
    // Held by a server in this process, the window shows its frames. Desktop's own client
    // and an editor for another program keep their `App` here.
    if Held::chosen() == Held::InProcess && !wait && !app.view.desktop {
        let mut display = look.wire.clone();
        (display.cols, display.rows) = app.size();
        let core = Rc::new(std::cell::RefCell::new(crate::server::Core::new(
            app, server,
        )));
        match crate::client::Remote::in_process(core, &display) {
            Ok(remote) => {
                return Workspace {
                    space: Space::Remote(Box::new(remote)),
                    server: None,
                };
            }
            Err(e) => panic!("the in-process server refused its window: {e}"),
        }
    }
    Workspace {
        space: Space::local(app),
        server,
    }
}

/// How often a scroll moves. Over a network each frame costs a round of placements.
const SCROLL_FRAME: Duration = Duration::from_millis(8);
const REMOTE_SCROLL_FRAME: Duration = Duration::from_millis(33);
/// How quickly a scroll closes on where it's going. It only blends one line into the next: any
/// longer and the page trails the hand, which reads as lag and not as smoothness.
const SCROLL_EASE: Duration = Duration::from_millis(14);
/// The longest to spend on queued input before drawing.
const INPUT_SLICE: Duration = Duration::from_millis(4);
/// How often the page under a scroll is brought up to date while it moves.
const SCROLL_PRESENT: Duration = Duration::from_millis(120);
/// How the wheel's glide moves, if it's on: less often at the far end of SSH, where each step
/// is a round of placements over the link.
fn scrolling(on: bool, remote: bool) -> Option<Smooth> {
    on.then_some(Smooth {
        frame: if remote {
            REMOTE_SCROLL_FRAME
        } else {
            SCROLL_FRAME
        },
        ease: SCROLL_EASE,
    })
}

/// How often the loop looks while something is timed from a moment just past (`App::soon`),
/// or where nothing can wake it (`wake.rs`).
const POLL: Duration = Duration::from_millis(50);
/// What it waits otherwise, where it can be woken: nothing but what's due ends the wait.
const IDLE: Duration = Duration::MAX;
/// How long to wait with a session in the side pane, whose output should feel typed.
const SESSION_POLL: Duration = Duration::from_millis(8);
/// The same once nothing has been typed or printed for a while. A session at its prompt, or
/// an agent thinking, is looked at less often; the first key or line brings the quick wait
/// back.
const SESSION_REST: Duration = Duration::from_millis(40);
/// How long after the last key or output a session still counts as lively.
const LIVELY: Duration = Duration::from_millis(300);

/// How long the loop waits for input before it looks at the sessions again, `quiet` after
/// the last key or change.
fn session_wait(quiet: Duration) -> Duration {
    if quiet < LIVELY {
        SESSION_POLL
    } else {
        SESSION_REST
    }
}

/// How long the loop waits for input: what it waits anyway, as little as a scroll under way
/// asks, and no longer than until the next step of a spinner that's turning, which is the only
/// time one asks anything. Nothing turning, it changes nothing.
fn wait_for(
    rest: Duration,
    glide: Option<Duration>,
    turning: Option<Instant>,
    now: Instant,
) -> Duration {
    let wait = glide.unwrap_or(rest);
    turning.map_or(wait, |at| wait.min(at.saturating_duration_since(now)))
}

/// Writes `grid` to the terminal, unless a scroll is moving over it: under one the page can
/// wait, so the time goes on moving it, but no longer than `SCROLL_PRESENT` since the last one
/// written, `since` ago. Whether it was written.
fn put_up(
    backend: &mut dyn Backend,
    grid: &Grid,
    out: &mut dyn Write,
    since: Duration,
) -> io::Result<bool> {
    if backend.gliding().is_some() && since < SCROLL_PRESENT {
        return Ok(false);
    }
    backend.present(grid, out)?;
    Ok(true)
}

/// What the person sees now of the draw just made, to acknowledge: nothing of one that wasn't
/// `written`, which stays owed. And nothing of a local workspace's under a scroll (`gliding`),
/// written or not: the rows that move lie over the page, and are the ones it had before.
fn seen_now(
    spaces: &mut Workspaces,
    written: bool,
    gliding: bool,
) -> Option<crate::workspaces::Presented> {
    if gliding {
        spaces.scrolling_over();
    }
    if !written || (gliding && spaces.space().as_local().is_some()) {
        return None;
    }
    // A state window's question in it can be answered.
    spaces.presented_state();
    Some(spaces.presented_frame())
}

/// How a place in the window is turned into one on the page: a cell's size, where the mouse
/// says its place in pixels, and a row's where rows are Cellix's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Placing {
    cell: Option<(usize, usize)>,
    row: Option<usize>,
}

/// What a press is aimed at: the frame the person last had on the screen. Once pixels fall on
/// other cells than they did in that one, a cell's size answered or guessed since, the same place
/// is another button, Always Allow Here where Deny stood: a press answers nothing till a frame
/// placed as now has been shown, and all input made before it taken (#316).
struct Aim {
    /// As the last frame acknowledged was placed.
    seen: Placing,
    /// As the last frame painted was.
    painted: Placing,
    /// As the frame held for its acknowledgement was, and whether it was painted since the
    /// window's last change was settled.
    held: Option<(Placing, bool)>,
    /// A frame placed otherwise has been painted since the last acknowledgement, so nobody can
    /// say which one a press was made on, though the size has gone back to what it was.
    mixed: bool,
    /// The buttons whose press was left out and are still down, left, middle and right: their
    /// drags and releases go too, and no other's.
    refused: [bool; 3],
    /// Since the window changed, till a frame painted once that's settled is acknowledged.
    doubt: Doubt,
    /// Where each button let through and still down was pressed, and where it was last, for a
    /// release in doubt.
    down: [Option<(MouseEvent, MouseEvent)>; 3],
    /// The buttons whose drag has ended before they're let go of: they drag nothing more.
    ended: [bool; 3],
    /// The person has been told, and nothing has been certain since.
    said: bool,
}

/// What's known of the cells' size since the window last changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Doubt {
    /// It hasn't changed since the last frame acknowledged.
    None,
    /// It has, and the cells may be of another size than Cellix knows.
    Open,
    /// The terminal has said their size, or it's guessed, or there's no way to know better.
    Settled,
    /// And a frame has been painted since.
    Painted,
}

fn which(button: MouseButton) -> usize {
    match button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
    }
}

impl Aim {
    fn new(now: Placing) -> Self {
        Self {
            seen: now,
            painted: now,
            held: None,
            mixed: false,
            refused: [false; 3],
            doubt: Doubt::None,
            down: [None; 3],
            ended: [false; 3],
            said: false,
        }
    }

    /// The window changed, or was said to: from here nobody knows how big its cells are, and any
    /// frame painted before that's settled shows nothing to press. Every drag ends. Whether one
    /// may be under way, to be let go of before anything read with the change is taken: what it
    /// carried would go to what the old size has under the pointer.
    fn change(&mut self) -> bool {
        let began = self.doubt == Doubt::None;
        self.doubt = Doubt::Open;
        if let Some((_, since)) = &mut self.held {
            *since = false;
        }
        self.ended = [true; 3];
        began && self.down.iter().any(Option::is_some)
    }

    /// Cellix laid itself out again by a cell's size that came: what's under a press may have
    /// moved, though a row and a column can be as high and wide as before, as the number of rows,
    /// the type's size or the foot changes. No press is let through till a frame painted from here
    /// is acknowledged, and nothing is to be asked for it. A change of the window that isn't
    /// settled yet stays so. Whether a drag is to be let go of.
    fn relaid(&mut self) -> bool {
        let before = self.doubt;
        let drags = self.change();
        if before != Doubt::Open {
            self.doubt = Doubt::Settled;
        }
        drags
    }

    /// The last change is settled. Whether there was one: a frame is to be painted for it, though
    /// nothing came out different, as only that ends the doubt.
    fn settled(&mut self) -> bool {
        let open = self.doubt == Doubt::Open;
        if open {
            self.doubt = Doubt::Settled;
        }
        open
    }

    /// The window's last change isn't settled yet.
    fn open(&self) -> bool {
        self.doubt == Doubt::Open
    }

    /// Nobody can say where a press is, as things are placed `now`.
    fn astray(&self, now: Placing) -> bool {
        self.mixed || self.seen != now || self.doubt != Doubt::None
    }

    /// A press or a drag was let through, there.
    fn let_through(&mut self, button: MouseButton, mouse: MouseEvent) {
        let down = &mut self.down[which(button)];
        let from = down.filter(|_| mouse.kind == MouseKind::Drag);
        *down = Some((from.map_or(mouse, |(from, _)| from), mouse));
    }

    /// A button let through is let go of. Where it is now may not be known: then where it was
    /// last, if what it dragged was let go of (`dropped`), so what has the press gets its release
    /// and nothing goes by its place. A server that doesn't let go of drags would drop it there,
    /// on the agent it was last over, or on the one under the pointer though all is certain
    /// again: once the drag has ended here, it's told where the press began, where a file goes
    /// to no agent and a tab stays.
    fn release(
        &mut self,
        button: MouseButton,
        mouse: MouseEvent,
        now: Placing,
        dropped: bool,
    ) -> MouseEvent {
        let down = self.down[which(button)].take();
        let kept = !dropped && self.ended[which(button)];
        match down.filter(|_| kept || self.astray(now)) {
            Some((from, last)) => MouseEvent {
                kind: mouse.kind,
                ..if dropped { last } else { from }
            },
            None => mouse,
        }
    }

    /// A frame was written to the terminal.
    fn painted(&mut self, now: Placing) {
        self.painted = now;
        self.mixed |= now != self.seen;
        if self.doubt == Doubt::Settled {
            self.doubt = Doubt::Painted;
        }
    }

    /// That frame waits for its acknowledgement.
    fn hold(&mut self) {
        self.held = Some((self.painted, self.doubt == Doubt::Painted));
    }

    /// What was held is acknowledged: nothing read before it is left.
    fn acknowledged(&mut self) {
        if let Some((held, since)) = self.held.take() {
            self.seen = held;
            // One painted after it, under a scroll, waits for its own.
            self.mixed = self.painted != held;
            if since {
                self.doubt = Doubt::None;
            }
            self.said &= self.mixed || self.doubt != Doubt::None;
        }
    }

    /// Whether a mouse event is left out, and whether to say so, as things are placed `now`. Said
    /// once till things are certain again, however often it's pressed as a window is dragged.
    fn misses(&mut self, kind: MouseEventKind, now: Placing) -> (bool, bool) {
        let (MouseEventKind::Down(button)
        | MouseEventKind::Drag(button)
        | MouseEventKind::Up(button)) = kind
        else {
            return (false, false);
        };
        let off = self.astray(now);
        let button = which(button);
        match kind {
            MouseEventKind::Down(_) => {
                self.refused[button] = off;
                self.ended[button] = off;
                (off, off && !std::mem::replace(&mut self.said, off))
            }
            // One let through moves nothing while its place is in doubt, nor after.
            MouseEventKind::Drag(_) => {
                self.ended[button] |= off;
                (self.ended[button], false)
            }
            _ => (std::mem::take(&mut self.refused[button]), false),
        }
    }
}

/// The first frame's wait. A window that changed as Cellix started is still settling as that
/// frame is due, which looked finished and refused the first press on it, for a change made before
/// there was anything to press (to-do #358; #341 for Desktop, whose cells never change). It waits
/// till the window is settled, once and within a limit, and nothing else does.
#[derive(Default)]
struct Opening {
    /// When the window was first seen to change.
    since: Option<Instant>,
    /// There's a frame up, or it has waited long enough. A press goes by `Aim` all the same.
    over: bool,
}

impl Opening {
    /// How long it waits in all from the first change, however many come: for the size to hold
    /// still, and for as long as an answer may take.
    const LONGEST: Duration = CELL_SETTLE.saturating_add(crate::asked::ANSWER);

    /// The window changed.
    fn changed(&mut self, now: Instant) {
        if self.since.is_none() && !self.over {
            self.since = Some(now);
            crate::input_trace::note(|| "window's first frame waits from here".into());
        }
    }

    /// Until when the frame that's due waits, if it does, for a window that's still `open` to
    /// doubt, to be asked about at `due`. Not at all once that comes too late for the limit: the
    /// frame would refuse a press anyway, and the newest one is better than none.
    fn waits(&mut self, open: bool, due: Option<Instant>, now: Instant) -> Option<Instant> {
        let since = self.since.filter(|_| open && !self.over)?;
        let until = since + Self::LONGEST;
        self.over = now >= until || due.is_some_and(|due| due >= until);
        if self.over {
            let waited = now.saturating_duration_since(since).as_millis();
            crate::input_trace::note(|| {
                format!("window's first frame waits no longer, unsettled: {waited} ms")
            });
        }
        (!self.over).then_some(until)
    }
}

/// What the loop shows this time round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Frame {
    /// Something changed: everything is drawn again.
    Whole,
    /// Only a spinner's step is due: the frame shown, with its spinners a step on.
    Step,
    /// Nothing.
    Same,
}

/// Which, from whether anything asked for a frame, when a spinner's next step is due, and
/// whether there's a frame shown to take it on.
fn frame_now(redraw: bool, turning: Option<Instant>, shown: bool, now: Instant) -> Frame {
    let due = turning.is_some_and(|at| now >= at);
    if redraw || (due && !shown) {
        Frame::Whole
    } else if due {
        Frame::Step
    } else {
        Frame::Same
    }
}

/// When a grid just drawn wants drawing again: at the next step of its spinners' turn, if
/// anything on it turns.
fn next_turn(grid: &Grid, now: Instant) -> Option<Instant> {
    use cellix_render::spinner;
    grid.spinning
        .then(|| now + spinner::until_next(spinner::clock()))
}

/// XTSHIFTESCAPE: Shift held with the mouse comes to the program, in the mouse's report.
#[cfg(not(windows))]
const SHIFT_WITH_MOUSE: &str = "\x1b[>1s";
/// And back to the terminal's own: Shift with the mouse extends the terminal's selection.
#[cfg(not(windows))]
const SHIFT_FOR_TERMINAL: &str = "\x1b[>0s";

/// Restores the terminal however the loop ends, including on panic.
struct Session;

impl Session {
    fn start() -> io::Result<Self> {
        enable_raw_mode()?;
        execute!(
            io::stdout(),
            EnterAlternateScreen,
            EnableMouseCapture,
            EnableBracketedPaste,
            EnableFocusChange,
        )?;
        // Terminals without the Kitty keyboard protocol ignore this, and Ctrl+Shift+P
        // and Cmd keys then can't be told apart: F1 and Alt+P still open commands. On Windows
        // keys arrive as console events, which have no such protocol, and crossterm refuses it.
        #[cfg(not(windows))]
        execute!(
            io::stdout(),
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        )?;
        // A terminal keeps a Shift+click for its own selection unless the program asks for it
        // (XTSHIFTESCAPE), Ghostty and xterm by default, so a click and a Shift+click on a page
        // never reached Cellix as a selection. Terminals that don't know it ignore it.
        #[cfg(not(windows))]
        execute!(io::stdout(), Print(SHIFT_WITH_MOUSE))?;
        // tmux ignores kitty's flags but passes modified keys on with its extended-keys, once
        // asked this way, so Ctrl+Shift+P stops arriving as Ctrl+P. Only in the csi-u form:
        // the xterm form, tmux's default, is one crossterm can't read, and every Ctrl key
        // would be lost.
        if std::env::var_os("TMUX").is_some() && tmux_keys_readable() {
            execute!(io::stdout(), Print("\x1b[>4;2m"))?;
        }
        Ok(Self)
    }
}

/// Whether tmux sends extended keys in the form crossterm reads.
fn tmux_keys_readable() -> bool {
    let output = std::process::Command::new("tmux")
        .args(["show", "-sv", "extended-keys-format"])
        .output();
    output.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "csi-u")
}

impl Drop for Session {
    fn drop(&mut self) {
        #[cfg(not(windows))]
        let _ = execute!(
            io::stdout(),
            PopKeyboardEnhancementFlags,
            Print(SHIFT_FOR_TERMINAL)
        );
        let _ = execute!(
            io::stdout(),
            // The cursor the terminal's own settings give it, if the cell tier gave it one.
            Print(if cellix_term::cursor_styled() {
                cellix_term::CURSOR_DEFAULT
            } else {
                ""
            }),
            Print("\x1b[?1016l"),
            Print(cellix_term::clipboard::PASTE_EVENTS_OFF),
            Print(if std::env::var_os("TMUX").is_some() {
                "\x1b[>4;0m"
            } else {
                ""
            }),
            DisableBracketedPaste,
            DisableMouseCapture,
            DisableFocusChange,
            LeaveAlternateScreen,
            crossterm::cursor::Show
        );
        let _ = disable_raw_mode();
    }
}

fn mods(m: KeyModifiers) -> Mods {
    Mods {
        ctrl: m.contains(KeyModifiers::CONTROL),
        alt: m.contains(KeyModifiers::ALT),
        shift: m.contains(KeyModifiers::SHIFT),
    }
}

/// `pixels` is the cell size when the mouse reports pixels instead of cells.
fn translate(event: ct::Event, pixels: Option<(usize, usize)>) -> Option<Event> {
    Some(match event {
        ct::Event::Key(k) if k.kind != KeyEventKind::Release => {
            let key = match k.code {
                // Only a terminal that names the key itself (CSI u, Kitty's protocol) means a
                // digit with Control: the control bytes that stand for Ctrl+3 to Ctrl+7 are
                // Esc, Ctrl+\ and the others, and arrive as those.
                KeyCode::Char(c @ '1'..='9')
                    if k.modifiers == KeyModifiers::CONTROL
                        && k.state.contains(ct::KeyEventState::CSI_U) =>
                {
                    Key::Number(c as u8 - b'0')
                }
                KeyCode::Char(c) => Key::Char(c),
                KeyCode::Enter => Key::Enter,
                KeyCode::Tab => Key::Tab,
                KeyCode::BackTab => Key::BackTab,
                KeyCode::Backspace => Key::Backspace,
                KeyCode::Delete => Key::Delete,
                KeyCode::Esc => Key::Esc,
                KeyCode::Left => Key::Left,
                KeyCode::Right => Key::Right,
                KeyCode::Up => Key::Up,
                KeyCode::Down => Key::Down,
                KeyCode::Home => Key::Home,
                KeyCode::End => Key::End,
                KeyCode::PageUp => Key::PageUp,
                KeyCode::PageDown => Key::PageDown,
                KeyCode::F(n) => Key::F(n),
                _ => return None,
            };
            let press = KeyEvent {
                key,
                mods: mods(k.modifiers),
            };
            Event::Key(if k.modifiers.contains(KeyModifiers::SUPER) {
                press.with_command()
            } else {
                press
            })
        }
        ct::Event::Mouse(m) => {
            let kind = match m.kind {
                MouseEventKind::Down(MouseButton::Left) => MouseKind::Left,
                MouseEventKind::Down(MouseButton::Middle) => MouseKind::Middle,
                MouseEventKind::Down(MouseButton::Right) => MouseKind::Right,
                MouseEventKind::Up(_) => MouseKind::Up,
                MouseEventKind::Drag(_) => MouseKind::Drag,
                MouseEventKind::Moved => MouseKind::Move,
                MouseEventKind::ScrollUp => MouseKind::ScrollUp,
                MouseEventKind::ScrollDown => MouseKind::ScrollDown,
                MouseEventKind::ScrollLeft => MouseKind::ScrollLeft,
                MouseEventKind::ScrollRight => MouseKind::ScrollRight,
            };
            let (x, y, fine_x, fine_y) = match pixels {
                Some((cw, ch)) => {
                    let fine = m.column as f32 / cw.max(1) as f32;
                    let fine_y = m.row as f32 / ch.max(1) as f32;
                    (fine as u16, m.row / ch.max(1) as u16, fine, fine_y)
                }
                None => (m.column, m.row, m.column as f32, m.row as f32 + 0.5),
            };
            Event::Mouse(MouseEvent {
                kind,
                x,
                y,
                fine_x,
                fine_y,
                mods: Mods {
                    ctrl: m
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER),
                    ..mods(m.modifiers)
                },
            })
        }
        ct::Event::Paste(text) => Event::Paste(text),
        ct::Event::Resize(w, h) => Event::Resize(w, h),
        _ => return None,
    })
}

/// The character a key types into text, if it's a key that types and isn't a shortcut.
fn typed(event: &ct::Event) -> Option<char> {
    let ct::Event::Key(key) = event else {
        return None;
    };
    if key.kind == KeyEventKind::Release {
        return None;
    }
    let plain = key.modifiers.difference(KeyModifiers::SHIFT).is_empty();
    match key.code {
        KeyCode::Char(c) if plain => Some(c),
        KeyCode::Enter if key.modifiers.is_empty() => Some('\n'),
        KeyCode::Tab if key.modifiers.is_empty() => Some('\t'),
        _ => None,
    }
}

/// What the terminal says of its clipboard (OSC 5522), put back together. crossterm doesn't
/// know the sequence and hands it over as keys: Alt+] for `ESC ]`, or Esc and then `]` when a
/// read ends between them, a key for each character, and Alt+\ (or Esc, `\`) for `ESC \`, or
/// Ctrl+G for BEL, at its end. It's only done where paste events are on, so in Ghostty or kitty,
/// whose Kitty keyboard protocol sends a real Esc or Alt+] as a CSI u key: what spells
/// `ESC ] 5522 ;` there is the terminal's. Keys held back while it isn't yet clear go on as
/// they were.
#[derive(Default)]
struct Osc {
    /// Paste events are on, so clipboard messages can come.
    on: bool,
    /// A file transfer is under way, so its messages can come.
    transfer_on: bool,
    /// Keys held while they spell the start of a message, and how much of it.
    held: Vec<ct::Event>,
    matched: usize,
    /// Which kind of message it has turned out to be, once it's certain.
    kind: Option<Msg>,
    /// The message so far, once it's certain, and whether an `ESC` just came in it.
    body: Option<String>,
    escaped: bool,
}

/// Which of the terminal's messages a body is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Msg {
    /// Its clipboard, OSC 5522.
    Clipboard,
    /// A file transfer, OSC 5113.
    Transfer,
}

/// What a key comes to, read by `Osc`.
enum Took {
    /// Kept back, as part of a message.
    Held,
    /// Keys for Cellix as usual.
    Keys(Vec<ct::Event>),
    /// A whole message's body: which kind, and what follows its prefix.
    Message(Msg, String),
}

/// A key as the bytes the terminal sent for it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sent {
    Esc,
    Bell,
    Char(char),
}

/// How a message starts: `ESC ] 5522 ;`.
const OSC_START: [Sent; 7] = [
    Sent::Esc,
    Sent::Char(']'),
    Sent::Char('5'),
    Sent::Char('5'),
    Sent::Char('2'),
    Sent::Char('2'),
    Sent::Char(';'),
];

/// How a file transfer's message starts: `ESC ] 5113 ;`.
const OSC_XFER: [Sent; 7] = [
    Sent::Esc,
    Sent::Char(']'),
    Sent::Char('5'),
    Sent::Char('1'),
    Sent::Char('1'),
    Sent::Char('3'),
    Sent::Char(';'),
];

/// How long to wait for the rest of a message under way before drawing a frame.
const OSC_PATIENCE: Duration = cellix_term::PATIENCE;
/// The most a message is let grow to: a picture over that isn't worth the memory.
const OSC_LIMIT: usize = 96 << 20;

/// The bytes behind a key, where it's one a message can be made of.
fn sent(event: &ct::Event) -> Option<Vec<Sent>> {
    let ct::Event::Key(key) = event else {
        return None;
    };
    if key.kind != KeyEventKind::Press {
        return None;
    }
    let mods = key.modifiers.difference(KeyModifiers::SHIFT);
    match key.code {
        KeyCode::Esc if mods.is_empty() => Some(vec![Sent::Esc]),
        KeyCode::Char(c) if mods.is_empty() => Some(vec![Sent::Char(c)]),
        KeyCode::Char(c) if mods == KeyModifiers::ALT => Some(vec![Sent::Esc, Sent::Char(c)]),
        KeyCode::Char('g') if mods == KeyModifiers::CONTROL => Some(vec![Sent::Bell]),
        _ => None,
    }
}

/// The bytes the terminal sent for a key crossterm made of them, for telling its answers from
/// keys (`cellix_term::Replies`); `None` for anything that isn't such a key. A Windows console
/// hands over key events, and nothing is asked there, so nothing is answered.
fn bytes_of(event: &ct::Event) -> Option<Vec<u8>> {
    if cfg!(windows) {
        return None;
    }
    let mut bytes = Vec::new();
    for sent in sent(event)? {
        match sent {
            Sent::Esc => bytes.push(0x1b),
            Sent::Bell => bytes.push(0x07),
            Sent::Char(c) => bytes.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    Some(bytes)
}

/// How long to wait for more input, with none there, before giving back what's held. Inside a
/// clipboard message the rest is on its way: it's waited for, rather than drawing a frame each time the
/// terminal's pipe runs dry. So is what may start an answer while answers are owed, and,
/// where paste events are on, whatever the answers' filter holds, since it's held before the
/// clipboard's reader sees it and may start a message: an Alt+] alone waited there before.
/// So does a file transfer under way, whose packets each start with an ESC. And while the colour
/// is asked, what may start its answer waits as long as the question does.
/// Past an answer's time only what's there already is looked through for its end.
fn patience(osc: &Osc, replies: &cellix_term::Replies<ct::Event>, now: Instant) -> Duration {
    if replies.late() {
        return LOOK;
    }
    let message = if osc.reading() && !replies.passing() {
        OSC_PATIENCE
    } else {
        LOOK
    };
    start_yet(osc, replies, now).max(message)
}

/// How long what may start an answer, or a message, waits yet for its next byte: from its own last
/// one, or as long as the question has. What comes behind it gives it no more.
fn start_yet(osc: &Osc, replies: &cellix_term::Replies<ct::Event>, now: Instant) -> Duration {
    let listening = osc.on || osc.transfer_on;
    if replies.waiting(now) || (listening && replies.holding()) {
        replies.held_yet(now)
    } else {
        Duration::ZERO
    }
}

/// Whether something read is held that will be given as its time is up. In a message an Esc
/// alone may be its end's, and waits for that.
fn held_back(osc: &Osc, replies: &cellix_term::Replies<ct::Event>) -> bool {
    replies.undecided() && !replies.late() && (!osc.open() || replies.passing())
}

/// When to look again though nothing comes: what's held has its time then, or an answer whose end
/// hasn't come is given up.
fn ends(osc: &Osc, replies: &cellix_term::Replies<ct::Event>, now: Instant) -> Option<Instant> {
    let held = held_back(osc, replies).then(|| now + start_yet(osc, replies, now));
    replies.ends_by().into_iter().chain(held).min()
}

/// Whether the input stands in a paste, in a message of the clipboard's or a transfer's, or in
/// any sequence that has begun. Nothing is asked of the terminal there: its answer could come in
/// the midst of that, and a paste took it as its text.
fn inside_an_input(osc: &Osc, replies: &cellix_term::Replies<ct::Event>) -> bool {
    ct::begun() > 0 || osc.open() || replies.holding()
}

/// Whether the cell's size may be asked: in no paste, which would take the answer as its text, and
/// no message. An answer under way is no matter: the size goes past it (`read_from`).
fn clear_for_a_size(osc: &Osc) -> bool {
    ct::begun() == 0 && !osc.open()
}

/// As Cellix leaves, waits for what it has just asked, as long as the questions would have, and
/// takes what's there by then: else the shell would have the answers as typed. What comes with
/// them goes, as it did when each question had a wait of its own.
fn read_out(
    asked: &mut crate::asked::AskedColour,
    cell: &mut crate::asked::AskedCell,
    osc: &mut Osc,
    replies: &mut cellix_term::Replies<ct::Event>,
) {
    // More than any answer takes: past its time, a terminal that never stops sending ends it too.
    let mut late = 4096;
    if let Some(until) = asked.out().max(cell.out()) {
        crate::input_trace::note(|| {
            let left = until.saturating_duration_since(Instant::now());
            format!(
                "window leaves, and waits {} ms for an answer",
                left.as_millis()
            )
        });
    }
    while let Some(until) = asked.out().max(cell.out()) {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            late -= 1;
        }
        match look(left) {
            Ok(true) if late > 0 => {}
            // The time is up, and there's a last look, without waiting.
            Ok(false) if !left.is_zero() => continue,
            _ => return,
        }
        let Ok((events, _)) = read_events(osc, replies, &mut Vec::new(), Some(until), false) else {
            return;
        };
        if replies.take_background().is_some() {
            asked.colour_came();
        }
        for event in events {
            match event {
                // Tmux has heard the terminal by this, and isn't asked now: that question alone
                // ends with a size, the colour's doesn't.
                ct::Event::CellSize(..) => {
                    asked.size_came();
                    cell.size_came(Instant::now());
                }
                ct::Event::DeviceAttributes => {
                    cell.closed();
                }
                _ => {}
            }
        }
    }
}

/// Gives what the answers' filter let through to `osc`, and what that makes of it.
fn through_osc(
    osc: &mut Osc,
    event: ct::Event,
    keys: &mut Vec<ct::Event>,
    said: &mut Vec<(Msg, String)>,
) {
    match osc.take(event) {
        Took::Held => {}
        Took::Message(kind, body) => said.push((kind, body)),
        Took::Keys(more) => keys.extend(more),
    }
}

/// Whether a dialog's placement may have moved under the input just read: a resize anywhere
/// in it, or a window whose size is no longer the one the workspaces were drawn at, as a
/// terminal that reflows before it says so leaves it (Codex's review of bde23a36, 3). The
/// terminal is asked its size only while a dialog is timed, since that's a system call per read
/// (claude-5 on #138, g); a size it can't say counts as moved.
fn moved_under(
    batch: &[ct::Event],
    timing: bool,
    drawn: (u16, u16),
    size_now: impl FnOnce() -> Option<(u16, u16)>,
) -> bool {
    if !timing {
        return false;
    }
    batch.iter().any(|e| matches!(e, ct::Event::Resize(..))) || size_now() != Some(drawn)
}

/// Read one terminal event, withholding answers to probes from text fields.
///
/// No wait for more goes past `until`, where there's one. With something read before it still to
/// be acted on, `behind`, that waits for nothing: what's held is given by `give_up` in its time.
fn read_events(
    osc: &mut Osc,
    replies: &mut cellix_term::Replies<ct::Event>,
    messages: &mut Vec<(Msg, String)>,
    until: Option<Instant>,
    behind: bool,
) -> io::Result<(Vec<ct::Event>, bool)> {
    let poll = |wait: Duration| look(no_later(wait, until, Instant::now()));
    read_from(
        (ct::read, poll, Instant::now),
        osc,
        replies,
        messages,
        behind,
    )
}

/// What's given with nothing there to read, which no key may come to say (`ends`): what may have
/// been an answer's start, and what was held in the midst of one whose time was up. The rest of
/// that, if it comes yet, is typed.
fn give_up(
    osc: &mut Osc,
    replies: &mut cellix_term::Replies<ct::Event>,
    messages: &mut Vec<(Msg, String)>,
    now: Instant,
) -> Vec<ct::Event> {
    let mut events = Vec::new();
    if ends(osc, replies, now).is_some_and(|until| until <= now) {
        crate::input_trace::note(|| {
            let answer = replies.ends_by().is_some_and(|until| until <= now);
            let what = if answer {
                "an answer that hasn't ended"
            } else {
                "an answer behind what's held: it was keys"
            };
            format!("window gives up on {what}")
        });
        for event in replies.settle(now) {
            through_osc(osc, event, &mut events, messages);
        }
        let_go(osc, replies, &mut events, messages, now);
    }
    events
}

/// Gives back what's held, with nothing more there to read. In a message an Esc may be its end's
/// or an answer's, cut there: what comes next says which. But what has come behind it and is no
/// byte of either ends the message, as it would have by itself.
fn let_go(
    osc: &mut Osc,
    replies: &mut cellix_term::Replies<ct::Event>,
    events: &mut Vec<ct::Event>,
    messages: &mut Vec<(Msg, String)>,
    now: Instant,
) {
    if !osc.open() || replies.passing() {
        let mut given = replies.quiet(now);
        given.extend(replies.release());
        for event in given {
            through_osc(osc, event, events, messages);
        }
    }
    if !osc.open() {
        events.extend(osc.release());
    }
}

/// So long, or as long as there is `until` then.
fn no_later(wait: Duration, until: Option<Instant>, now: Instant) -> Duration {
    until.map_or(wait, |until| wait.min(until.saturating_duration_since(now)))
}

/// The same, of a terminal that's read and polled so, by this clock.
fn read_from(
    (read, poll, clock): (
        impl FnOnce() -> io::Result<ct::Event>,
        impl Fn(Duration) -> io::Result<bool>,
        impl Fn() -> Instant,
    ),
    osc: &mut Osc,
    replies: &mut cellix_term::Replies<ct::Event>,
    messages: &mut Vec<(Msg, String)>,
    behind: bool,
) -> io::Result<(Vec<ct::Event>, bool)> {
    let read = read()?;
    let bytes = bytes_of(&read);
    // What was held for a report where it's read, and given back from there, is no answer's start;
    // and of an Esc read as two ESC bytes, the second is one only where the first ended an answer.
    let marks = match &read {
        ct::Event::Key(key) => cellix_term::Marks {
            refused: key.state.contains(ct::KeyEventState::NO_REPORT),
            second: key.state.contains(ct::KeyEventState::SECOND),
        },
        _ => cellix_term::Marks::default(),
    };
    crate::input_trace::note(|| {
        if marks.second {
            // No key by itself: it says nothing of what's taken.
            return "window has the second ESC of a press of Esc".into();
        }
        format!("window read {}", crate::input_trace::event(&read))
    });
    let mut events = Vec::new();
    if matches!(
        read,
        ct::Event::DeviceAttributes
            | ct::Event::CellSize(..)
            | ct::Event::Resize(..)
            | ct::Event::FocusGained
            | ct::Event::FocusLost
    ) {
        // No key, and the end of nothing that's held or begun: it goes past both. A resize is a
        // signal's, and comes in the midst of an answer or a message as of anything; the others
        // are the terminal's own, and say nothing of what another answer has still to bring.
        // Nor do they keep what's held any longer.
        for event in replies.overdue(clock()) {
            through_osc(osc, event, &mut events, messages);
        }
        events.push(read);
    } else {
        // The terminal's answers first, then its clipboard's messages.
        for event in replies.take(read, bytes.as_deref(), marks, clock()) {
            through_osc(osc, event, &mut events, messages);
        }
        told(replies, &mut events);
    }
    // The Esc just read may have another behind it, held: this wait may be the one its rest ends.
    note_begun();
    // What's given waits for nothing that's held behind it: the wheel came as late as an Esc read
    // right after it. That's given in its time (`ends`), with what waits behind it, and a frame
    // drawn meanwhile isn't acknowledged before. Nor for the rest of a message that has begun.
    let now = clock();
    let given = behind || !events.is_empty();
    let yet = start_yet(osc, replies, now);
    let later = given && held_back(osc, replies) && !yet.is_zero();
    let wait = if later || (given && osc.open()) {
        LOOK
    } else {
        patience(osc, replies, now)
    };
    let more = poll(wait)?;
    crate::input_trace::note(|| {
        format!(
            "window read gives {} events, more {more}, held: message {} answer {}",
            events.len(),
            osc.reading(),
            replies.holding()
        )
    });
    // Nothing more is there: an answer past its time has ended in what came, or never will.
    if !more {
        for event in replies.settle(clock()) {
            through_osc(osc, event, &mut events, messages);
        }
        told(replies, &mut events);
    }
    // An Alt+] or an Esc with nothing after it, even after waiting, was a key.
    if !more && !later {
        let_go(osc, replies, &mut events, messages, clock());
    }
    Ok((events, more))
}

/// The answers about the cell's size that came as keys, cut after their Esc: as the fork tells
/// them.
fn told(replies: &mut cellix_term::Replies<ct::Event>, events: &mut Vec<ct::Event>) {
    let answers = std::iter::from_fn(|| replies.take_answer());
    events.extend(answers.map(|answer| match answer {
        cellix_term::Answer::CellSize(width, height) => ct::Event::CellSize(width, height),
        cellix_term::Answer::DeviceAttributes => ct::Event::DeviceAttributes,
    }));
}

impl Osc {
    fn new(on: bool) -> Self {
        Self {
            on,
            ..Self::default()
        }
    }

    /// Whether a message may have started and not ended, so the input should be read on. The
    /// start of one counts, since the terminal's write can be split anywhere.
    fn reading(&self) -> bool {
        self.body.is_some() || self.matched > 0
    }

    /// Whether one has begun for certain, and hasn't ended.
    fn open(&self) -> bool {
        self.body.is_some() && (self.on || self.transfer_on)
    }

    fn take(&mut self, event: ct::Event) -> Took {
        if !self.on && !self.transfer_on {
            return Took::Keys(vec![event]);
        }
        let bytes = sent(&event);
        if let Some(body) = &mut self.body {
            let Some(bytes) = bytes else {
                // Anything else ends it unfinished: what came of it is dropped.
                self.body = None;
                self.kind = None;
                self.escaped = false;
                return Took::Keys(vec![event]);
            };
            for byte in bytes {
                match (self.escaped, byte) {
                    (true, Sent::Char('\\')) | (false, Sent::Bell) => {
                        self.escaped = false;
                        let kind = self.kind.take().unwrap_or(Msg::Clipboard);
                        return Took::Message(kind, self.body.take().unwrap_or_default());
                    }
                    (false, Sent::Esc) => self.escaped = true,
                    (false, Sent::Char(c)) if body.len() < OSC_LIMIT => body.push(c),
                    _ => {
                        self.body = None;
                        self.kind = None;
                        self.escaped = false;
                        return Took::Keys(vec![event]);
                    }
                }
            }
            return Took::Held;
        }
        let Some(bytes) = bytes else {
            let mut keys = self.release();
            keys.push(event);
            return Took::Keys(keys);
        };
        let starts: [(Msg, &[Sent; 7]); 2] =
            [(Msg::Clipboard, &OSC_START), (Msg::Transfer, &OSC_XFER)];
        // A kind already ruled out stays out: both starts end in `;`, so a transfer's message,
        // checked a byte at a time against both, once came out as the clipboard's.
        let survivors: Vec<(Msg, &[Sent; 7])> = starts
            .into_iter()
            .filter(|(kind, prefix)| {
                let open = match kind {
                    Msg::Clipboard => self.on,
                    Msg::Transfer => self.transfer_on,
                };
                open && self.kind.is_none_or(|narrowed| narrowed == *kind)
                    && self.matched + bytes.len() <= prefix.len()
                    && prefix[self.matched..self.matched + bytes.len()] == bytes[..]
            })
            .collect();
        if survivors.is_empty() {
            let mut keys = self.release();
            keys.push(event);
            return Took::Keys(keys);
        }
        if let Some((kind, _)) = survivors
            .iter()
            .find(|(_, prefix)| self.matched + bytes.len() == prefix.len())
        {
            self.release();
            self.kind = Some(*kind);
            self.body = Some(String::new());
        } else {
            if survivors.len() == 1 {
                self.kind = Some(survivors[0].0);
            }
            self.matched += bytes.len();
            self.held.push(event);
        }
        Took::Held
    }

    /// Gives back what's held when no more input came: an Alt+] on its own was a key.
    fn release(&mut self) -> Vec<ct::Event> {
        self.matched = 0;
        self.kind = None;
        std::mem::take(&mut self.held)
    }
}

/// Whether `events` starts with a bracketed paste's marker, `Esc [ 2 0 <last> ~`, sent as keys.
fn marker(events: &[ct::Event], last: char) -> bool {
    let is_esc = matches!(
        events.first(),
        Some(ct::Event::Key(k)) if k.code == KeyCode::Esc && k.kind != KeyEventKind::Release
    );
    is_esc
        && events.len() >= 6
        && events[1..6]
            .iter()
            .map(typed)
            .eq(['[', '2', '0', last, '~'].map(Some))
}

/// How long after a paste read as keys more of it may still come, in the next read. The
/// console hands a long paste over in parts, and no one types again this soon after one.
const PASTE_TAIL: Duration = Duration::from_millis(50);

/// A paste read as keys that may go on in the next read: one whose closing marker hasn't
/// come yet, or one that ran to the end of what was read.
#[derive(Default)]
struct Pasting {
    open: bool,
    until: Option<Instant>,
}

/// Windows' console gives Cellix no pastes, only the keys that would type them, and typed,
/// a paste's brackets close themselves and its lines indent. So in one batch of input, keys
/// between a bracketed paste's markers become a paste, as do keys that type more after a line
/// break or a tab, which no one types faster than Cellix reads. Anything else stays keys.
/// The console can hand a paste over in two reads, and its last line break, read alone as
/// Enter, would accept a suggestion: so a paste still open, or one that ran to the end of the
/// last read moments ago, takes the keys that start this one.
fn pasted_keys(events: Vec<ct::Event>, pasting: &mut Pasting, now: Instant) -> Vec<ct::Event> {
    // Releases say nothing here, and would split a run of keys.
    let events: Vec<ct::Event> = events
        .into_iter()
        .filter(|e| !matches!(e, ct::Event::Key(k) if k.kind == KeyEventKind::Release))
        .collect();
    let text = |run: &[ct::Event]| run.iter().filter_map(typed).collect::<String>();
    let mut out = Vec::new();
    let mut i = 0;
    let closing = |from: usize| (from..events.len()).find(|&j| marker(&events[j..], '1'));
    let carried_on = pasting.until.take().is_some_and(|until| now <= until);
    if std::mem::take(&mut pasting.open) {
        let end = closing(0);
        let stop = end.unwrap_or(events.len());
        out.push(ct::Event::Paste(text(&events[..stop])));
        pasting.open = end.is_none();
        i = end.map_or(events.len(), |end| end + 6);
    } else if carried_on {
        let run = events.iter().take_while(|e| typed(e).is_some()).count();
        if run > 0 {
            out.push(ct::Event::Paste(text(&events[..run])));
            i = run;
        }
        // Its closing marker, when it had one.
        if marker(&events[i..], '1') {
            i += 6;
        }
    }
    // Whether what was read last went into a paste, up to its end.
    let mut tail = !out.is_empty() && i >= events.len();
    while i < events.len() {
        if marker(&events[i..], '0') {
            let start = i + 6;
            let end = closing(start);
            out.push(ct::Event::Paste(text(
                &events[start..end.unwrap_or(events.len())],
            )));
            pasting.open = end.is_none();
            i = end.map_or(events.len(), |end| end + 6);
            tail = end.is_none();
            continue;
        }
        let run = events[i..]
            .iter()
            .take_while(|e| typed(e).is_some())
            .count();
        let typed_run = &events[i..i + run];
        let breaks_then_types = typed_run
            .iter()
            .take(run.saturating_sub(1))
            .any(|e| matches!(typed(e), Some('\n' | '\t')));
        if run >= 3 && breaks_then_types {
            out.push(ct::Event::Paste(text(typed_run)));
            tail = i + run >= events.len();
        } else {
            out.extend_from_slice(&events[i..i + run.max(1)]);
            tail = false;
        }
        i += run.max(1);
    }
    if tail && !pasting.open {
        pasting.until = Some(now + PASTE_TAIL);
    }
    out
}

/// Ghostty sends Ctrl+A for Cmd+Left, and keeps Cmd+A for itself, so there Ctrl+A means
/// the start of the line. Select All stays in the palette.
fn cmd_left(event: Event, ghostty: bool) -> Event {
    match event {
        Event::Key(key) if ghostty && key == KeyEvent::ctrl('a') => {
            Event::Key(KeyEvent::plain(Key::LineStart))
        }
        other => other,
    }
}

/// How the terminal was found to work, kept so the backend can be rebuilt on a font zoom.
/// This window's id, the same through every reconnect of this process (#108).
fn window_id() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    static ID: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *ID.get_or_init(|| {
        let mut hash = std::collections::hash_map::RandomState::new().build_hasher();
        hash.write_u32(std::process::id());
        hash.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        hash.finish()
    })
}

struct Display {
    placement: Option<Placement>,
    cell: Option<(usize, usize)>,
    /// The terminal said its cell size itself. Under tmux the window's own size can be one
    /// tmux made up, so a resize doesn't overrule it.
    told_cell: bool,
    /// The terminal said its cell size when it was asked at the start, so it can be asked
    /// again. One that doesn't answer would only be waited for.
    answers_cell: bool,
    /// And its device attributes behind it, which tell that it has answered.
    closes_cell: bool,
    pixel_mouse: bool,
    /// The terminal sends paste events, so pictures can be pasted.
    paste_events: bool,
    light: Option<bool>,
    background: Option<(u8, u8, u8)>,
    /// Where the colour is asked again when Cellix comes back into focus.
    multiplexer: cellix_term::Multiplexer,
    passthrough: bool,
    smooth: Option<Smooth>,
    /// At the far end of SSH.
    remote: bool,
    bleed: Bleed,
    /// How many times the terminal's line a row of Cellix's own is tall, where it's asked
    /// for. See `row`.
    own_rows: Option<f32>,
    /// Percent before applying the 110% base and point size.
    size: u16,
    font: cellix_render::CodeFont,
    /// The terminal's lines, which a row's height is fitted to. See `fitted`.
    lines: u16,
    /// Whether it's fitted: not where `CELLIX_ROW_FIT` is 0, which is how the harness keeps
    /// rows the height it was told they are.
    fit: bool,
    /// Where tiles go to the terminal as files: Ghostty on this machine, once it has shown it
    /// takes them. One ledger for the run, whatever backends it makes.
    files: Option<TileFiles>,
    /// Inside Cellix Desktop, which says in the window's pixel height how much of its pane
    /// is left under the last line (see `desktop_under`).
    desktop: bool,
    /// Pixels under the terminal's last line that Cellix's rows may take: what Desktop
    /// leaves there, less than a line. Nothing anywhere else.
    under: usize,
}

/// The height of a row, near `nominal` pixels and taller than a line, that leaves the least of
/// a window of `lines` lines of `line` pixels over under its last row. See `fitted_in`.
#[cfg(test)]
fn fitted(nominal: usize, line: usize, lines: u16) -> usize {
    fitted_in(nominal, line + 1, lines as usize * line)
}

/// The height of a row, near `nominal` pixels and no shorter than `least`, that leaves the
/// least of a window `tall` pixels high over under its last row: its lines, and in Desktop
/// what's left under them. Rows of one fixed height left up to a whole row over, all of it
/// under the bar at the foot, where it read as a window with too much space at its bottom.
/// A row a twentieth taller or shorter isn't seen, and leaves a few pixels in a window of up
/// to some 45 rows. (One that holds about as many rows as a row has pixels gains nothing from
/// a pixel more or less on each, and keeps what it leaves.) The nearest to `nominal` wins
/// among heights that leave as little. Under another Interface size, `least` is Cellix's own
/// line, which may be shorter than the terminal's.
fn fitted_in(nominal: usize, least: usize, tall: usize) -> usize {
    let reach = ((nominal as f32 * 0.05).round() as usize).max(1);
    let from = nominal.saturating_sub(reach).max(least.max(1));
    (from..=nominal + reach)
        .min_by_key(|row| (tall % row, row.abs_diff(nominal)))
        .unwrap_or(nominal)
}

/// A press under the last row is on it. The bar at the foot is drawn down into what the
/// window has left under its rows, and into the terminal's padding where that's reached. So
/// is one past the last column, where columns are Cellix's own and leave some of the window
/// at the right.
fn on_the_grid(event: Event, (cols, rows): (u16, u16)) -> Event {
    match event {
        Event::Mouse(mut mouse) => {
            if rows > 0 && mouse.y >= rows {
                mouse.y = rows - 1;
                mouse.fine_y = f32::from(rows) - 0.01;
            }
            if cols > 0 && mouse.x >= cols {
                mouse.x = cols - 1;
                mouse.fine_x = f32::from(cols) - 0.01;
            }
            Event::Mouse(mouse)
        }
        event => event,
    }
}

/// A press at the foot is on the row drawn where it lands. A foot of two rows stands them
/// below their own places, evenly in what's under the sheets, so the row drawn at a place
/// isn't always the one that begins there: `drops` is how far down each stands, in pixels,
/// under rows `row` pixels tall. Between two of them a press is on the nearer. One row at
/// the foot needs none of this: whatever is under the sheets is that row.
fn on_the_foot(event: Event, rows: u16, row: usize, drops: &[usize]) -> Event {
    let Event::Mouse(mut mouse) = event else {
        return event;
    };
    let first = rows.saturating_sub(drops.len() as u16);
    if drops.len() < 2 || row == 0 || mouse.fine_y < f32::from(first) {
        return Event::Mouse(mouse);
    }
    let tall = row as f32;
    // How far down the foot the press is, in pixels.
    let at = (mouse.fine_y - f32::from(first)) * tall;
    // The first row whose picture, with half of what's between it and the next, reaches it.
    let reaches = |index: usize| {
        let ends = (index + 1) as f32 * tall + drops[index] as f32;
        let between = drops.get(index + 1).map_or(f32::INFINITY, |next| {
            next.saturating_sub(drops[index]) as f32 / 2.0
        });
        at < ends + between
    };
    let on = (0..drops.len())
        .find(|index| reaches(*index))
        .unwrap_or(drops.len() - 1);
    let into = (at - on as f32 * tall - drops[on] as f32) / tall;
    mouse.y = first + on as u16;
    mouse.fine_y = f32::from(mouse.y) + into.clamp(0.0, 0.99);
    Event::Mouse(mouse)
}

/// How far down the window the middle of each row is, in pixels, for the harness to press
/// on a row where it's drawn: the rows at the foot stand below where they begin.
fn row_middles(rows: u16, row: usize, drops: &[usize]) -> String {
    let first = rows.saturating_sub(drops.len() as u16);
    let middle = |y: u16| {
        let drop = y.checked_sub(first).map_or(0, |at| drops[at as usize]);
        y as usize * row + row / 2 + drop
    };
    let middles: Vec<String> = (0..rows).map(|y| middle(y).to_string()).collect();
    middles.join("\n")
}

/// How tall a row of Cellix's own is, in lines of the terminal's: what Settings' Row height
/// says, unless `CELLIX_ROW_HEIGHT` says otherwise, which is how the harness chooses. A row
/// no taller than a line is a line, and only heights that leave a window some rows count.
fn own_rows(asked: Option<&str>, setting: f32) -> Option<f32> {
    let asked = asked.and_then(|asked| asked.trim().parse().ok());
    let times: f32 = asked.unwrap_or(setting);
    (1.05..=2.0).contains(&times).then_some(times)
}

/// What `CELLIX_ROW_HEIGHT` says, if it's set.
fn asked_rows() -> Option<String> {
    std::env::var("CELLIX_ROW_HEIGHT").ok()
}

/// What Desktop leaves under the last of `lines` lines of `line` pixels, from the window's
/// pixel `height` it reports: Desktop's pane is rarely a whole number of lines, and it
/// gives Cellix the rest, and its margin at the foot, rather than leave them empty under
/// the bar there. Less than two lines, and nothing where the height isn't past the lines,
/// as from a Desktop that reported points.
fn desktop_under(height: u16, lines: u16, line: usize) -> usize {
    (height as usize)
        .saturating_sub(lines as usize * line)
        .min((2 * line).saturating_sub(1))
}

/// How many rows `row` pixels tall fit in `lines` lines of `line` pixels. The same counts
/// columns `row` pixels wide in `lines` of the terminal's `line` pixels wide.
fn rows_in(lines: u16, line: usize, row: usize) -> u16 {
    (lines as usize * line / row.max(1)).clamp(1, u16::MAX as usize) as u16
}

impl Display {
    fn start(root: &Path, desktop: bool) -> io::Result<Self> {
        let settings = crate::settings::Settings::load(root);
        let smooth = settings.smooth_scroll != Some(false);
        let rows = crate::settings::row_height_times(settings.row_height.as_deref());
        let interface = crate::settings::interface_size_percent(settings.interface_size);
        let mut display = Display::detect(settings.tier.as_deref(), smooth, rows, interface)?;
        display.font = settings.code_font();
        // The Rust host advertises a fixed virtual terminal lattice. Unlike a
        // normal terminal its pixel size is independent of SSH and PTY reports.
        if desktop && std::env::var("CELLIX_DESKTOP_PIXELS").as_deref() == Ok("1") {
            display.placement = Some(Placement::Direct);
            display.files = None;
            display.cell = Some((16, 36));
            display.pixel_mouse = true;
            display.told_cell = true;
            display.answers_cell = false;
            display.bleed = Bleed::default();
            display.desktop = true;
        }
        Ok(display)
    }

    /// The harness reads both the terminal's text and the positions of its pixels.
    fn write_screen(&self, path: &Path, grid: &Grid, foot: &[usize]) {
        // Readers also consult geometry between frames. A truncated
        // sidecar would briefly send clicks in physical terminal cells.
        let publish = |out: &Path, contents: String| {
            let fresh = path.with_extension("new");
            if std::fs::write(&fresh, contents).is_ok() {
                let _ = std::fs::rename(&fresh, out);
            }
        };
        // Where its rows stand first, so whoever reads the text can press on what
        // it says: only where rows are Cellix's own, and can stand off their places.
        if let Some(row) = self.row() {
            let middles = row_middles(grid.height(), row, foot);
            publish(&path.with_extension("rows"), middles);
        }
        // And how wide a column is, where it isn't the terminal's.
        let cols = path.with_extension("cols");
        match self.col() {
            Some(col) => {
                publish(&cols, col.to_string());
            }
            None => {
                let _ = std::fs::remove_file(cols);
            }
        }
        publish(path, grid.text());
        // The words painted in pixels, a run a line with where its left and its
        // middle are in cells: a proportional word's letters don't all land in
        // the cells the text above reads, and a harness looking for a page's
        // words, or placing a click on one, would miss them. Cells keep their own
        // text above.
        let unit = cellix_render::UNIT as f32;
        let painted: String = grid
            .paint
            .iter()
            .filter_map(|paint| match paint {
                cellix_render::Paint::Text { x, y, text, .. } => Some(format!(
                    "{:.3}\t{:.3}\t{}\n",
                    *x as f32 / unit,
                    *y as f32 / unit,
                    text
                )),
                _ => None,
            })
            .collect();
        publish(&path.with_extension("paint"), painted);
    }

    fn detect(setting: Option<&str>, smooth: bool, rows: f32, size: u16) -> io::Result<Self> {
        let forced = std::env::var("CELLIX_TIER")
            .ok()
            .as_deref()
            .or(setting)
            .and_then(|v| v.parse().ok());
        // Files only go with direct placement: no use asking where another tier is forced.
        let pixels = !matches!(forced, Some(Tier::Cells | Tier::PixelsPlaceholder));
        let files = pixels
            .then(|| TileFiles::for_terminal(|k| std::env::var(k).ok()))
            .flatten();
        let env = detect(|k| std::env::var(k).ok(), files.as_ref())?;
        crate::input_trace::note(|| {
            let late = cellix_term::replies::owing(Instant::now());
            let when = if late { "didn't all come" } else { "came" };
            format!("window starts: the terminal's answers {when} in time")
        });
        let placement = match select_tier(env, forced) {
            Tier::PixelsDirect => Some(Placement::Direct),
            Tier::PixelsPlaceholder => Some(Placement::Placeholder),
            Tier::Cells => None,
        };
        let cell = env.cell.or_else(window_cell);
        let bleed = cell.map_or_else(Bleed::default, |cell| {
            crate::integrations::window_bleed(|k| std::env::var(k).ok(), cell.1)
        });
        Ok(Self {
            bleed,
            own_rows: own_rows(asked_rows().as_deref(), rows),
            size,
            font: Default::default(),
            lines: 0,
            fit: std::env::var("CELLIX_ROW_FIT").map_or(true, |fit| fit.trim() != "0"),
            files: files.filter(|files| files.on() && placement == Some(Placement::Direct)),
            desktop: false,
            under: 0,
            placement,
            cell,
            told_cell: env.cell.is_some() && env.multiplexer == cellix_term::Multiplexer::Tmux,
            answers_cell: env.cell.is_some(),
            // Zellij answers for itself, in an order that isn't measured.
            closes_cell: env.cell_closed && env.multiplexer == cellix_term::Multiplexer::None,
            pixel_mouse: env.pixel_mouse,
            // Set to 0, it leaves pastes as plain bracketed text, should paste events misbehave.
            paste_events: env.paste_events
                && std::env::var("CELLIX_PASTE_EVENTS")
                    .ok()
                    .is_none_or(|v| v != "0"),
            light: env.light,
            background: env.background,
            multiplexer: env.multiplexer,
            passthrough: env.tmux_passthrough,
            smooth: scrolling(smooth, crate::pane::over_ssh()),
            remote: crate::pane::over_ssh(),
        })
    }

    /// Turns the wheel's animation on or off, at the pace it had: turned back on over SSH,
    /// it kept the local pace and sent a round of placements every 8 ms over the link.
    fn set_smooth(&mut self, on: bool) {
        self.smooth = scrolling(on, self.remote);
    }

    /// Before there is a workspace, the guest asks for a folder. Its search
    /// box and selected folder icon need more room than a normal editor line.
    /// A workspace opens its own display with its saved row height afterwards.
    fn fit_folder_picker(&mut self) {
        if self.desktop && self.own_layout() {
            self.own_rows = Some(self.own_rows.unwrap_or_default().max(1.7));
        }
    }

    /// Whether Cellix can lay out rows and columns of its own: where a tile can stand
    /// between two lines and two columns and the terminal says where the mouse is in pixels,
    /// which is direct placement with a known cell.
    fn own_layout(&self) -> bool {
        self.placement == Some(Placement::Direct) && self.pixel_mouse && self.cell.is_some()
    }

    /// Cellix's own cell, in pixels: the terminal's, times Settings' Interface size, where
    /// it can lay out a cell of its own size. Everywhere else it's the terminal's.
    fn own_cell(&self) -> Option<(usize, usize)> {
        let (width, line) = self.cell?;
        if !self.own_layout() {
            return Some((width, line));
        }
        let scaled =
            |pixels: usize| ((pixels as f32 * self.font.scale(self.size)).round() as usize).max(2);
        Some((scaled(width), scaled(line)))
    }

    /// A column's width in pixels, where it isn't the terminal's: under another Interface
    /// size.
    fn col(&self) -> Option<usize> {
        let (width, _) = self.cell?;
        let (own, _) = self.own_cell()?;
        (own != width).then_some(own)
    }

    /// A row's height in pixels where Cellix lays out rows of its own, taller than the
    /// terminal's line, so 13 pt words have air round them whatever the terminal's line
    /// height, or of another height under another Interface size. Only where Cellix can lay
    /// out its own (`own_layout`). Everywhere else a row is a line.
    fn row(&self) -> Option<usize> {
        let (_, line) = self.cell?;
        let (_, own_line) = self.own_cell()?;
        let times = self.own_rows.unwrap_or(1.0);
        let nominal = (own_line as f32 * times).round() as usize;
        let sized = own_line != line;
        if !self.own_layout() || (!sized && nominal <= line) {
            return None;
        }
        let fits = self.fit && self.lines > 0;
        let tall = self.lines as usize * line + self.under;
        Some(match (fits, sized) {
            (true, false) => fitted_in(nominal, line + 1, tall),
            (true, true) => fitted_in(nominal, own_line, tall),
            (false, _) => nominal,
        })
    }

    /// The height words, icons and controls take their size from: the terminal's line, or
    /// Cellix's own under another Interface size.
    fn type_row(&self) -> Option<usize> {
        Some(self.own_cell()?.1)
    }

    /// Takes another Interface size, and says whether anything is laid out differently for
    /// it: on the cell tier and under tmux nothing is.
    fn set_size(&mut self, percent: u16) -> bool {
        let before = (self.own_cell(), self.row());
        self.size = percent;
        (self.own_cell(), self.row()) != before
    }

    /// Takes the terminal's lines as they are now, and in Desktop what's left under them,
    /// and says whether a row's height or what's under the rows changed with them:
    /// everything is then measured and drawn again.
    fn fit_to(&mut self, lines: u16) -> bool {
        let height = self.desktop.then(window_now).flatten();
        self.fit_in(lines, height.map_or(0, |(.., height)| height))
    }

    /// The same, in a window known to be `height` pixels high, which only Desktop goes by.
    fn fit_in(&mut self, lines: u16, height: u16) -> bool {
        let before = (self.row(), self.under);
        self.lines = lines;
        if self.desktop {
            self.under = self
                .cell
                .map_or(0, |(_, line)| desktop_under(height, lines, line));
        }
        (self.row(), self.under) != before
    }

    /// How the tiles stand past the terminal's lines: in Desktop, rows of Cellix's own take
    /// what's under its last line, the foot standing evenly in what they leave over there as
    /// it does in Ghostty's padding; elsewhere as the terminal allows.
    fn bleed(&self) -> Bleed {
        let line = self.cell.map_or(1, |(_, line)| line.max(1));
        if self.under > 0 && self.row().is_some() {
            Bleed {
                cols: 0,
                rows: (self.under / line + 1) as u16,
                padding: self.under,
            }
        } else {
            self.bleed
        }
    }

    /// The grid's size in a terminal of so many columns and lines.
    fn grid_size(&self, (cols, lines): (u16, u16)) -> (u16, u16) {
        let cols = match (self.col(), self.cell) {
            (Some(col), Some((width, _))) => rows_in(cols, width, col),
            _ => cols,
        };
        match (self.row(), self.cell) {
            (Some(row), Some((_, line))) => {
                let tall = lines as usize * line + self.under;
                (cols, (tall / row.max(1)).clamp(1, u16::MAX as usize) as u16)
            }
            _ => (cols, lines),
        }
    }

    /// The width and height of one of the grid's cells in pixels, for a press in pixels to
    /// be counted in them.
    fn grid_cell(&self) -> Option<(usize, usize)> {
        let (width, line) = self.cell?;
        Some((self.col().unwrap_or(width), self.row().unwrap_or(line)))
    }

    /// How to measure text for this display.
    fn measure(&self) -> Rc<dyn Measure> {
        match (self.placement, self.grid_cell(), self.type_row()) {
            (Some(_), Some((width, row)), Some(type_row)) => Rc::new(
                FontMeasure::for_family(width, row, &self.font.family).with_type_row(type_row),
            ),
            _ => Rc::new(CellMeasure),
        }
    }

    /// The display as a workspace's server lays its view out for it (docs/plans/
    /// server-client.md §4.2): the grid's own cell in pixels after Interface size and Row
    /// height, and how many of the lines words take their size from a row is, so the server
    /// measures as `measure` does here. What's under the last row stays the window's.
    fn wire(&self, (cols, rows): (u16, u16), wheel_lines: isize) -> cellix_wire::Display {
        use cellix_wire::{Link, Tier};
        let cell = self.grid_cell().filter(|_| self.placement.is_some());
        let rows_tall = match (cell, self.type_row()) {
            (Some((_, row)), Some(type_row)) if type_row > 0 => row as f32 / type_row as f32,
            _ => 1.0,
        };
        let pixels = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
        cellix_wire::Display {
            cols,
            rows,
            cell: cell.map(|(width, row)| (pixels(width), pixels(row))),
            scale: 1.0,
            interface_size: self.size,
            smooth: None,
            cursor_blink: None,
            notify: None,
            keyboard: None,
            motion: None,
            font: Some(self.font.clone()),
            rows_tall,
            tier: match self.placement {
                Some(Placement::Direct) => Tier::Direct,
                Some(Placement::Placeholder) => Tier::Placeholder,
                None => Tier::Cells,
            },
            light: self.light,
            background: (self.background).map(|(r, g, b)| cellix_render::Rgb(r, g, b)),
            theme: None,
            link: if self.remote {
                Link::Remote
            } else {
                Link::Local
            },
            wheel_lines: u8::try_from(wheel_lines).unwrap_or(1),
            machine: Some(crate::app::machine_name()),
            window: Some(window_id()),
        }
    }

    /// Any failure on the way to pixels lands on cells, which always work.
    fn backend(&self) -> Box<dyn Backend> {
        let pixels = self.placement.zip(self.cell).and_then(|(placement, cell)| {
            let row = self.row();
            let col = self.col();
            let type_row = self.type_row().unwrap_or(cell.1);
            let rasterizer = SoftwareRasterizer::for_family(
                col.unwrap_or(cell.0),
                row.unwrap_or(cell.1),
                &self.font.family,
            )?
            .with_type_row(type_row);
            let backend =
                PixelBackend::new(rasterizer, placement, DEFAULT_QUOTA).with_bleed(self.bleed());
            let backend = match &self.files {
                Some(files) => backend.with_files(files.clone()),
                None => backend,
            };
            let backend = match row {
                Some(row) => backend.with_own_rows(
                    cellix_term::OwnRows::new(row, cell.1)
                        .with_columns(col.unwrap_or(cell.0), cell.0),
                ),
                None => backend,
            };
            Some(match self.smooth {
                Some(smooth) => backend.with_smooth(smooth),
                None => backend,
            })
        });
        match pixels {
            Some(backend) => Box::new(backend),
            None => Box::new(CellBackend::default()),
        }
    }
}

/// Cell size from the window's pixel size, or None when the terminal reports no pixels.
/// How long the window's size has to hold still before the terminal is asked its cell size:
/// a window being dragged changes many times a second, and each question is a round trip.
const CELL_SETTLE: Duration = Duration::from_millis(200);

/// Takes a cell's size that isn't the one there was, said or guessed, and lays the grid out by it
/// at once, in a window of so many columns and `lines` as last looked at. Left to the loop's next
/// turn, a grid of another size was taken there for a window that had changed: it was asked again,
/// and with a guess and a late answer that give different grids that went round for ever, taking
/// no press. What's read with the size is still dispatched, on the new grid: so a press in it is
/// refused, and a drag let go of, as when the window changes (`Aim::relaid`), where the mouse is
/// told in `pixels`.
fn measured(
    (display, spaces): (&mut Display, &mut Workspaces),
    aim: Option<&mut Aim>,
    cell: (usize, usize),
    lines: (u16, u16),
) {
    display.cell = Some(cell);
    display.fit_to(lines.1);
    let grid = display.grid_size(lines);
    if grid != spaces.size() {
        spaces.handle(Event::Resize(grid.0, grid.1));
        // A dialog stands elsewhere now, and what's read with this was meant for it as it was.
        spaces.resized();
    }
    if aim.is_some_and(Aim::relaid) {
        spaces.let_go_of_drags();
    }
}

/// A window's columns and rows, and its width and height in pixels.
type WindowSize = (u16, u16, u16, u16);

/// Whether the window changed since it was `last` seen, which it's now seen as: its own numbers
/// say so, or something else does (`told`), such as a resize's signal or a grid laid out for
/// another size, whatever the numbers were when they were first looked at.
fn window_changed(last: &mut Option<WindowSize>, seen: Option<WindowSize>, told: bool) -> bool {
    std::mem::replace(last, seen) != seen || told
}

/// The window's columns and lines, and the size they're of where that was one look (`once`), so
/// that what's laid out and what's kept to tell a change by are the same window. Two looks with a
/// resize between them kept the new size over a grid of the old one.
fn looked(
    once: bool,
    window: impl FnOnce() -> Option<WindowSize>,
    lines: impl FnOnce() -> io::Result<(u16, u16)>,
) -> io::Result<((u16, u16), Option<WindowSize>)> {
    match once.then(window).flatten() {
        Some(seen) => Ok(((seen.0, seen.1), Some(seen))),
        None => Ok((lines()?, None)),
    }
}

/// Whether a change still to be settled (`asked`) is at once, in a window of cells that never
/// change: where nothing has been on the screen yet and the grid is by one good look (`known`).
/// Else it stays due.
fn settled_unseen(known: bool, asked: &mut Option<Instant>) -> bool {
    known && asked.take().is_some()
}

/// The window's size in cells and in pixels, as the terminal reports it, to tell when it changes.
fn window_now() -> Option<WindowSize> {
    let window = window_size().ok()?;
    Some((window.columns, window.rows, window.width, window.height))
}

fn window_cell() -> Option<(usize, usize)> {
    let window = window_size().ok()?;
    let cell = (
        window.width as usize / window.columns.max(1) as usize,
        window.height as usize / window.rows.max(1) as usize,
    );
    (cell.0 > 0 && cell.1 > 0).then_some(cell)
}

#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum QuitResult {
    #[default]
    Idle,
    Pending,
    Cancelled,
    Stopped,
    Kept,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize)]
struct DesktopState {
    compass: bool,
    can_keep: bool,
    has_jobs: bool,
    dirty: bool,
    quit_result: QuitResult,
}

#[derive(Default)]
struct DesktopQuit {
    previous: Option<DesktopState>,
    pending_keep: Option<bool>,
    result: QuitResult,
}

impl DesktopQuit {
    /// Desktop alone reserves CSI 113;8u and 107;8u. Never pass either to the
    /// active PTY, even if a dialog prevents us from acting on the request.
    fn intercept(&mut self, spaces: &mut Workspaces, event: &ct::Event, ready: bool) -> bool {
        let ct::Event::Key(key) = event else {
            return false;
        };
        if key.modifiers != (KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT) {
            return false;
        }
        let keep = match key.code {
            KeyCode::Char('q' | 'Q') => false,
            KeyCode::Char('k' | 'K') => true,
            _ => return false,
        };
        if ready && key.kind == KeyEventKind::Press && self.pending_keep.is_none() && !spaces.quit {
            // Even two consecutive refusals each need an acknowledgement.
            self.previous = None;
            self.result = if spaces.request_desktop_quit(keep) {
                self.pending_keep = Some(keep);
                QuitResult::Pending
            } else {
                QuitResult::Cancelled
            };
        }
        true
    }

    fn sync(&mut self, out: &mut impl Write, spaces: &mut Workspaces) -> io::Result<()> {
        if let Some(keep) = self.pending_keep {
            if spaces.quit {
                self.result = if keep {
                    QuitResult::Kept
                } else {
                    QuitResult::Stopped
                };
                self.pending_keep = None;
            } else if !spaces.list.is_empty() && !spaces.space().asking() {
                spaces.space_mut().cancel_desktop_quit();
                self.pending_keep = None;
                self.result = QuitResult::Cancelled;
            }
        }
        let (can_keep, has_jobs, dirty) = if spaces.list.len() == 1 {
            spaces.space().desktop_work()
        } else {
            (false, false, false)
        };
        let state = DesktopState {
            compass: spaces
                .layer
                .as_ref()
                .is_some_and(|l| l.tab == crate::above::Tab::Projects),
            can_keep,
            has_jobs,
            dirty,
            quit_result: self.result,
        };
        if self.previous != Some(state) {
            write!(
                out,
                "\x1b]777;cellix;1;state;{}\x1b\\",
                serde_json::to_string(&state)?
            )?;
            out.flush()?;
            self.previous = Some(state);
        }
        Ok(())
    }
}

/// Mirror the client's inbox even when its PTY is hidden. Send only changes
/// and never include the underlying prompt, command line, or comment body.
#[derive(Default)]
struct DesktopInbox {
    previous: Option<Vec<crate::inbox::Waiting>>,
}

impl DesktopInbox {
    fn sync(
        &mut self,
        out: &mut impl Write,
        items: &[crate::inbox::Waiting],
        announce: Option<&[String]>,
    ) -> io::Result<()> {
        use std::hash::{Hash, Hasher};
        let items = cellix_components::want::listed(items, |item| item.kind.needs_you());
        if (self.previous.as_ref()).is_some_and(|sent| sent.iter().eq(items.iter().copied())) {
            return Ok(());
        }
        let now = Instant::now();
        let rows: Vec<_>=items.iter().map(|item|{
            let mut id=std::collections::hash_map::DefaultHasher::new();
            item.key.hash(&mut id);
            let title:String=item.title.chars().filter(|c|!c.is_control()).take(160).collect();
            serde_json::json!({"id":format!("{:016x}",id.finish()),"title":title,"kind":format!("{:?}",item.kind),"needs":item.kind.needs_you(),"announce":announce.map(|keys| keys.contains(&item.key)),"age":now.saturating_duration_since(item.since).as_secs()})
        }).collect();
        write!(
            out,
            "\x1b]777;cellix;1;inbox;{}\x1b\\",
            serde_json::to_string(&rows)?
        )?;
        out.flush()?;
        self.previous = Some(items.into_iter().cloned().collect());
        Ok(())
    }
}

#[test]
fn desktop_inbox_updates_and_clears_without_repeating_prompts() {
    use crate::inbox::{Kind, Target, Waiting};
    let mut inbox = DesktopInbox::default();
    let mut bytes = Vec::new();
    let item = Waiting {
        occurrence: 0,
        key: "secret-key".into(),
        kind: Kind::Permission,
        target: Target::Session("codex".into()),
        title: "Codex asks\x07".into(),
        detail: "secret-body".into(),
        since: Instant::now(),
    };
    inbox
        .sync(&mut bytes, std::slice::from_ref(&item), None)
        .unwrap();
    let first = bytes.clone();
    inbox.sync(&mut bytes, &[item], None).unwrap();
    assert_eq!(bytes, first);
    inbox.sync(&mut bytes, &[], None).unwrap();
    let wire = String::from_utf8(bytes).unwrap();
    assert!(
        wire.contains("Codex asks") && wire.contains("\"needs\":true") && wire.contains("inbox;[]")
    );
    assert!(!wire.contains("secret") && !wire.contains('\x07'));
}

/// Show Open Workspace before starting any editor, background work or broker.
fn desktop_pick(
    root: PathBuf,
    home: Option<PathBuf>,
    theme: &str,
) -> io::Result<Option<crate::folders::Chosen>> {
    use crate::folders::{Chosen, Picker};
    use crate::palette::{Press, pasted_path};
    use crate::theme::Theme;

    // Check existing brokers passively while the terminal answers its probes.
    // A stale broker must never hold up browsing.
    #[cfg(unix)]
    let inventory = {
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = send.send(crate::hold::desktop_sessions().unwrap_or_default());
        });
        receive
    };
    let mut display = Display::start(&root, true)?;
    display.fit_folder_picker();
    let theme = Theme::named(Some(if theme == "auto" && display.light == Some(true) {
        "light"
    } else {
        theme
    }));
    let mut out = io::stdout();
    let pixel_mouse = display.pixel_mouse && display.placement.is_some() && display.cell.is_some();
    if pixel_mouse {
        write!(out, "\x1b[?1016h")?;
    }
    let mut replies = cellix_term::Replies::default();
    if let Some(owed) = cellix_term::owed() {
        replies.owe(owed);
    }
    let mut osc = Osc::new(false);
    let mut hover = None;
    let mut error = None;
    let mut first = true;
    let screen_text = std::env::var_os("CELLIX_SCREEN_TEXT").map(PathBuf::from);
    display.fit_to(size()?.1);
    let mut backend = display.backend();
    let mut measure = display.measure();
    #[cfg(unix)]
    let sessions = inventory
        .recv_timeout(Duration::from_millis(75))
        .unwrap_or_default();
    #[cfg(not(unix))]
    let sessions = Vec::new();
    let mut palette = Picker::browsing(root, home, sessions).palette();
    loop {
        let lines = size()?;
        if display.fit_to(lines.1) {
            backend = display.backend();
            measure = display.measure();
        }
        let (width, height) = display.grid_size(lines);
        let mut grid = Grid::new(width, height, theme.text);
        grid.roomy = crate::measures::roomy(measure.as_ref());
        grid.row_air = (measure.row_air() * 100.).round() as u16;
        let screen = grid.area();
        let area = palette.shown(screen);
        grid.label(area.x + 2, 1, "Open Folder", theme.text, area.right());
        if area.w > 30 {
            grid.label_right(area.right() - 2, 1, "Esc cancels", theme.gutter, 85);
        }
        palette.draw_on(&mut grid, screen, hover, (&*measure, &theme));
        if let Some(why) = error.as_deref() {
            grid.label(area.x + 2, area.bottom() + 1, why, theme.text, width);
        }
        backend.set_lines(lines.1);
        backend.present(&grid, &mut out)?;
        if let Some(path) = &screen_text {
            display.write_screen(path, &grid, &[]);
        }
        if first {
            write!(out, "\x1b]777;cellix;1;picker\x1b\\")?;
            out.flush()?;
            first = false;
        }
        // Till there's something to read, or an answer whose end hasn't come is given up.
        let mut given = loop {
            let now = Instant::now();
            let until = ends(&osc, &replies, now);
            if look(no_later(Duration::from_secs(1), until, now))? {
                break None;
            }
            if STOPPED.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let now = Instant::now();
            if ends(&osc, &replies, now).is_some_and(|until| until <= now) {
                break Some(give_up(&mut osc, &mut replies, &mut Vec::new(), now));
            }
        };
        let started = Instant::now();
        let pixels = display.grid_cell().filter(|_| pixel_mouse);
        loop {
            let (events, more) = match given.take() {
                Some(events) => (events, false),
                None => read_events(&mut osc, &mut replies, &mut Vec::new(), None, false)?,
            };
            for event in events {
                let Some(event) = translate(event, pixels) else {
                    continue;
                };
                match event {
                    Event::Key(key)
                        if key.key == Key::Esc
                            || key.mods.ctrl
                                && (matches!(key.key, Key::Char('q' | 'Q' | 'c'))
                                    || key.mods.alt
                                        && key.mods.shift
                                        && matches!(key.key, Key::Char('k' | 'K'))) =>
                    {
                        return Ok(None);
                    }
                    Event::Key(key) if key.key == Key::Enter => {}
                    Event::Key(key) => {
                        error = None;
                        if !palette.navigate(key.key) && palette.key(key) {
                            palette.refresh();
                        }
                        continue;
                    }
                    Event::Paste(text) => {
                        error = None;
                        palette.insert(&pasted_path(&text));
                        palette.refresh();
                        continue;
                    }
                    Event::Mouse(mouse) => {
                        hover = Some((mouse.x, mouse.fine_y));
                        match mouse.kind {
                            MouseKind::Left => match palette.press(screen, mouse, &*measure) {
                                Press::Outside => return Ok(None),
                                Press::Stay => continue,
                                Press::Pick => {}
                            },
                            MouseKind::ScrollUp => {
                                palette.wheel(-1);
                                continue;
                            }
                            MouseKind::ScrollDown => {
                                palette.wheel(1);
                                continue;
                            }
                            _ => continue,
                        }
                    }
                    _ => continue,
                }
                let chosen = match palette.folder_item().and_then(Chosen::open) {
                    Ok(chosen) => chosen,
                    Err(why) => {
                        error = Some(why);
                        continue;
                    }
                };
                let Some(path) = chosen
                    .path
                    .to_str()
                    .filter(|s| !s.chars().any(char::is_control))
                else {
                    error = Some("Choose a folder with a readable name".to_string());
                    continue;
                };
                if pixel_mouse {
                    write!(out, "\x1b[?1016l")?;
                }
                let mut report = String::from("\x1b]777;cellix;1;folder;");
                for byte in path.bytes() {
                    use std::fmt::Write;
                    write!(report, "{byte:02x}").unwrap();
                }
                write!(out, "{report}\x1b\\")?;
                out.flush()?;
                return Ok(Some(chosen));
            }
            if !more || started.elapsed() >= INPUT_SLICE {
                break;
            }
        }
    }
}

/// What the command line asked for.
#[derive(Debug, Default)]
pub struct Options {
    pub paths: Vec<PathBuf>,
    /// Theme supplied by the desktop window, scoped to this client.
    pub desktop: Option<String>,
    /// Ask for the project on this machine before starting its client.
    pub desktop_pick: bool,
    /// Require the same broker on reconnect. Never start or take over another one.
    pub runtime: Option<String>,
    /// Behave as `$VISUAL`: write review comments into the file before exiting.
    pub wait: bool,
}

/// Opens the requested files and runs until the user quits.
pub fn run(options: Options) -> io::Result<()> {
    let mut paths = options.paths;
    // Before a screen is opened or a server asked, and all of them before the first is opened.
    // Each by its own name and by what it leads to, which is what's opened.
    if options.wait {
        for path in paths.iter_mut().filter(|p| p.is_file()) {
            let target = dunce::canonicalize(&*path)?;
            // Comments name their file in words, where two such names could be one.
            if target.to_str().is_none() {
                return Err(io::Error::other(format!(
                    "--wait can't hand back {}: its name isn't text",
                    target.display()
                )));
            }
            if !crate::app::is_text(path) || !crate::app::is_text(&target) {
                let name = path.display();
                return Err(io::Error::other(format!(
                    "--wait hands back text files; open {name} with: cellix {name}"
                )));
            }
            *path = target;
        }
    }
    let named = paths.iter().find(|p| p.is_dir()).cloned();
    let root = dunce::canonicalize(named.clone().map_or_else(std::env::current_dir, Ok)?)?;
    // Started at home with nothing named, there's no project here: what's running on the
    // machine comes first, if anything is.
    let home = std::env::var_os("HOME").and_then(|h| dunce::canonicalize(h).ok());
    let desktop = options.desktop.is_some();
    // Desktop's window says so as it attaches, so a terminal's Cellix quitting can tell the
    // person their agents are also on screen in Desktop.
    #[cfg(unix)]
    if desktop {
        cellix_agent::route::mark_desktop();
    }
    let away =
        !desktop && named.is_none() && paths.is_empty() && home.as_deref() == Some(root.as_path());
    let left: Left = Default::default();
    catch_stops(left.clone());
    let _session = Session::start()?;
    // The starting directory is a place to browse, never a workspace to open
    // while waiting for the person to decide. Keep this same terminal throughout.
    let mut root = root;
    let mut survey = false;
    let mut note = None;
    if options.desktop_pick {
        let theme = options
            .desktop
            .as_deref()
            .ok_or(io::ErrorKind::InvalidInput)?;
        let Some(chosen) = desktop_pick(root, home, theme)? else {
            execute!(io::stdout(), Print("\x1b]777;cellix;1;cancelled\x1b\\"))?;
            return Ok(());
        };
        root = chosen.path;
        survey = chosen.survey;
        note = chosen.note;
    }
    #[cfg(unix)]
    let preparing = if !desktop && !away && !options.wait && Held::chosen() == Held::Process {
        crate::server::Preparing::start(&root)
    } else {
        None
    };
    // The window as last seen, from before anything of it is measured: a change while the
    // workspaces are opened, whose signal nobody heard, is one all the same.
    let mut window = window_now();
    let mut display = Display::start(&root, desktop)?;
    // A stop the loop can't see to clears the tiles the terminal hasn't taken as well.
    if let (Some(folder), Ok(mut left)) = (
        display.files.as_ref().and_then(TileFiles::folder),
        left.lock(),
    ) {
        left.paths.push(folder);
    }
    display.fit_to(size()?.1);
    let mut backend = display.backend();
    // Counted, for `CELLIX_PROF`: an addition a write, whether or not it's on.
    let mut out = crate::prof::Counted::new(io::stdout());
    let mut slow = crate::slow::Log::start();
    let mut phases = crate::slow::Phases::default();
    let mut prof = crate::prof::Prof::start();
    // Why the next frame is drawn, for the counters.
    let mut causes = Causes::default();
    causes.add(Cause::Resize);
    let mut last_present = Instant::now();
    // A frame presented while keys were waiting: acknowledged once they've gone.
    // The last draw isn't on the screen, or not all of it: it goes once no scroll is under way,
    // however that ended.
    let mut owed = false;
    // Only the direct tier moves by less than a line, so elsewhere a notch stays short.
    let wheel_lines = if display.placement == Some(Placement::Direct) {
        3
    } else {
        1
    };
    let look = Rc::new(std::cell::RefCell::new(Look {
        #[cfg(unix)]
        preparing,
        measure: display.measure(),
        wheel_lines,
        light: display.light,
        background: display.background,
        wire: display.wire(display.grid_size(size()?), wheel_lines),
    }));
    let wait = options.wait;
    #[cfg(not(unix))]
    let embedded = if let Some(theme) = options.desktop {
        if options.runtime.is_some() {
            return Err(io::Error::other("persistent broker unavailable"));
        }
        let mut app = App::new(root.clone(), display.grid_size(size()?));
        app.use_desktop(theme);
        Some((
            finish_workspace(app, &look.borrow(), &left, false, None),
            "0".repeat(32),
        ))
    } else {
        None
    };
    #[cfg(unix)]
    let embedded = if let Some(theme) = options.desktop {
        let mut app = App::new(root.clone(), display.grid_size(size()?));
        let modes = (false, app.agents_may_start(), false);
        let (server, took) = cellix_agent::attach_runtime(
            &root,
            app.comments.clone(),
            modes,
            options.runtime.as_deref(),
            || crate::broker::launch(&root),
        )?;
        // A pre-Desktop broker can serve an explicit open. Never persist it or
        // turn a failed identity-bound reconnect into a new workspace.
        let id = match server.runtime() {
            Some(id) => id.to_owned(),
            None if options.runtime.is_none() => "0".repeat(32),
            None => return Err(io::Error::other("broker lacks desktop support")),
        };
        // Desktop bypasses Workspaces::open. Record the path for passive discovery
        // without asking a future terminal window to reopen it.
        crate::hold::mark_project(&root);
        app.use_desktop(theme);
        let workspace = finish_workspace(
            app,
            &look.borrow(),
            &left,
            false,
            Some((Some(server), took)),
        );
        Some((workspace, id))
    } else {
        None
    };
    let starting = (look.clone(), left.clone());
    let start = Box::new(move |root: PathBuf, size: (u16, u16)| {
        start_workspace(
            root,
            size,
            (&mut starting.0.borrow_mut(), &starting.1),
            wait,
        )
    });
    let mut spaces = Workspaces::new(
        display.grid_size(size()?),
        crate::app::machine_name(),
        start,
    );
    spaces.watch_machine();
    spaces.bar = !wait && !desktop;
    let mut desktop_inbox = DesktopInbox::default();
    let mut desktop_quit = DesktopQuit::default();
    let mut desktop_ready = embedded.map(|(mut workspace, id)| {
        if survey {
            workspace
                .space
                .run(cellix_input::Command::SetupProjectHarness);
        }
        if let Some(note) = note {
            workspace.space.say(note);
        }
        spaces.list.push(workspace);
        id
    });
    if away {
        spaces.open_running();
        spaces.choosing = !spaces.list.is_empty();
    }
    if spaces.list.is_empty() {
        spaces.open(root);
        for path in paths.iter().filter(|p| p.is_file()) {
            let path = dunce::canonicalize(path)?;
            spaces.space_mut().open(&path)?;
            // Asked for by name, it has the keyboard, whatever the side pane has.
            spaces.space_mut().keep_keys_in_file();
            if wait {
                spaces.space_mut().set_wait_file(path);
            }
        }
        // What else is running on the machine is a click away, as in tmux, unless Cellix is
        // only here to edit a file for another program.
        if !wait {
            spaces.open_running();
        }
    }
    // Where the keyboard starts, before the first frame: in the agent in front of an open pane,
    // so the cursor its prompt draws is where typing goes.
    spaces.follow_keys();
    // Whole cells can't place a caret in proportional text, so ask for pixels where that's
    // on offer. It's only used with a known cell size to divide by.
    let pixel_mouse = display.pixel_mouse && display.placement.is_some() && display.cell.is_some();
    if pixel_mouse {
        crate::input_trace::note(|| "window asks for the mouse in pixels".into());
        write!(out, "\x1b[?1016h")?;
    }
    // Under rows of Cellix's own a press is so many of those down, not so many lines.
    // And so many of Cellix's own columns across, under another Interface size.
    let placing = |display: &Display| Placing {
        cell: display.grid_cell().filter(|_| pixel_mouse),
        row: display.row(),
    };
    let mut aim = Aim::new(placing(&display));
    // A paste then says what the clipboard holds, so a picture can come over SSH as well as
    // text: OSC 52 carries only text.
    if display.paste_events {
        write!(out, "{}", cellix_term::clipboard::PASTE_EVENTS_ON)?;
    }
    let mut osc = Osc::new(display.paste_events);
    // The terminal's answers that come after their questions' waits, never keys.
    let mut replies = cellix_term::Replies::default();
    // The colour it's asked while the window runs, with no wait of its own.
    let mut asked = crate::asked::AskedColour::new(display.multiplexer, display.passthrough);
    let mut clipboard = cellix_term::clipboard::Reader::default();
    // Whether the read under way is of files copied on the terminal's machine, which over SSH
    // are read by their list, since their paths there aren't paths here.
    let mut reading_files = false;
    let remote = crate::pane::over_ssh();
    let mut redraw = true;
    // Whether the acknowledgement held waits for the rest of an input (`unfinished`).
    let mut half_read = false;
    // Since when an Esc is held that may be an answer's start, with what was read before it gone.
    let mut held_since: Option<Instant> = None;
    let mut shape = None;
    // A paste on Windows that the console handed over in parts.
    let mut pasting = Pasting::default();
    // When the tick is due, and whether it has anything to draw.
    let mut pace = crate::pace::Pace::new(Instant::now());
    // When a key last came or anything last changed, which sets how often sessions are read.
    let mut lively = Instant::now();
    let mut shown: Option<Grid> = None;
    // When something on screen turns, when its next step is due.
    let mut turning: Option<Instant> = None;
    // When the caret shown comes to the other half of its blink, on the pixel tiers.
    let mut blinking: Option<Instant> = None;
    // How far below its own place each row at the foot was last drawn. See `on_the_foot`.
    let mut foot: Vec<usize> = Vec::new();
    let ghostty = std::env::var("TERM").is_ok_and(|t| t.contains("ghostty"));
    // A session on screen wakes the loop as it prints, where the keyboard is a descriptor to
    // wait on beside a pipe: crossterm reads the terminal from standard input when that's
    // one. Elsewhere, and on Windows, the loop looks at the sessions every few milliseconds.
    #[cfg(unix)]
    let woken = {
        use std::io::IsTerminal;
        io::stdin().is_terminal() && crate::wake::start().is_ok()
    };
    #[cfg(not(unix))]
    let woken = false;
    // And so does every answer a thread here hands it, the language servers' and agents'.
    if woken {
        cellix_lang::wake_with(crate::wake::poke);
        cellix_agent::wake_with(crate::wake::poke);
    }
    // Where the screen is also written as text, for the harness: its terminal gets pictures,
    // and the tour has to know a scene reached its surface before taking one of it.
    let screen_text = std::env::var_os("CELLIX_SCREEN_TEXT").map(PathBuf::from);
    // What's still to come in for the screen, as last written beside its text.
    let mut settling_said: Option<String> = None;
    // What the terminal is decides which notification sequence it reads.
    let notice =
        cellix_term::Notice::for_terminal(&cellix_term::terminal_names(|n| std::env::var(n).ok()));
    let inside_tmux = display.multiplexer == cellix_term::Multiplexer::Tmux;
    // What the terminal is asked of its cells' size, once the window has changed.
    let asks_cell = display.placement.is_some() && !display.told_cell && display.answers_cell;
    let mut asked_cell = crate::asked::AskedCell::new(asks_cell, display.closes_cell);
    // Whether anything has been written to the screen since the window opened, ever: unlike
    // `shown`, which goes with each new grid, workspace or colour.
    let mut presented_yet = false;
    let mut opening = Opening::default();
    // The rows' height as last laid out, to tell when Settings asks for another.
    let mut own_rows_before = display.own_rows;
    // The loop's errors still come back, but only after what Quit does: a console closing
    // under Cellix can fail its last frame.
    #[allow(clippy::redundant_closure_call)]
    let ended = (|| -> io::Result<()> {
        // Lays everything out by a cell of another size than it was, said or guessed.
        macro_rules! lay_out_by {
            ($cell:expr, $lines:expr) => {
                if let Some(cell) = $cell
                    && display.placement.is_some()
                    && !display.told_cell
                    && display.cell != Some(cell)
                {
                    let aim = pixel_mouse.then_some(&mut aim);
                    measured((&mut display, &mut spaces), aim, cell, $lines);
                    backend = display.backend();
                    let measure = display.measure();
                    look.borrow_mut().measure = measure.clone();
                    let wire = display.wire(spaces.size(), wheel_lines);
                    look.borrow_mut().wire = wire.clone();
                    for workspace in &mut spaces.list {
                        workspace.space.set_measure(measure.clone());
                        workspace.space.set_display(&wire);
                    }
                    backend.invalidate();
                    shown = None;
                    redraw = true;
                    causes.add(Cause::Resize);
                }
            };
        }
        loop {
            if let Some(prof) = &mut prof {
                prof.wake();
                prof.written(out.total());
                prof.worked(backend.take_work());
                prof.flush(Instant::now());
            }
            // Quit while input was taken, the last workspace is gone, and what follows asks the
            // one in front for things: a quit with nothing to ask panicked here, out of sight
            // on the screen it was leaving, and ended Cellix with 101.
            if spaces.quit || STOPPED.load(Ordering::Relaxed) {
                break;
            }
            #[cfg(unix)]
            if desktop
                && spaces.list.iter().any(|w| {
                    w.server
                        .as_ref()
                        .is_none_or(cellix_agent::Server::broker_gone)
                })
            {
                return Err(io::Error::other("desktop broker unavailable"));
            }
            // Polled as well as signalled: a resize during slow startup is otherwise lost.
            let (lines, once) = looked(display.desktop, window_now, size)?;
            let refit = match once {
                Some((.., height)) => display.fit_in(lines.1, height),
                None => display.fit_to(lines.1),
            };
            if refit {
                // Rows of another height hold these lines with less left over.
                backend = display.backend();
                let measure = display.measure();
                look.borrow_mut().measure = measure.clone();
                let wire = display.wire(spaces.size(), wheel_lines);
                look.borrow_mut().wire = wire.clone();
                for workspace in &mut spaces.list {
                    workspace.space.set_measure(measure.clone());
                    workspace.space.set_display(&wire);
                }
                backend.invalidate();
                shown = None;
                redraw = true;
                causes.add(Cause::Resize);
            }
            let now = display.grid_size(lines);
            let regrid = now != spaces.size();
            if regrid {
                spaces.handle(Event::Resize(now.0, now.1));
                // The cell's size is asked of the terminal once the window has settled. The
                // window's pixels over its cells was taken at once here, and is a guess:
                // padding, or a tab bar the terminal counts, made each row two or three
                // pixels taller than it is, and a press in pixels then landed three or four
                // lines above the pointer, low in the window.
                asked_cell.changed(Instant::now() + CELL_SETTLE);
                backend.invalidate();
                redraw = true;
                causes.add(Cause::Resize);
            }
            // Its pixels can change with its cells as they were: a font size that keeps the
            // grid, a move to a display of another density, a size passed on late over SSH.
            // In Desktop a look that failed is kept as that: one made since is of another moment
            // than the lines are.
            let seen = if display.desktop { once } else { window_now() };
            if window_changed(&mut window, seen, regrid) {
                asked_cell.changed(Instant::now() + CELL_SETTLE);
                crate::input_trace::note(|| "window changed: no press is taken".into());
                if pixel_mouse && aim.change() {
                    spaces.let_go_of_drags();
                }
                opening.changed(Instant::now());
            }
            // Desktop's cells never change, and the grid is laid out for the window as it was just
            // seen: before anything has been on the screen there's nothing more to settle, and
            // nothing there to have pressed. Left open, the first frame looked finished and
            // refused the first press on it (to-do #341). That frame has still to be shown and
            // acknowledged, and a change after it is settled as any other.
            let known = once.is_some() && !presented_yet;
            if display.desktop && settled_unseen(known, &mut asked_cell.due) && aim.settled() {
                crate::input_trace::note(|| "window is settled before its first frame".into());
                redraw = true;
            }
            // A transfer can have ended by its time, with nothing read since.
            osc.transfer_on = spaces.space().transfer_waiting();
            let cell = asked_cell.due(&mut out, Instant::now(), clear_for_a_size(&osc))?;
            if !asked_cell.owes() {
                replies.cell_heard();
            } else if cell.asked
                && let Some(until) = asked_cell.out()
            {
                replies.asked_cell(until);
            }
            if cell.asked {
                crate::input_trace::note(|| "window asks its cell".into());
            }
            if cell.guess {
                lay_out_by!(window_cell(), lines);
            }
            // Said, guessed, or as it was, where there's no telling or it isn't asked: what's
            // painted from here is what a press is aimed at, so it's painted though nothing came
            // out different.
            if cell.settles && aim.settled() {
                crate::input_trace::note(|| "window knows its cells again".into());
                redraw = true;
            }
            let now = Instant::now();
            let clear = !inside_an_input(&osc, &replies) && !replies.underway(now);
            if asked.due(&mut out, now, clear)?
                && let Some(until) = asked.until(now)
            {
                replies.asked(until);
            }
            if spaces.take_switched() {
                // Another workspace is in front: none of what's on screen can be kept.
                backend.invalidate();
                shown = None;
                redraw = true;
                causes.add(Cause::Resize);
            }
            if let Some(on) = spaces.space_mut().take_smooth_change() {
                display.set_smooth(on);
                backend = display.backend();
                redraw = true;
                causes.add(Cause::Resize);
            }
            let resized = spaces.space_mut().take_interface_size_change();
            let mut sized = resized.is_some_and(|percent| display.set_size(percent));
            if let Some(font) = spaces.space_mut().take_font_change()
                && display.font != font
            {
                display.font = font;
                sized = true;
            }
            if resized.is_some() && !display.own_layout() {
                // Under tmux and on cells the terminal draws the cells, at its size.
                spaces
                    .space_mut()
                    .say("Here the terminal's own zoom sizes everything: Cmd or Ctrl with +");
            }
            if let Some(times) = spaces.space_mut().take_row_height_change() {
                display.own_rows = own_rows(asked_rows().as_deref(), times);
            }
            if sized || display.own_rows != own_rows_before {
                // Rows or cells of another size: everything is measured and drawn again, in
                // a grid of as many of them as the window holds.
                own_rows_before = display.own_rows;
                backend = display.backend();
                let measure = display.measure();
                look.borrow_mut().measure = measure.clone();
                let wire = display.wire(display.grid_size(lines), wheel_lines);
                look.borrow_mut().wire = wire.clone();
                spaces.resize_display(measure, wire);
                backend.invalidate();
                shown = None;
                redraw = true;
                causes.add(Cause::Resize);
            }
            // Beside the screen's text, what's still to come in for it, as the page's spelling,
            // for whoever reads the text to wait for: the marks come a moment after the page.
            if let Some(path) = &screen_text {
                let settling = spaces.space().settling().join("\n");
                if settling_said.as_deref() != Some(settling.as_str()) {
                    let _ = std::fs::write(path.with_extension("settling"), &settling);
                    settling_said = Some(settling);
                }
            }
            if owed && backend.gliding().is_none() && !redraw {
                redraw = true;
                causes.add(Cause::Scroll);
            }
            // The keys, the servers and the ticks go on while the first frame waits.
            let opens = opening.waits(aim.open(), asked_cell.due, Instant::now());
            let frame = if opens.is_some() {
                Frame::Same
            } else {
                frame_now(redraw, turning, shown.is_some(), Instant::now())
            };
            if let (Frame::Step, Some(grid)) = (frame, shown.as_mut()) {
                // Nothing but a spinner's step: the frame shown, a step on, and nothing laid
                // out or drawn again. Under a glide the step waits for the glide's frames.
                if backend.gliding().is_none() {
                    let now = cellix_render::spinner::clock();
                    grid.turn_to(cellix_render::spinner::step_at(now));
                    backend.present(grid, &mut out)?;
                    out.flush()?;
                }
                turning = next_turn(grid, Instant::now());
            }
            // Only the caret's blink due: the frame shown, in its other half, as a spinner's
            // step is. Its row's two tiles are in the terminal after the first time round,
            // so this sends a placement.
            let blinked = frame != Frame::Whole && blinking.is_some_and(|at| Instant::now() >= at);
            if let (true, Some(grid)) = (blinked, shown.as_mut()) {
                if backend.gliding().is_none() {
                    grid.blink_to(spaces.space().blink_shown());
                    let mark = out.total();
                    backend.present(grid, &mut out)?;
                    out.flush()?;
                    if let Some(prof) = &mut prof {
                        prof.presented(out.total() - mark);
                    }
                }
                blinking = spaces.space().next_blink(grid);
            }
            if frame == Frame::Whole
                && matches!(spaces.space(), Space::Remote(remote) if !remote.frame_fits())
            {
                // Leave the last screen up until the frame at the new size arrives.
                crate::input_trace::note(|| {
                    format!("window waits for a frame at {:?}", spaces.size())
                });
                turning = None;
                blinking = None;
                redraw = false;
            } else if frame == Frame::Whole {
                if !presented_yet {
                    crate::input_trace::note(|| "window draws its first frame".into());
                }
                let (width, height) = spaces.size();
                let mut grid = Grid::new(width, height, spaces.space().background());
                let started = Instant::now();
                spaces.draw(&mut grid);
                if matches!(spaces.space(), Space::Remote(_)) {
                    // The server keeps animation steady. The window owns the clock.
                    grid.turn_to(cellix_render::spinner::step_at(
                        cellix_render::spinner::clock(),
                    ));
                    if !spaces.space().measure().in_cells() {
                        grid.blink_to(spaces.space().blink_shown());
                    }
                }
                phases.draw = started.elapsed();
                if let Some(prof) = &mut prof {
                    prof.drew(causes);
                    prof.took(Phase::Draw, phases.draw);
                }
                causes = Causes::default();
                pace.drew(spaces.tick_mark());
                pace.framed(Instant::now());
                let started = Instant::now();
                if let (Some((area, rows)), Some(from)) = (spaces.space_mut().take_scroll(), &shown)
                {
                    backend.scroll(from, &grid, area, rows, &mut out)?;
                }
                let (mark, begun) = (out.total(), Instant::now());
                backend.set_lines(lines.1);
                let presented = put_up(&mut *backend, &grid, &mut out, last_present.elapsed())?;
                if presented {
                    presented_yet = true;
                    opening.over = true;
                    aim.painted(placing(&display));
                    crate::input_trace::note(|| {
                        format!(
                            "window drew {} bytes in {} ms",
                            out.total() - mark,
                            begun.elapsed().as_millis()
                        )
                    });
                    if let Some(id) = desktop_ready.take() {
                        write!(out, "\x1b]777;cellix;1;ready;{id}\x1b\\")?;
                        out.flush()?;
                        desktop_quit.sync(&mut out, &mut spaces)?;
                    }

                    if let Some(prof) = &mut prof {
                        prof.presented(out.total() - mark);
                    }
                    last_present = Instant::now();
                }
                phases.present = started.elapsed();
                if let Some(prof) = &mut prof {
                    prof.took(Phase::Present, phases.present);
                }
                slow.note(&phases);
                phases = crate::slow::Phases::default();
                foot = backend.foot_drops(grid.height(), grid.foot);
                turning = next_turn(&grid, Instant::now());
                blinking = spaces.space().next_blink(&grid);
                if let Some(path) = &screen_text {
                    display.write_screen(path, &grid, &foot);
                }
                shown = Some(grid);
                if let Some(text) = spaces.space_mut().take_clipboard() {
                    let encoded = base64::engine::general_purpose::STANDARD.encode(text);
                    write!(out, "\x1b]52;c;{encoded}\x07")?;
                }
                for packet in spaces.space_mut().take_terminal() {
                    out.write_all(packet.as_bytes())?;
                }
                // The terminal's own idea of the pointer drifts, so it's told each time.
                let pointer = spaces.pointer();
                if shape != Some(pointer) {
                    write!(out, "\x1b]22;{pointer}\x1b\\")?;
                    shape = Some(pointer);
                }
                out.flush()?;
                // On the screen now, it's acknowledged after any keys already waiting, which
                // were decided under the screen before this one (Codex's final recheck, 4).
                let frame = seen_now(&mut spaces, presented, backend.gliding().is_some());
                owed = frame.is_none();
                if let Some(frame) = frame {
                    // A look that fails counts as keys waiting (Codex's recheck of ad643bff, 1).
                    let waiting = ct::poll(LOOK).unwrap_or(true);
                    half_read = unfinished().is_some() || held_back(&osc, &replies);
                    let waiting = waiting || half_read;
                    let after = if waiting {
                        " after the keys waiting"
                    } else {
                        ""
                    };
                    crate::input_trace::note(|| {
                        let number = frame.workspace.map_or(0, |(_, number)| number);
                        format!("window presented frame {number} at {width}x{height}, acked{after}")
                    });
                    spaces.hold(frame);
                    aim.hold();
                    if !waiting {
                        spaces.acknowledge_held();
                        aim.acknowledged();
                    }
                    // None waiting: a dialog it presented stands seen from now, and input
                    // typed before it showed can't come after that (claude-5 on #138, f).
                    if !waiting {
                        spaces.no_input_waiting();
                    }
                }
                redraw = false;
            }
            if spaces.quit || STOPPED.load(Ordering::Relaxed) {
                break;
            }
            // Woken by what's on screen as it prints, by every answer it waits on, and by a
            // resize, the loop looks only when something is due: the tick, a spinner's step,
            // a frame of output, or what `soon` says is timed.
            let rest = if woken || spaces.space().transfer_waiting() {
                if spaces.soon() || spaces.space().transfer_waiting() {
                    POLL
                } else {
                    IDLE
                }
            } else if spaces.list.iter().any(|w| w.space.has_session()) {
                session_wait(lively.elapsed())
            } else {
                POLL
            };
            // And no longer than the tick, which runs on its time.
            let now = Instant::now();
            let mut wait = wait_for(rest, backend.gliding(), turning, now);
            // A blink just shown has the tick run as this wait ends, at the next half or the
            // next key: waiting for the tick on its own time as well woke the loop twice a
            // half, the tick a moment after each blink.
            if !blinked {
                wait = wait.min(pace.until_tick(now));
            }
            // A program's synchronized update left open is ended when its time is up, the
            // terminal is asked its cell's size once the window has settled, and a state
            // window's question is drawn again once its dimmed button can be pressed.
            let woke_state = spaces.state_wake();
            // An Esc read last of all is held a moment, and nothing more may come to wake this.
            let esc = ct::lone_esc();
            let cell = asked_cell.wake(clear_for_a_size(&osc));
            let asks = asked.wake();
            // An answer whose end was lost has what's typed till it's given up, and what may be
            // an answer's start its own time, and nothing more may come to say so.
            let held = ends(&osc, &replies, Instant::now());
            let update = spaces.update_deadline();
            for deadline in [update, cell, asks, woke_state, esc, held, opens]
                .into_iter()
                .flatten()
            {
                wait = wait.min(deadline.saturating_duration_since(Instant::now()));
            }
            // Output waiting for its frame is drawn when the frame's time comes: with the first
            // one, where that waits itself.
            let output = pace.until_output(Instant::now());
            if let Some(left) = output.filter(|_| opens.is_none()) {
                wait = wait.min(left);
            }
            // And the caret's blink, at the other half's time.
            if let Some(at) = blinking {
                wait = wait.min(at.saturating_duration_since(Instant::now()));
            }
            // What's held for the rest of an input goes once that has come or its time is up,
            // whatever else does or doesn't come.
            if half_read {
                let keys = ct::poll(LOOK).unwrap_or(true);
                match unfinished() {
                    Some(left) => {
                        wait = wait.min(left);
                        crate::input_trace::note(|| {
                            format!(
                                "window waits {} ms more for an input's end",
                                left.as_millis()
                            )
                        });
                    }
                    // Woken as its time is up (`ends`), it's given then.
                    None if held_back(&osc, &replies) => {}
                    None => {
                        half_read = false;
                        if !keys {
                            spaces.acknowledge_held();
                            aim.acknowledged();
                            spaces.no_input_waiting();
                        }
                    }
                }
            }
            // A signal interrupts the wait; the loop goes round and sees it.
            // With output already waiting for its frame, more of it has nothing to wake the
            // loop for: a program writing a thousand times a second would wake it as often.
            let waking = woken && pace.until_output(Instant::now()).is_none();
            let ready = match wait_for_input(wait, waking) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                ready => ready?,
            };
            // An answer's end may just have come: it's given up only with nothing there.
            let late = {
                let now = Instant::now();
                ends(&osc, &replies, now).is_some_and(|at| at <= now)
            };
            let ready = ready || (late && ct::poll(LOOK).unwrap_or(false));
            let ended = late && !ready;
            if ready || ended {
                let started = Instant::now();
                lively = started;
                pace.typed(started);
                // A question asked since input was last read may have answers still to come.
                if let Some(owed) = cellix_term::owed() {
                    replies.owe(owed);
                }
                // Drain everything queued, so a fast wheel doesn't redraw per event.
                let mut batch = Vec::new();
                let mut came_back = false;
                let mut left = false;
                let mut messages = Vec::new();
                // The cell's size the terminal said, and whether that settles the window.
                let (mut said_cell, mut settles) = (None, false);
                // Whether the read emptied what was waiting.
                let quiet = loop {
                    osc.transfer_on = spaces.space().transfer_waiting();
                    let (events, more) = if ended {
                        (
                            give_up(&mut osc, &mut replies, &mut messages, started),
                            false,
                        )
                    } else {
                        let behind = !batch.is_empty();
                        read_events(&mut osc, &mut replies, &mut messages, None, behind)?
                    };
                    let mut typing = false;
                    for event in events {
                        if let ct::Event::CellSize(width, height) = event {
                            crate::input_trace::note(|| {
                                format!("window hears its cell: {width}x{height}")
                            });
                            said_cell = Some((usize::from(width), usize::from(height)));
                            asked.size_came();
                            // One more behind it takes nothing back.
                            settles |= asked_cell.size_came(Instant::now());
                            continue;
                        }
                        // What closes the question for that size, if one is out. It's no input.
                        if matches!(event, ct::Event::DeviceAttributes) {
                            crate::input_trace::note(|| "window hears device attributes".into());
                            settles |= asked_cell.closed();
                            continue;
                        }
                        // Anything but the wheel or a passing pointer may change what's under a scroll.
                        // A trackpad wanders sideways as it goes, so those count as the wheel too.
                        let passing = matches!(
                            &event,
                            ct::Event::Mouse(mouse) if matches!(
                                mouse.kind,
                                ct::MouseEventKind::Moved
                                    | ct::MouseEventKind::ScrollUp
                                    | ct::MouseEventKind::ScrollDown
                                    | ct::MouseEventKind::ScrollLeft
                                    | ct::MouseEventKind::ScrollRight
                            )
                        );
                        if !passing {
                            backend.settle();
                        }
                        // A multiplexer forgets images when a client leaves, so a new one starts
                        // with an empty window until everything is sent again.
                        if matches!(event, ct::Event::FocusGained)
                            && display.placement == Some(Placement::Placeholder)
                        {
                            backend.invalidate();
                        }
                        came_back |= matches!(event, ct::Event::FocusGained);
                        left |= matches!(event, ct::Event::FocusLost);
                        match event {
                            ct::Event::FocusGained => spaces.came_back(),
                            ct::Event::FocusLost => spaces.set_focused(false),
                            // Input can come with no word that the window is back in front;
                            // a dialog asked then would never stand seen, nor take an answer.
                            ct::Event::Paste(_) => spaces.used(false),
                            ct::Event::Key(key) if key.kind != KeyEventKind::Release => {
                                spaces.used(false);
                            }
                            ct::Event::Mouse(mouse)
                                if matches!(mouse.kind, ct::MouseEventKind::Down(_)) =>
                            {
                                spaces.used(true);
                            }
                            _ => {}
                        }
                        // Coming back, or typing, can leave the terminal showing a pointer of its own.
                        if matches!(event, ct::Event::FocusGained | ct::Event::Key(_)) {
                            shape = None;
                        }
                        // Keys that type are taken whole on Windows, where a paste comes as them.
                        typing |= cfg!(windows) && typed(&event).is_some();
                        batch.push(event);
                    }
                    if !asked_cell.owes() {
                        replies.cell_heard();
                    }
                    // A stream of input mustn't hold up the frames it's asking for, but a
                    // pasted picture is read whole first.
                    let slice = started.elapsed() >= INPUT_SLICE && !typing && !osc.reading();
                    if slice || !more {
                        break !more;
                    }
                };
                // The size the terminal said, whenever it comes. A press read with it was aimed at
                // the frame before, and one that comes before the next frame shows is too: neither
                // answers anything (`Aim`).
                lay_out_by!(said_cell, lines);
                if settles && aim.settled() {
                    crate::input_trace::note(|| "window knows its cells again".into());
                    redraw = true;
                }
                // Desktop hands its clipboard's picture over when asked, which Paste from
                // Clipboard does over SSH. Ghostty and kitty would ask the person first.
                spaces
                    .space_mut()
                    .set_terminal_clipboard(display.paste_events && desktop);
                let mut local =
                    desktop || came_back || left || !messages.is_empty() || batch.is_empty();
                for (kind, body) in messages {
                    if kind == Msg::Transfer {
                        spaces.space_mut().transfer_message(&body);
                        continue;
                    }
                    use cellix_term::clipboard::{
                        Pasted, choose, copied_files, copied_paths, read_request,
                    };
                    match clipboard.take(&body) {
                        // Paste from Clipboard's answer: only a picture is read.
                        Some(Pasted::Offer {
                            types,
                            password: None,
                        }) if spaces.space().asking_clipboard() => {
                            if let Some(ask) = spaces.space_mut().clipboard_answered(&types) {
                                write!(out, "{ask}")?;
                                out.flush()?;
                            }
                        }
                        Some(Pasted::Refused(_)) if spaces.space().asking_clipboard() => {
                            spaces.space_mut().clipboard_refused();
                        }
                        // A paste: what to read of it is asked for with its password. Files
                        // copied on the terminal's machine are read by their list over SSH,
                        // or where there's no text, so they're taken as files and not text.
                        Some(Pasted::Offer { types, password }) => {
                            let files = copied_files(&types);
                            let mime = files.filter(|_| remote).or_else(|| choose(&types));
                            // Here, kitty's text of them pastes as it always has.
                            reading_files = files.is_some()
                                && mime == files
                                && (remote || mime == Some("text/uri-list"));
                            if let Some(mime) = mime {
                                write!(out, "{}", read_request(mime, password.as_deref()))?;
                                out.flush()?;
                            }
                        }
                        Some(Pasted::Data { mime, bytes }) if reading_files => {
                            reading_files = false;
                            let paths = copied_paths(&mime, &bytes);
                            spaces.space_mut().paste_copied_files(paths);
                        }
                        Some(Pasted::Data { mime, bytes }) if mime.starts_with("text/") => {
                            let text = String::from_utf8_lossy(&bytes).into_owned();
                            batch.push(ct::Event::Paste(text));
                        }
                        Some(Pasted::Data { mime, bytes }) => {
                            spaces.space_mut().paste_picture(&bytes, &mime);
                        }
                        // Nothing pastes then, so how to have plain pastes back is said.
                        Some(Pasted::Refused(why)) => {
                            reading_files = false;
                            spaces.space_mut().say(format!(
                                "The terminal didn't hand over the clipboard ({why}): \
                                 CELLIX_PASTE_EVENTS=0 pastes as before"
                            ));
                        }
                        None => {}
                    }
                }
                if cfg!(windows) {
                    batch = pasted_keys(batch, &mut pasting, Instant::now());
                }
                // Read from the system from `started`: an answer in it goes by how long its
                // dialog had stood then, not when it's dispatched (Codex's review of bde23a36,
                // 2). And a resize the terminal says after a press it had already reflowed for
                // leaves no dialog seen before anything in the read acts (3).
                // What was held is of when it was read.
                spaces.reading(Some(held_since.unwrap_or(started)));
                // The window may have changed since the loop last looked, with this read's press
                // made on what the terminal then showed, though it comes before the word of it,
                // or with that word and the same numbers: nothing read is taken before that's
                // seen to. A system call, so only where a button is in the read.
                if pixel_mouse {
                    let told = batch
                        .iter()
                        .any(|event| matches!(event, ct::Event::Resize(..)));
                    let button = |event: &ct::Event| {
                        matches!(event, ct::Event::Mouse(mouse) if matches!(
                            mouse.kind,
                            MouseEventKind::Down(_) | MouseEventKind::Drag(_) | MouseEventKind::Up(_)
                        ))
                    };
                    if (told || batch.iter().any(button))
                        && window_changed(&mut window, window_now(), told)
                    {
                        asked_cell.changed(Instant::now() + CELL_SETTLE);
                        crate::input_trace::note(|| "window changed: no press is taken".into());
                        if aim.change() {
                            spaces.let_go_of_drags();
                        }
                        opening.changed(Instant::now());
                    }
                }
                if moved_under(&batch, spaces.timing(), spaces.size(), || {
                    size().ok().map(|lines| display.grid_size(lines))
                }) {
                    spaces.resized();
                }
                for event in batch {
                    // A quit in this read took the last workspace: what's left was for it, and
                    // nothing here may ask for one. The read's end acknowledges all the same.
                    if spaces.list.is_empty() {
                        break;
                    }
                    // Explicit show/hide, never toggle. A delayed dismissal
                    // must not reopen Compass or type into an agent.
                    if desktop
                        && let ct::Event::Key(key) = &event
                        && key.modifiers
                            == (KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT)
                        && let KeyCode::Char(ch @ ('g' | 'G' | 'u' | 'U')) = key.code
                    {
                        if key.kind == KeyEventKind::Press
                            && desktop_ready.is_none()
                            && desktop_quit.pending_keep.is_none()
                        {
                            spaces.desktop_projects(ch.eq_ignore_ascii_case(&'g'));
                            desktop_quit.previous = None;
                            desktop_quit.sync(&mut out, &mut spaces)?;
                        }
                        continue;
                    }
                    if desktop
                        && desktop_quit.intercept(&mut spaces, &event, desktop_ready.is_none())
                    {
                        if desktop_ready.is_none() {
                            desktop_quit.sync(&mut out, &mut spaces)?;
                        }
                        // A queued key is not an answer to a new save prompt.
                        break;
                    }
                    crate::input_trace::note(|| {
                        format!("window takes {}", crate::input_trace::event(&event))
                    });
                    if let ct::Event::Mouse(mouse) = &event {
                        let now = placing(&display);
                        let (out, say) = aim.misses(mouse.kind, now);
                        if out && matches!(mouse.kind, MouseEventKind::Down(_)) {
                            crate::input_trace::note(|| "window drops a press: moved".into());
                        }
                        if say {
                            spaces.space_mut().say(crate::app::MOVED);
                            local = true;
                        }
                        if out {
                            continue;
                        }
                    }
                    let button = match &event {
                        ct::Event::Mouse(mouse) => match mouse.kind {
                            MouseEventKind::Down(button)
                            | MouseEventKind::Drag(button)
                            | MouseEventKind::Up(button) => Some(button),
                            _ => None,
                        },
                        _ => None,
                    };
                    match translate(event, aim.seen.cell).map(|e| cmd_left(e, ghostty)) {
                        // The size check above handles it, and compares against the old size; a
                        // dialog's time starts again before anything after it in this read.
                        Some(Event::Resize(..)) => spaces.resized(),
                        None => {}
                        Some(event) => {
                            let (cols, rows) = spaces.size();
                            let event = match aim.seen.row {
                                Some(row) => on_the_foot(event, rows, row, &foot),
                                None => event,
                            };
                            let mut event = on_the_grid(event, (cols, rows));
                            if let (Some(button), Event::Mouse(mouse)) = (button, &mut event) {
                                if mouse.kind == MouseKind::Up {
                                    let dropped = spaces.space().lets_go_of_drags();
                                    let now = placing(&display);
                                    *mouse = aim.release(button, *mouse, now, dropped);
                                } else {
                                    aim.let_through(button, *mouse);
                                }
                            }
                            local |= spaces.dispatch(event);
                            if desktop_quit.pending_keep.is_some() {
                                desktop_quit.sync(&mut out, &mut spaces)?;
                                if spaces.quit {
                                    break;
                                }
                            }
                        }
                    }
                }
                spaces.reading(None);
                // The keys that were waiting have gone: the frame presented before them is
                // acknowledged now, and, with nothing left waiting, a dialog it showed stands
                // seen from now.
                let held = held_back(&osc, &replies);
                held_since = held.then(|| held_since.unwrap_or(started));
                half_read = quiet && (unfinished().is_some() || held);
                if quiet && !half_read {
                    spaces.acknowledge_held();
                    aim.acknowledged();
                    spaces.no_input_waiting();
                }
                // Saving on focus change saves as the window is left, as VS Code does.
                if left {
                    for workspace in &mut spaces.list {
                        workspace.space.window_left();
                    }
                }
                // What another Cellix may have changed while this one was away.
                if came_back {
                    for workspace in &mut spaces.list {
                        workspace.space.window_returned();
                    }
                }
                // The terminal may have turned dark or light while Cellix was away, as a Mac
                // does at sunset, or a reattach finds it changed: its colour is asked again.
                // The answer comes with the input, at once or late.
                if came_back {
                    asked.want();
                }
                let answer = replies.take_background();
                if answer.is_some() {
                    crate::input_trace::note(|| "window hears its colour".into());
                    asked.colour_came();
                }
                if let Some((light, background)) =
                    answer.and_then(|answer| cellix_term::background_in(&answer))
                    && (desktop
                        || display.light != Some(light)
                        || display.background != Some(background))
                {
                    display.light = Some(light);
                    display.background = Some(background);
                    let mut look = look.borrow_mut();
                    look.light = Some(light);
                    look.background = Some(background);
                    look.wire.light = Some(light);
                    let (r, g, b) = background;
                    look.wire.background = Some(cellix_render::Rgb(r, g, b));
                    for workspace in &mut spaces.list {
                        workspace.space.follow_look(light, background);
                    }
                    backend.invalidate();
                    shown = None;
                }
                phases.events += started.elapsed();
                if let Some(prof) = &mut prof {
                    prof.took(Phase::Events, started.elapsed());
                }
                // Keep the cause until the frame is drawn, including an
                // echo that arrives on a later trip round the loop.
                causes.add(Cause::Input);
                redraw |= local || shown.is_none();
            }
            // On its time whatever comes in: with every pointer move reported, a hand on the
            // mouse used to hold the tick off, and with it the look at the disk. And with a
            // blink, as it's blinking: the two are each half a second, so the tick keeps the
            // blink's time and a window with a caret wakes as often as one without.
            if pace.tick_due(Instant::now()) || (blinked && pace.tick_may_come(Instant::now())) {
                let started = Instant::now();
                spaces.handle(Event::Tick);
                // Only what it changed is drawn, and its heartbeat, which sends nothing
                // unless something is different.
                let behind = pace.behind();
                if pace.ticked(started, spaces.tick_mark()) {
                    redraw = true;
                    causes.add(if behind { Cause::Hidden } else { Cause::Tick });
                }
                phases.events += started.elapsed();
                if let Some(prof) = &mut prof {
                    prof.took(Phase::Events, started.elapsed());
                }
            }
            let started = Instant::now();
            let changed = spaces.poll();
            let (printed, behind) = spaces.take_printed();
            if changed {
                lively = started;
                // Output on screen is drawn at most once a frame, unless it's a key's echo.
                if !printed || pace.printed(started) {
                    redraw = true;
                    causes.add(if printed { Cause::Output } else { Cause::Poll });
                }
            }
            if pace.output_due(Instant::now()) {
                redraw = true;
                causes.add(Cause::Output);
            }
            if spaces.state_wake().is_some_and(|at| Instant::now() >= at) {
                redraw = true;
                causes.add(Cause::Poll);
            }
            // Out of sight: nothing is drawn for it but at the tick, and the loop keeps the
            // slow pace it would have with nothing printing.
            if behind {
                pace.out_of_sight();
            }
            phases.poll += started.elapsed();
            if let Some(prof) = &mut prof {
                prof.took(Phase::Poll, started.elapsed());
            }
            if desktop && desktop_ready.is_none() {
                desktop_quit.sync(&mut out, &mut spaces)?;
                if !spaces.list.is_empty() {
                    desktop_inbox.sync(
                        &mut out,
                        spaces.space().inbox_items(),
                        spaces.space().announcements(),
                    )?;
                    if spaces.space_mut().take_desktop_settings() {
                        write!(out, "\x1b]777;cellix;1;settings\x1b\\")?;
                        out.flush()?;
                    }
                }
            }
            if !spaces.notifications.is_empty() {
                for (title, body) in spaces.notifications.drain(..) {
                    let bytes = cellix_term::notification(notice, &title, &body, inside_tmux);
                    write!(out, "{bytes}")?;
                }
                out.flush()?;
            }
            if backend.gliding().is_some() {
                backend.glide(Instant::now(), &mut out)?;
                // Arrived, so the page underneath takes over.
                if backend.gliding().is_none() {
                    redraw = true;
                    causes.add(Cause::Scroll);
                }
            }
        }
        // Before anything that can hold the window here: a stop it hasn't sent isn't to go once
        // it's leaving.
        spaces.take_stops_back();
        // The end is the loop's from here, before a write to a terminal that isn't read can
        // hold it on its way to keeping each workspace.
        #[cfg(unix)]
        let _ = loop_keeps();
        // A test's stand-in for the loop being slow on its way from the stop to keeping, as
        // a write to a terminal that isn't read would make it.
        if let Some(ms) = std::env::var("CELLIX_LEAVE_DELAY_FOR_TEST")
            .ok()
            .and_then(|ms| ms.parse().ok())
        {
            crate::input_trace::note(|| "window is held up as it leaves".into());
            #[cfg(debug_assertions)]
            crate::machine::leaving_for_test();
            std::thread::sleep(Duration::from_millis(ms));
        }
        if spaces.quit && desktop_quit.pending_keep.is_some() {
            desktop_quit.sync(&mut out, &mut spaces)?;
        }
        Ok(())
    })();
    // An error leaves the loop before it took them back itself.
    spaces.take_stops_back();
    // Each workspace keeps what it must first: comments, tabs and unsaved edits. Then the
    // terminal: a write to one that's gone or not read, or a change of its modes from behind
    // another job, which stops Cellix, comes after them, never before. What a failed keep
    // says goes out after the terminal is given back, on standard error.
    let mut finished = std::mem::replace(&mut spaces.unwritten, Ok(()));
    // Claimed again, as an error can leave the loop before its own claim. Where the stop's
    // watch has claimed the end, it's ending Cellix with what the last save kept, and keeping
    // now could be cut half-way: the loop gives it time, and keeps nothing.
    #[cfg(unix)]
    let keeps = loop_keeps();
    #[cfg(not(unix))]
    let keeps = true;
    #[cfg(unix)]
    if !keeps {
        std::thread::sleep(KEEPING * 2);
    }
    let kept = if keeps {
        std::mem::take(&mut spaces.list)
    } else {
        Vec::new()
    };
    for mut workspace in kept {
        // Hung up rather than quit: every workspace still here opens again next time.
        if spaces.bar {
            crate::hold::remember_open(workspace.space.root());
        }
        finished = both(finished, workspace.space.finish());
        // Before Windows ends the process, which it does as soon as a closing console is let go.
        workspace.space.close_ide();
        drop(workspace.server);
    }
    #[cfg(unix)]
    KEPT.store(true, Ordering::SeqCst);
    // Not from a terminal that has gone, whose end crossterm would read for ever.
    if finished.is_ok() && ended.is_ok() && !STOPPED.load(Ordering::Relaxed) {
        let waited = asked.out().is_some() || asked_cell.out().is_some();
        read_out(&mut asked, &mut asked_cell, &mut osc, &mut replies);
        if waited {
            crate::input_trace::note(|| {
                let unanswered = asked.out().is_some() || asked_cell.out().is_some();
                let how = if unanswered { "without" } else { "with" };
                format!("window has waited, and leaves {how} its answer")
            });
        }
    }
    // After a hang-up there's no terminal to tell, and the rest must still happen.
    let _ = write!(out, "\x1b]22;default\x1b\\");
    let _ = out.flush();
    drop(_session);
    // What the terminal hasn't taken, and the folder. Nothing's drawn after this.
    if let Some(files) = &display.files {
        files.clear();
    }
    #[cfg(unix)]
    ENDED.store(true, Ordering::SeqCst);
    #[cfg(windows)]
    FINISHED.store(true, Ordering::Relaxed);
    both(ended, finished)
}

/// How the run ended, and what couldn't be kept as it did: each said, none lost to a later one.
pub(crate) fn both(ended: io::Result<()>, finished: io::Result<()>) -> io::Result<()> {
    match (ended, finished) {
        (Err(ended), Err(finished)) => {
            let kind = ended.kind();
            Err(io::Error::new(kind, format!("{ended}\n{finished}")))
        }
        (ended, finished) => ended.and(finished),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyEvent as CtKey, KeyEventState};

    /// A press aimed at a frame whose cells were of another size is left out whole, its drag and
    /// its release with it, and said once. The pointer and the wheel go on, and so does all of
    /// it where the size is the same, or came back to what it was with nothing painted meanwhile
    /// (#316).
    #[test]
    fn a_press_is_left_out_till_the_frame_it_aims_at_is_placed_as_now() {
        let left = MouseButton::Left;
        let mut aim = Aim::new(sized(19));
        for (kind, now, left_out, said) in [
            (MouseEventKind::Down(left), 19, false, false),
            // Down before the change, up after it: its release is still taken.
            (MouseEventKind::Drag(left), 17, true, false),
            (MouseEventKind::Up(left), 17, false, false),
            (MouseEventKind::Moved, 17, false, false),
            (MouseEventKind::ScrollDown, 17, false, false),
            (MouseEventKind::Down(left), 17, true, true),
            (MouseEventKind::Drag(left), 17, true, false),
            // The size it had again: what began left out ends so.
            (MouseEventKind::Up(left), 19, true, false),
            (MouseEventKind::Down(left), 19, false, false),
            (MouseEventKind::Up(left), 19, false, false),
        ] {
            let got = aim.misses(kind, sized(now));
            assert_eq!(got, (left_out, said), "{kind:?} at {now}");
        }
    }

    /// Each button's release goes with its own press: a right press left out doesn't keep a left
    /// drag's release, which would go on selecting for ever, and a press let through lets no
    /// other's drag through (codex-review on c96f51605, 3).
    #[test]
    fn a_buttons_release_goes_with_its_own_press() {
        let (left, right) = (MouseButton::Left, MouseButton::Right);
        let mut aim = Aim::new(sized(19));
        assert!(!aim.misses(MouseEventKind::Down(left), sized(19)).0);
        assert!(aim.misses(MouseEventKind::Down(right), sized(17)).0);
        assert!(!aim.misses(MouseEventKind::Up(left), sized(17)).0);
        assert!(aim.misses(MouseEventKind::Up(right), sized(17)).0);

        assert!(aim.misses(MouseEventKind::Down(left), sized(17)).0);
        assert!(!aim.misses(MouseEventKind::Down(right), sized(19)).0);
        assert!(aim.misses(MouseEventKind::Drag(left), sized(19)).0);
        assert!(!aim.misses(MouseEventKind::Drag(right), sized(19)).0);
        assert!(!aim.misses(MouseEventKind::Up(right), sized(19)).0);
        assert!(aim.misses(MouseEventKind::Up(left), sized(19)).0);
        assert!(!aim.misses(MouseEventKind::Up(left), sized(19)).0, "once");
    }

    /// A grid Cellix laid out again itself refuses a press till a frame painted since is
    /// acknowledged, though its cells are as large as before, and ends no doubt the window's own
    /// change still has open (codex-review on ae718a4aa, 2).
    #[test]
    fn a_grid_laid_out_again_waits_for_a_frame_of_it() {
        let (left, now) = (MouseButton::Left, sized(19));
        let down = MouseEventKind::Down(left);
        let press = MouseEvent {
            kind: MouseKind::Left,
            x: 3,
            y: 3,
            fine_x: 3.0,
            fine_y: 3.0,
            mods: Mods::default(),
        };
        let shown = |aim: &mut Aim| {
            aim.painted(now);
            aim.hold();
            aim.acknowledged();
        };
        let mut aim = Aim::new(now);
        assert!(!aim.misses(down, now).0);
        aim.let_through(left, press);
        // A frame of the grid before, painted already, shows nothing of this one.
        aim.painted(now);
        aim.hold();
        assert!(aim.relaid(), "a drag to let go of");
        assert!(aim.misses(MouseEventKind::Drag(left), now).0);
        aim.acknowledged();
        assert!(aim.misses(down, now).0);
        shown(&mut aim);
        assert!(!aim.misses(down, now).0, "with nothing asked or settled");
        // While the window's own change is open, a frame isn't enough.
        aim.change();
        aim.relaid();
        shown(&mut aim);
        assert!(aim.misses(down, now).0);
        assert!(aim.settled());
        // Settled, and laid out again before its frame was shown.
        aim.painted(now);
        aim.hold();
        aim.relaid();
        aim.acknowledged();
        assert!(aim.misses(down, now).0);
        shown(&mut aim);
        assert!(!aim.misses(down, now).0);
    }

    /// The first frame waits while the window isn't settled: from its first change on for no
    /// longer than its limit, however often it changes, not at all once the question comes too
    /// late for that, and never again.
    #[test]
    fn only_the_first_frame_waits_for_the_window_to_settle() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let limit = Some(at(450));
        // Nothing changed.
        let mut opening = Opening::default();
        assert_eq!(opening.waits(false, None, start), None);
        // Asked at 200 and never answered: its limit, though nothing's settled.
        opening.changed(start);
        assert_eq!(opening.waits(true, Some(at(200)), start), limit);
        assert_eq!(opening.waits(true, None, at(201)), limit);
        assert_eq!(opening.waits(true, None, at(449)), limit);
        assert_eq!(opening.waits(true, None, at(450)), None);
        opening.changed(at(460));
        assert_eq!(opening.waits(true, Some(at(660)), at(460)), None, "over");
        // Settled, it's drawn; one more change before that, and it has what was left.
        let mut opening = Opening::default();
        opening.changed(start);
        assert_eq!(opening.waits(false, None, at(210)), None);
        opening.changed(at(215));
        assert_eq!(opening.waits(true, Some(at(415)), at(215)), limit);
        // Changed again and again: from the one that would be asked about too late it's drawn.
        let mut opening = Opening::default();
        for ms in (0..250).step_by(50) {
            opening.changed(at(ms));
            assert_eq!(opening.waits(true, Some(at(ms + 200)), at(ms)), limit);
        }
        opening.changed(at(250));
        assert_eq!(opening.waits(true, Some(at(450)), at(250)), None);
        assert_eq!(opening.waits(true, None, at(251)), None, "over");
        // With a frame up nothing waits.
        let mut opening = Opening {
            over: true,
            ..Opening::default()
        };
        opening.changed(start);
        assert_eq!(opening.waits(true, Some(at(200)), start), None);
    }

    /// A window that changed while the workspaces were opened, its signal unheard, is first seen
    /// as it is now: the grid laid out for the old size says it changed, and no press is let
    /// through till that's settled (codex-review on the poll at the loop's start).
    #[test]
    fn a_grid_of_another_size_is_a_change_though_the_window_was_never_seen_otherwise() {
        let new = Some((120, 40, 2400, 1600));
        let mut window = new;
        assert!(!window_changed(&mut window, new, false));
        assert!(window_changed(&mut window, new, true));
        let now = sized(19);
        let mut aim = Aim::new(now);
        let down = MouseEventKind::Down(MouseButton::Left);
        assert!(!aim.misses(down, now).0);
        aim.change();
        assert!(aim.misses(down, now).0);
        // Seen before that, its numbers say so by themselves, once.
        let mut window = Some((100, 40, 2000, 1600));
        assert!(window_changed(&mut window, new, false));
        assert!(!window_changed(&mut window, new, false));
    }

    /// What `read_from` gives for these, each piece so many milliseconds in and read whole, and
    /// how long it waited in all with nothing there.
    #[cfg(unix)]
    fn read_apart(pieces: &[(u64, &str)]) -> (String, Duration) {
        read_asking(cellix_term::Replies::default(), pieces)
    }

    /// The same with an answer to come.
    #[cfg(unix)]
    fn read_asking(
        replies: cellix_term::Replies<ct::Event>,
        pieces: &[(u64, &str)],
    ) -> (String, Duration) {
        read_asking_with(Osc::new(true), replies, pieces)
    }

    #[cfg(unix)]
    fn read_asking_with(
        mut osc: Osc,
        mut replies: cellix_term::Replies<ct::Event>,
        pieces: &[(u64, &str)],
    ) -> (String, Duration) {
        use std::cell::{Cell, RefCell};
        use std::collections::VecDeque;
        let keys = |(at, text): &(u64, &str)| {
            let at = Duration::from_millis(*at);
            let key = |c| match c {
                '\x1b' => KeyCode::Esc,
                c => KeyCode::Char(c),
            };
            // As the fork gives a report's start whose time was up, all in one piece.
            let held = text.starts_with("\x1b[?");
            let given = |c| {
                let mut key = ct::KeyEvent::from(key(c));
                if held {
                    key.state = ct::KeyEventState::NO_REPORT;
                }
                (at, key)
            };
            text.chars().map(given).collect::<Vec<_>>()
        };
        let left: RefCell<VecDeque<_>> = RefCell::new(pieces.iter().flat_map(keys).collect());
        let begun = Instant::now();
        let now = Cell::new(Duration::ZERO);
        let waited = Cell::new(Duration::ZERO);
        let clock = || begun + now.get();
        let poll = |wait: Duration| {
            let next = left.borrow().front().map(|(at, _)| *at);
            let until = next.map_or(wait, |at| at.saturating_sub(now.get()).min(wait));
            now.set(now.get() + until);
            waited.set(waited.get() + until);
            Ok(next.is_some_and(|at| at <= now.get()))
        };
        let mut given = String::new();
        while !left.borrow().is_empty() {
            let read = || {
                let (at, key) = left.borrow_mut().pop_front().unwrap();
                now.set(now.get().max(at));
                Ok(ct::Event::Key(key))
            };
            let (events, _) = read_from(
                (read, poll, clock),
                &mut osc,
                &mut replies,
                &mut Vec::new(),
                false,
            )
            .unwrap();
            given.extend(events.iter().map(|event| match event {
                ct::Event::Key(key) => match key.code {
                    KeyCode::Char(c) => c,
                    _ => '\x1b',
                },
                ct::Event::CellSize(21, 40) => 'S',
                ct::Event::DeviceAttributes => 'D',
                other => panic!("{other:?}"),
            }));
        }
        (given, waited.get())
    }

    /// A terminal that sends these bytes at these times, in ms, through the crossterm fork's own
    /// parser, read as the loop reads it and by a clock of the test's own.
    #[cfg(unix)]
    struct Wire {
        begun: Instant,
        now: std::cell::Cell<u64>,
        pieces: std::cell::RefCell<std::collections::VecDeque<(u64, Vec<u8>)>>,
        slices: std::cell::RefCell<ct::Slices>,
        /// Until when the fork holds what it read last, and whether that's a report's start.
        held: std::cell::Cell<Option<(u64, bool)>>,
        events: std::cell::RefCell<std::collections::VecDeque<ct::Event>>,
    }

    /// What came of it: all that was given, with when; the answers about a cell; the colour.
    #[cfg(unix)]
    #[derive(Debug, Default, PartialEq)]
    struct Heard {
        given: Vec<(u64, String)>,
        messages: Vec<String>,
        /// Which column each word of the mouse was of, and when it was given.
        mice: Vec<(u64, u16)>,
        told: String,
        colour: Option<String>,
    }

    #[cfg(unix)]
    impl Heard {
        fn text(&self) -> String {
            self.given.iter().map(|(_, text)| text.as_str()).collect()
        }

        /// The same without what a mouse that only moved gave.
        fn typed(&self) -> String {
            self.text().replace("<move>", "")
        }

        fn at(&self, what: &str) -> u64 {
            let one = self.given.iter().find(|(_, text)| text == what);
            one.unwrap_or_else(|| panic!("no {what:?} in {self:?}")).0
        }
    }

    #[cfg(unix)]
    impl Wire {
        fn new(pieces: &[(u64, &[u8])]) -> Self {
            let pieces = pieces.iter().filter(|(_, bytes)| !bytes.is_empty());
            let pieces = pieces.map(|(at, bytes)| (*at, bytes.to_vec())).collect();
            Self {
                begun: Instant::now(),
                now: std::cell::Cell::new(0),
                pieces: std::cell::RefCell::new(pieces),
                slices: std::cell::RefCell::default(),
                held: std::cell::Cell::new(None),
                events: std::cell::RefCell::default(),
            }
        }

        fn clock(&self) -> Instant {
            self.begun + Duration::from_millis(self.now.get())
        }

        /// As `ct::poll`: what has come by now is one read, and what the fork held is given once
        /// its time is up with nothing there.
        fn poll(&self, wait: Duration) -> bool {
            let until = self.now.get() + u64::try_from(wait.as_millis()).unwrap();
            while self.events.borrow().is_empty() {
                let next = self.pieces.borrow().front().map(|(at, _)| *at);
                let held = self.held.get();
                let first = next.into_iter().chain(held.map(|(at, _)| at)).min();
                let Some(first) = first.filter(|at| *at <= until) else {
                    self.now.set(until);
                    return false;
                };
                let now = self.now.get().max(first);
                self.now.set(now);
                let mut read = Vec::new();
                let mut pieces = self.pieces.borrow_mut();
                while pieces.front().is_some_and(|(at, _)| *at <= now) {
                    read.extend(pieces.pop_front().unwrap().1);
                }
                let mut slices = self.slices.borrow_mut();
                let events = if read.is_empty() {
                    slices.over()
                } else {
                    slices.read(&read)
                };
                self.held.set(slices.held().map(|time| {
                    let report = time > Duration::from_millis(100);
                    match held {
                        // A report's time is one, however it's cut.
                        Some((at, true)) if report && !read.is_empty() => (at, true),
                        _ => (now + u64::try_from(time.as_millis()).unwrap(), report),
                    }
                }));
                self.events.borrow_mut().extend(events);
            }
            true
        }

        /// What the fork alone makes of it, with no answer looked for: the second ESC of a press
        /// left out.
        fn keys_alone(self) -> String {
            let mut plain = String::new();
            while self.poll(Duration::from_secs(5)) {
                for event in self.events.borrow_mut().drain(..) {
                    let second = matches!(&event, ct::Event::Key(key)
                        if key.state.contains(ct::KeyEventState::SECOND));
                    let told =
                        matches!(event, ct::Event::CellSize(..) | ct::Event::DeviceAttributes);
                    if !second && !told {
                        plain += &as_text(&event);
                    }
                }
            }
            plain
        }

        /// Reads it all as the loop does, which asked for the colour and a cell's size and holds
        /// what may start an answer for `asked` ms. After its first look it's busy till `busy`,
        /// and each event takes it `takes` ms.
        fn heard(self, asked: u64, busy: u64, takes: u64) -> Heard {
            self.heard_by(Osc::new(false), asked, busy, takes)
        }

        /// The same where a file transfer is under way, whose messages can come.
        fn heard_in_a_transfer(self, asked: u64) -> Heard {
            let mut osc = Osc::new(false);
            osc.transfer_on = true;
            self.heard_by(osc, asked, 0, 0)
        }

        /// The same where a wait before the loop had read this of an answer.
        fn heard_after(self, waited: &[u8], asked: u64) -> Heard {
            let mut replies = cellix_term::Replies::default();
            replies.owe(cellix_term::Owed::after(waited, self.begun));
            self.heard_from(replies, Osc::new(false), asked, 0, 0)
        }

        fn heard_by(self, osc: Osc, asked: u64, busy: u64, takes: u64) -> Heard {
            self.heard_from(cellix_term::Replies::default(), osc, asked, busy, takes)
        }

        fn heard_from(
            self,
            mut replies: cellix_term::Replies<ct::Event>,
            mut osc: Osc,
            asked: u64,
            busy: u64,
            takes: u64,
        ) -> Heard {
            let mut messages = Vec::new();
            let until = self.begun + Duration::from_millis(asked);
            replies.asked(until);
            replies.asked_cell(until);
            let mut heard = Heard::default();
            let mut rounds = 0;
            loop {
                rounds += 1;
                assert!(rounds < 100_000, "wakes for ever");
                let until = ends(&osc, &replies, self.clock());
                let wait = no_later(Duration::from_secs(5), until, self.clock());
                let mut more = self.poll(wait);
                let until = ends(&osc, &replies, self.clock());
                let late = until.is_some_and(|at| at <= self.clock());
                if !more && late {
                    let now = self.clock();
                    let events = give_up(&mut osc, &mut replies, &mut messages, now);
                    self.note(events, &mut heard);
                } else if !more && self.pieces.borrow().is_empty() {
                    break;
                }
                // What's read is acted on once nothing more is there, or enough was.
                let (started, mut batch) = (self.clock(), Vec::new());
                while more {
                    let read = || Ok(self.events.borrow_mut().pop_front().unwrap());
                    let poll = |wait| Ok(self.poll(wait));
                    let from = (read, poll, || self.clock());
                    let events;
                    let behind = !batch.is_empty();
                    (events, more) =
                        read_from(from, &mut osc, &mut replies, &mut messages, behind).unwrap();
                    batch.extend(events);
                    self.now.set(self.now.get() + takes);
                    if self.clock() - started >= INPUT_SLICE {
                        break;
                    }
                }
                self.note(batch, &mut heard);
                self.now.set(self.now.get().max(busy));
            }
            assert!(!replies.holding() && replies.ends_by().is_none() && !osc.open());
            heard.messages = messages.into_iter().map(|(_, body)| body).collect();
            let colour = replies.take_background();
            heard.colour = colour.map(|colour| String::from_utf8(colour).unwrap());
            heard
        }

        fn note(&self, events: Vec<ct::Event>, heard: &mut Heard) {
            for event in events {
                if let ct::Event::Mouse(mouse) = &event {
                    heard.mice.push((self.now.get(), mouse.column));
                }
                match event {
                    ct::Event::CellSize(17, 37) => heard.told.push('S'),
                    ct::Event::DeviceAttributes => heard.told.push('D'),
                    event => heard.given.push((self.now.get(), as_text(&event))),
                }
            }
        }
    }

    #[cfg(unix)]
    fn as_text(event: &ct::Event) -> String {
        if let Some(bytes) = bytes_of(event) {
            return String::from_utf8(bytes).unwrap();
        }
        let text = match event {
            ct::Event::Key(key) if key.code == KeyCode::Up => "<up>",
            ct::Event::Key(key) if key.code == KeyCode::Enter => "<enter>",
            ct::Event::Mouse(mouse) => match mouse.kind {
                ct::MouseEventKind::Moved => "<move>",
                ct::MouseEventKind::Down(_) => "<click>",
                ct::MouseEventKind::Up(_) => "<release>",
                _ => "<mouse>",
            },
            ct::Event::FocusGained => "<focus>",
            ct::Event::FocusLost => "<left>",
            // Such as Ctrl+Alt+G: an Esc with an answer's BEL right behind it.
            ct::Event::Key(key) => return format!("<{:?} {:?}>", key.modifiers, key.code),
            event => panic!("{event:?}"),
        };
        text.to_string()
    }

    /// Long enough that nothing held is given back for its time.
    #[cfg(unix)]
    const HELD: u64 = 60_000;
    #[cfg(unix)]
    const COLOUR: &[u8] = b"\x1b]11;rgb:1010/1111/1414\x1b\\";
    #[cfg(unix)]
    const GRAPHICS: &[u8] = b"\x1b_Gi=31;OK\x1b\\";
    #[cfg(unix)]
    const MOVE: &[u8] = b"\x1b[<35;12;5M";
    #[cfg(unix)]
    const CLICK: &[u8] = b"\x1b[<0;12;5M\x1b[<0;12;5m";

    #[cfg(unix)]
    fn colour_of(answer: &[u8]) -> Option<String> {
        let said = answer.strip_prefix(b"\x1b]11;")?;
        let said = said
            .strip_suffix(b"\x1b\\")
            .or(said.strip_suffix(b"\x07"))?;
        Some(String::from_utf8(said.to_vec()).unwrap())
    }

    #[cfg(unix)]
    fn shown(pieces: &[(u64, &[u8])]) -> String {
        let one = |(at, bytes): &(u64, &[u8])| format!("{at} {:?}", String::from_utf8_lossy(bytes));
        pieces.iter().map(one).collect::<Vec<_>>().join(", ")
    }

    /// From the bytes the terminal writes: an answer cut at every byte inside a colour's or a
    /// graphics answer cut at every byte, each piece a read. Both are whole, each about a cell is
    /// told once, and only what's typed round them is given. Also where the first piece ends
    /// in the end's ESC with the inner one's right behind it (codex-review on 703f3df36, 1).
    #[cfg(unix)]
    #[test]
    fn an_answer_in_a_cut_colour_is_whole_from_its_bytes() {
        let bell: &[u8] = b"\x1b]11;rgb:ffff/fefe/fdfd\x07";
        let inner: [&[u8]; 9] = [
            b"\x1b[?62;22c",
            b"\x1b[6;37;17t",
            b"\x1b[4;888;1394t",
            b"\x1b[?1016;2$y",
            b"\x1b[?1u",
            b"\x1b[?997;1n",
            COLOUR,
            bell,
            GRAPHICS,
        ];
        let mut tried = 0;
        for outer in [COLOUR, bell, GRAPHICS] {
            for inner in inner.into_iter().filter(|inner| inner[1] != outer[1]) {
                let told = match inner {
                    [_, b'[', b'6', ..] => "S",
                    [_, b'[', .., b'c'] => "D",
                    _ => "",
                };
                let colour = colour_of(outer).or(colour_of(inner));
                for cut in 1..outer.len() {
                    let (start, end) = outer.split_at(cut);
                    let start = [b"a", start].concat();
                    let end = [end, b"b"].concat();
                    for within in 1..=inner.len() {
                        let (first, rest) = inner.split_at(within);
                        let joined = [&start[..], first].concat();
                        for pieces in [
                            vec![(0, &start[..]), (10, first), (20, rest), (30, &end)],
                            vec![(0, &start[..]), (80, first), (160, rest), (240, &end)],
                            vec![(0, &joined[..]), (80, rest), (160, &end)],
                        ] {
                            let heard = Wire::new(&pieces).heard(HELD, 0, 0);
                            let what = shown(&pieces);
                            assert_eq!(heard.text(), "ab", "{what}");
                            assert_eq!(heard.told, told, "{what}");
                            assert_eq!(heard.colour, colour, "{what}");
                            tried += 1;
                        }
                    }
                }
            }
        }
        assert!(tried > 9000, "{tried}");
    }

    /// A known loss (to-do #376), as in the releases: where the answer that's cut is itself an
    /// `ESC [`, a cell's size or the device attributes, the crossterm fork loses it once another
    /// comes inside it, and that one too where it was cut right behind its `ESC [`. So the table
    /// above isn't whole. But what's left never closes a question: none is told that was lost.
    #[cfg(unix)]
    #[test]
    fn a_cut_size_with_an_answer_inside_it_is_lost_and_closes_nothing() {
        let sized: &[u8] = b"\x1b[6;37;17t";
        let attributes: &[u8] = b"\x1b[?62;22c";
        let mut lost = 0;
        for (outer, inner, told) in [
            (attributes, COLOUR, ""),
            (attributes, sized, "S"),
            (sized, attributes, "D"),
            (sized, COLOUR, ""),
        ] {
            for cut in 1..outer.len() {
                let (start, end) = outer.split_at(cut);
                for gap in [10, 80] {
                    let pieces = [(0, start), (gap, inner), (2 * gap, end)];
                    let heard = Wire::new(&pieces).heard(HELD, 0, 0);
                    // Behind an `ESC [` alone the inner one is lost as well.
                    let own = if outer == sized { "S" } else { "D" };
                    let both = format!("{told}{own}");
                    let whole = heard.told == both && heard.text().is_empty();
                    let known = heard.told.is_empty() || heard.told == told;
                    assert!(whole || known, "{heard:?}: {}", shown(&pieces));
                    lost += usize::from(!whole);
                }
            }
        }
        assert!(
            lost > 0,
            "to-do #376 is solved: the table above can have these"
        );
        let pieces: [(u64, &[u8]); 3] = [(0, b"\x1b[?"), (10, sized), (20, b"62;22c")];
        let heard = Wire::new(&pieces).heard(HELD, 0, 0);
        assert_eq!((heard.text().as_str(), &*heard.told), ("\x1b[?62;22c", "S"));
    }

    /// What's typed in the midst of an answer whose body has begun goes to the field whole and as
    /// typed, and the answer goes on: an `ESC [ ?` that's no report too, of which only the start
    /// was let go (codex-review on 703f3df36, 2). The mouse goes past an answer cut anywhere, a
    /// click at once where it's certain to be one, and none of its rest is typed into the field
    /// that click opened (3).
    #[cfg(unix)]
    #[test]
    fn what_comes_in_the_midst_of_an_answer_ends_it_not() {
        let mice: [(&[u8], &str); 3] = [
            (MOVE, "<move>"),
            (CLICK, "<click><release>"),
            (b"\x1b[<35;12;5M\x1b[<0;12;5M", "<move><click>"),
        ];
        let typed: [(&[u8], &str); 5] = [
            (b"\x1b[?x", "\x1b[?x"),
            (b"\x1b[?62;22x", "\x1b[?62;22x"),
            (b"\x1b[A", "<up>"),
            (b"\x1bx", "\x1bx"),
            (b"\x1b", "\x1b"),
        ];
        for answer in [COLOUR, b"\x1b]11;rgb:ffff/fefe/fdfd\x07", GRAPHICS] {
            for cut in 1..answer.len() {
                let (start, end) = answer.split_at(cut);
                let start = [b"a", start].concat();
                let end = [end, b"b"].concat();
                for gap in [10, 80] {
                    let is = |pieces: &[(u64, &[u8])], gives: &str| {
                        let heard = Wire::new(pieces).heard(HELD, 0, 0);
                        let what = shown(pieces);
                        assert_eq!(heard.text(), format!("a{gives}b"), "{what}");
                        assert_eq!(heard.colour, colour_of(answer), "{what}");
                        heard
                    };
                    for (mouse, gives) in mice {
                        let heard = is(&[(0, &start), (gap, mouse), (2 * gap, &end)], gives);
                        // Behind its end's ESC as well: with all said, that's no press.
                        if cut >= 5 && mouse == CLICK {
                            assert_eq!(heard.at("<click>"), gap, "cut at {cut}");
                        }
                    }
                    // Its body has begun: before that nobody can say what it is.
                    for (typed, gives) in typed.into_iter().filter(|_| cut >= 5) {
                        is(&[(0, &start), (gap, typed), (2 * gap, &end)], gives);
                        let joined = [&start[..], typed].concat();
                        is(&[(0, &joined), (gap, &end)], gives);
                        // Its Esc by itself. An `x` could be a graphics answer's own.
                        if typed.len() > 1 && !(typed == b"\x1bx" && answer == GRAPHICS) {
                            let (esc, rest) = typed.split_at(1);
                            let gives = if gives == "<up>" { "\x1b[A" } else { gives };
                            // Behind all that the answer says, an Esc is its end's. Behind
                            // that one it's a key.
                            let said = answer.len() - if answer.ends_with(b"\\") { 2 } else { 1 };
                            let gives = if cut == said { &gives[1..] } else { gives };
                            let pieces = [(0, &start[..]), (10, esc), (90, rest), (170, &end[..])];
                            is(&pieces, gives);
                        }
                    }
                }
            }
        }
    }

    /// The wheel, a click and a drag wait for no answer, though one is asked for and hasn't come,
    /// or has come in part. Only behind an Esc, which may start it, do they wait with that, to
    /// come in order: 250 ms from the question, however long the wheel goes on.
    #[cfg(unix)]
    #[test]
    fn the_wheel_waits_for_no_answer() {
        let wheel: &[u8] = b"\x1b[<65;12;5M";
        let drag: &[u8] = b"\x1b[<32;12;5M";
        for (sent, gives) in [
            (wheel, "<mouse>"),
            (drag, "<mouse>"),
            (CLICK, "<click>"),
            (MOVE, "<move>"),
        ] {
            for first in [&b"a"[..], b"\x1b]11;rgb:10"] {
                let heard = Wire::new(&[(0, first), (20, sent)]).heard(HELD, 0, 0);
                assert_eq!(heard.at(gives), 20, "{gives} behind {first:?}");
            }
            // Nor for an Esc pressed right after it, read with it or a moment later.
            for esc in [&b"\x1b"[..], b"\x1b\x1b"] {
                let heard = Wire::new(&[(20, &[sent, esc].concat()[..])]).heard(250, 0, 0);
                assert_eq!(heard.at(gives), 20, "{gives} before {esc:?}");
                assert_eq!((heard.at("\x1b"), heard.colour), (250, None));
            }
        }
        let mut pieces = vec![(0, &b"\x1b"[..]), (10, CLICK)];
        pieces.extend((2..200).map(|n| (n * 10, wheel)));
        let heard = Wire::new(&pieces).heard(250, 0, 0);
        assert!(heard.text().starts_with("\x1b<click><release><mouse>"));
        assert_eq!((heard.at("\x1b"), heard.at("<click>")), (250, 250));
        let wheels = heard.given.iter().filter(|(_, text)| text == "<mouse>");
        let late: Vec<u64> = wheels.map(|(at, _)| *at).collect();
        assert_eq!(late.len(), 198);
        assert_eq!(
            late[198 - 174..],
            (26..200).map(|n| n * 10).collect::<Vec<_>>()
        );
    }

    /// An Esc that may be an answer's start is given when its time is up, and what came behind it
    /// right after it, in order, though the mouse goes on moving for seconds (codex-review on
    /// ae30b8f64, 1).
    #[cfg(unix)]
    #[test]
    fn an_esc_comes_in_time_through_moves_that_go_on() {
        let (down, up) = CLICK.split_at(CLICK.len() / 2);
        let wheel: &[u8] = b"\x1b[<65;12;5M";
        for every in [5, 7, 50, 90] {
            // Read as a key at 60, 50 after its byte.
            let mut pieces = vec![(10, &b"\x1b"[..]), (230, down), (240, up), (245, wheel)];
            let moves = (1..).map(|n| 245 + n * every).take_while(|at| *at < 3300);
            pieces.extend(moves.clone().map(|at| (at, MOVE)));
            let heard = Wire::new(&pieces).heard(250, 0, 0);
            assert_eq!(heard.typed(), "\x1b<click><release><mouse>", "{every}");
            for what in ["\x1b", "<click>", "<release>", "<mouse>"] {
                assert_eq!(heard.at(what), 250, "{what} with moves each {every} ms");
            }
            let given = heard.given.iter().filter(|(_, text)| text == "<move>");
            let given: Vec<u64> = given.map(|(at, _)| *at).collect();
            let wanted: Vec<u64> = moves.map(|at| at.max(250)).collect();
            assert_eq!(given, wanted, "a move by itself waits for nothing");
        }
    }

    /// An Esc and a press before an answer that begins after them have their own time, though that
    /// answer is one for certain by then: nothing after them comes first, and the answer is whole,
    /// or lost, as it would be (codex-review on 2275c183d, 1).
    #[cfg(unix)]
    #[test]
    fn an_answer_that_begins_holds_nothing_from_before_it() {
        let (down, up) = CLICK.split_at(CLICK.len() / 2);
        let wheel: &[u8] = b"\x1b[<65;12;5M";
        for tail in [&b"/11/14\x07"[..], b"/11/14\x1b\\", b""] {
            let pieces = [
                (0, &b"\x1b"[..]),
                (80, down),
                (100, b"\x1b]11;rgb:10"),
                (120, up),
                (140, wheel),
                (400, MOVE),
                (500, tail),
                (600, CLICK),
            ];
            let heard = Wire::new(&pieces).heard(250, 0, 0);
            let given: Vec<(u64, &str)> = (heard.given.iter())
                .map(|(at, text)| (*at, text.as_str()))
                .collect();
            let wanted = [
                (250, "\x1b"),
                (250, "<click>"),
                (250, "<release>"),
                (250, "<mouse>"),
                (400, "<move>"),
                (600, "<click>"),
                (600, "<release>"),
            ];
            assert_eq!(given, wanted, "{tail:?}");
            let colour = (!tail.is_empty()).then(|| "rgb:10/11/14".to_string());
            assert_eq!(heard.colour, colour, "{tail:?}");
        }
        // Another that may start as its time is up keeps none of it, whatever is read behind that
        // at once: those two wait together (codex-review on abe46471e).
        for (sent, gives) in [(up, "<release>"), (down, "<click>"), (wheel, "<mouse>")] {
            let pieces = [(0, &b"\x1b"[..]), (80, down), (250, b"\x1b]"), (250, sent)];
            let heard = Wire::new(&pieces).heard(250, 0, 0);
            let given: Vec<(u64, &str)> = (heard.given.iter())
                .map(|(at, text)| (*at, text.as_str()))
                .collect();
            let wanted = [
                (250, "\x1b"),
                (250, "<click>"),
                (350, "\x1b]"),
                (350, gives),
            ];
            assert_eq!(given, wanted);
        }
    }

    /// Behind all that an answer says an ESC is its end's: no press of Esc comes of it, however
    /// late the rest is, and a click right behind it goes at once. Behind a part of one it's
    /// undecided: a key in its time, and the click after it.
    #[cfg(unix)]
    #[test]
    fn an_end_cut_behind_its_esc_is_no_press() {
        let (down, _) = CLICK.split_at(CLICK.len() / 2);
        let wheel: &[u8] = b"\x1b[<65;12;5M";
        for answer in [COLOUR, b"\x1b]11;rgb:10/11/14\x1b\\", GRAPHICS] {
            let (start, end) = answer.split_at(answer.len() - 1);
            for (mouse, gives) in [(down, "<click>"), (wheel, "<mouse>")] {
                for rest in [120, 700, 1900] {
                    let pieces = [(0, start), (100, mouse), (rest, end), (2500, b"y")];
                    let heard = Wire::new(&pieces).heard(250, 0, 0);
                    assert_eq!(heard.text(), format!("{gives}y"), "{rest}");
                    assert_eq!(heard.at(gives), 100);
                    assert_eq!(heard.colour, colour_of(answer));
                }
            }
            // The rest never comes.
            let heard = Wire::new(&[(0, start), (2500, b"y")]).heard(250, 0, 0);
            assert_eq!(
                (heard.text().as_str(), heard.colour),
                ("y", colour_of(answer))
            );
        }
        // Known: nobody can say whether an error's words are all there, so its end's is given.
        let error: &[u8] = b"\x1b_Gi=31;ENOENT:gone\x1b";
        let heard =
            Wire::new(&[(0, error), (100, down), (700, b"\\"), (1000, b"y")]).heard(250, 0, 0);
        assert_eq!(
            heard.text(),
            "\x1b<click>y",
            "its rest ends it, and isn't typed"
        );
        assert_eq!(heard.at("<click>"), 250);
        let (start, end) = COLOUR.split_at(COLOUR.len() - 4);
        let pieces = [(0, start), (10, b"\x1b"), (100, down), (700, end)];
        let heard = Wire::new(&pieces).heard(250, 0, 0);
        assert_eq!(heard.text(), "\x1b<click>");
        assert_eq!((heard.at("\x1b"), heard.at("<click>")), (250, 250));
        assert_eq!(heard.colour, colour_of(COLOUR));
    }

    /// The same where the wait at start-up read a part of it, wherever that ended (codex-review on
    /// 4c7715a28, 1).
    #[cfg(unix)]
    #[test]
    fn an_end_behind_what_a_wait_read_is_no_press() {
        let (down, _) = CLICK.split_at(CLICK.len() / 2);
        for answer in [COLOUR, b"\x1b]11;rgb:10/11/14\x1b\\", GRAPHICS] {
            let all = answer.len();
            for cut in 1..all {
                let (waited, rest) = answer.split_at(cut);
                let (rest, end) = rest.split_at(all - cut - 1);
                let pieces = [(10, rest), (100, down), (700, end), (1500, b"y")];
                let heard = Wire::new(&pieces).heard_after(waited, 250);
                assert_eq!(heard.text(), "<click>y", "a wait read up to {cut}");
                assert_eq!(heard.at("<click>"), 100, "a wait read up to {cut}");
                // Its end never comes.
                let heard = Wire::new(&pieces[..2]).heard_after(waited, 250);
                assert_eq!(heard.text(), "<click>", "a wait read up to {cut}");
            }
        }
    }

    /// And where the wait ended inside an answer that stood inside another (codex-review on
    /// 7325b5c1d, 1).
    #[cfg(unix)]
    #[test]
    fn an_end_behind_two_answers_a_wait_began_is_no_press() {
        let cuts: [(&[u8], &[u8]); 7] = [
            (b"\x1b]11;rgb:10/\x1b[6;", b"20;10t11/14\x1b"),
            (b"\x1b]11;rgb:10/11/14\x1b[6;", b"20;10t\x1b"),
            // Right behind the inner one's ESC.
            (b"\x1b]11;rgb:10/\x1b", b"[6;20;10t11/14\x1b"),
            (b"\x1b]11;rgb:10/11/14\x1b", b"[6;20;10t\x1b"),
            // The device attributes, as well.
            (b"\x1b]11;rgb:10/\x1b[?6", b"2c11/14\x1b"),
            (b"\x1b]11;rgb:10/\x1b", b"[?62c11/14\x1b"),
            (b"\x1b]11;rgb:10/11/14\x1b", b"[?62c\x1b"),
        ];
        let (down, _) = CLICK.split_at(CLICK.len() / 2);
        for (waited, rest) in cuts {
            let pieces = [(10, rest), (100, down), (700, b"\\"), (1500, b"y")];
            let heard = Wire::new(&pieces).heard_after(waited, 250);
            let given = [(100, "<click>".to_owned()), (1500, "y".to_owned())];
            let what = String::from_utf8_lossy(waited);
            assert_eq!(heard.given, given, "{what}");
            // Asked before the loop, they answer nothing that the loop asks.
            assert_eq!(heard.told, "", "{what}");
        }
    }

    /// One end uses up one ESC: a letter behind it says that nothing more of it comes, and each
    /// Esc pressed after that arrives (codex-review on 4c7715a28, 2).
    #[cfg(unix)]
    #[test]
    fn an_end_that_never_came_takes_one_esc_at_most() {
        let (start, _) = COLOUR.split_at(COLOUR.len() - 1);
        let typed: [(u64, &[u8]); 4] = [(300, b"x"), (500, b"\x1b"), (800, b"y"), (1000, b"\x1b")];
        // The fork holds an Esc for 50 ms, and it may start an answer for 100 more.
        let given = [(300, "x"), (650, "\x1b"), (800, "y"), (1150, "\x1b")];
        let given = given.map(|(at, text)| (at, text.to_owned()));
        let heard = Wire::new(&[&[(0, start)][..], &typed].concat()).heard(250, 0, 0);
        assert_eq!(heard.given, given);
        let heard = Wire::new(&typed).heard_after(start, 250);
        assert_eq!(heard.given, given);
    }

    /// From the bytes, as handed out: one answer in pieces with Esc and the mouse between them, at
    /// random. No more Escs come than were pressed, by any moment, and the answer is whole.
    #[cfg(unix)]
    #[test]
    fn no_more_escs_come_than_were_pressed() {
        let seed = std::env::var("CELLIX_SEED").map_or(1, |seed| seed.parse().unwrap());
        for seed in seed..seed + 3000_u64 {
            let mut state = seed ^ 0x9e37_79b9_7f4a_7c15;
            let mut any = |below: usize| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                usize::try_from(state >> 33).unwrap() % below
            };
            let answer = [COLOUR, b"\x1b]11;rgb:10/11/14\x07", GRAPHICS][any(3)];
            let mut cuts: Vec<usize> = (0..=any(3))
                .map(|_| answer.len() - 1 - any(answer.len() - 5).min(any(answer.len())))
                .collect();
            cuts.push(answer.len());
            cuts.sort_unstable();
            cuts.dedup();
            let (mut at, mut from) = ([0, 30, 200, 300][any(4)], 0);
            // The first piece may have been read by a wait, before the loop.
            let waited: &[u8] = if any(2) == 0 { &answer[..cuts[0]] } else { b"" };
            if !waited.is_empty() {
                at = 0;
            }
            let mut last = at + 1800;
            let mut pieces: Vec<(u64, &[u8])> = Vec::new();
            let mut presses = Vec::new();
            for cut in cuts {
                // An Esc less than 50 ms before a letter is Alt with that, as from any keyboard.
                if pieces.last().is_some_and(|one| one.1 == b"\x1b") {
                    (at, last) = (at + 60, last + 60);
                }
                if from > 0 || waited.is_empty() {
                    pieces.push((at, &answer[from..cut]));
                }
                from = cut;
                for _ in 0..any(4) {
                    at = last.min(at + [0, 10, 40, 90, 150, 300][any(6)]);
                    let press: [&[u8]; 4] = [b"\x1b", b"\x1b", MOVE, CLICK];
                    pieces.push((at, press[any(4)]));
                    if pieces.last().unwrap().1 == b"\x1b" {
                        presses.push(at);
                    }
                }
                at = last.min(at + [0, 60, 300][any(3)]);
            }
            let what = format!("CELLIX_SEED={seed}: {waited:?}, {}", shown(&pieces));
            let heard = if waited.is_empty() {
                let heard = Wire::new(&pieces).heard(250, 0, 0);
                assert_eq!(heard.colour, colour_of(answer), "{what}");
                heard
            } else {
                Wire::new(&pieces).heard_after(waited, 250)
            };
            let escs = heard.given.iter().filter(|(_, text)| text == "\x1b");
            for (n, (at, _)) in escs.enumerate() {
                let pressed = presses.iter().filter(|one| *one <= at).count();
                assert!(n < pressed, "one at {at} that nobody pressed, {what}");
            }
            let typed = heard
                .given
                .iter()
                .find(|(_, text)| !matches!(&**text, "\x1b" | "<move>" | "<click>" | "<release>"));
            assert_eq!(typed, None, "{what}");
        }
    }

    /// From the bytes: whatever comes at random, keys and answers cut anywhere, inside each other
    /// or with their ends lost, all of the mouse comes in its order, each at once or within the
    /// time of what may have been keys before it.
    #[cfg(unix)]
    #[test]
    fn the_mouse_is_neither_overtaken_nor_late() {
        let seed = std::env::var("CELLIX_SEED").map_or(1, |seed| seed.parse().unwrap());
        let answers: [&[u8]; 5] = [
            COLOUR,
            b"\x1b]11;rgb:10/11/14\x07",
            GRAPHICS,
            b"\x1b[?62;22c",
            b"\x1b[6;37;17t",
        ];
        for seed in seed..seed + 3000_u64 {
            let mut state = seed ^ 0x9e37_79b9_7f4a_7c15;
            let mut any = |below: usize| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                usize::try_from(state >> 33).unwrap() % below
            };
            let (mut at, mut pieces) = (0, Vec::<(u64, Vec<u8>)>::new());
            let mut rest: Vec<&[u8]> = Vec::new();
            for n in 1..=2 + any(12) {
                at += [0, 0, 10, 50, 80, 100, 150, 250, 2200][any(9)];
                let piece = match any(10) {
                    0..=3 => {
                        let kind = ["0;{}M", "0;{}m", "65;{}M", "35;{}M", "32;{}M"][any(5)];
                        let place = format!("{n};5");
                        format!("\x1b[<{}", kind.replace("{}", &place)).into_bytes()
                    }
                    4 | 5 => b"\x1b".to_vec(),
                    9 => b"\x1b]".to_vec(),
                    6 => b"x1[]_\\"[any(6)..][..1].to_vec(),
                    7 if !rest.is_empty() => rest.remove(any(rest.len())).to_vec(),
                    _ => {
                        let answer = answers[any(answers.len())];
                        let (start, end) = answer.split_at(1 + any(answer.len() - 1));
                        rest.push(end);
                        start.to_vec()
                    }
                };
                pieces.push((at, piece));
            }
            let pieces: Vec<(u64, &[u8])> = (pieces.iter())
                .map(|(at, piece)| (*at, &piece[..]))
                .collect();
            // What the fork makes of it, and when.
            let alone = Wire::new(&pieces);
            let (mut came, mut read) = (Vec::new(), Vec::new());
            while alone.poll(Duration::from_secs(5)) {
                for event in alone.events.borrow_mut().drain(..) {
                    if let ct::Event::Mouse(mouse) = &event {
                        came.push((alone.now.get(), mouse.column));
                    }
                    if !matches!(event, ct::Event::CellSize(..) | ct::Event::DeviceAttributes) {
                        read.push(as_text(&event));
                    }
                }
            }
            let heard = Wire::new(&pieces).heard(250, 0, 0);
            let what = format!("CELLIX_SEED={seed}: {}", shown(&pieces));
            let columns = |mice: &[(u64, u16)]| mice.iter().map(|one| one.1).collect::<Vec<_>>();
            assert_eq!(columns(&heard.mice), columns(&came), "{what}");
            // The keys among them, too: what's given is what was read, in that order, less the
            // answers.
            let mut read = read.iter();
            for (at, text) in &heard.given {
                let next = read.any(|one| one == text);
                assert!(next, "{text:?} at {at} out of its turn, {what}");
            }
            for ((given, column), (came, _)) in heard.mice.iter().zip(&came) {
                let most = (came + 100).max(250);
                assert!(
                    (*came..=most).contains(given),
                    "{column} at {given}, {what}"
                );
            }
        }
    }

    /// What goes past an Esc that's held, such as word of the window's focus, keeps it no longer:
    /// with that read without a pause, the Esc and the click behind it are given in their time.
    #[cfg(unix)]
    #[test]
    fn what_goes_past_an_esc_keeps_it_no_longer() {
        let (down, _) = CLICK.split_at(CLICK.len() / 2);
        let mut pieces = vec![(10, &b"\x1b"[..]), (100, down)];
        pieces.extend((21..200).map(|n| (n * 5, &b"\x1b[I"[..])));
        // Each takes 5 ms, so there's always another.
        let heard = Wire::new(&pieces).heard(250, 0, 5);
        assert_eq!(heard.text().replace("<focus>", ""), "\x1b<click>");
        let (esc, click) = (heard.at("\x1b"), heard.at("<click>"));
        assert!((250..=270).contains(&esc) && esc == click, "{esc} {click}");
    }

    /// A message cut after its end's ESC goes on however long the pause, and what's no byte of it
    /// ends it, as it did before an answer was asked for: Enter, a click or the wheel is given in
    /// that Esc's time at the latest, through moves that go on and in a quiet gap as well, and
    /// the terminal can be asked again (codex-review on ae30b8f64, 1).
    #[cfg(unix)]
    #[test]
    fn a_cut_message_is_ended_by_what_isnt_its() {
        let cut: &[u8] = b"\x1b]5113;ac=data\x1b";
        for rest in [20, 400, 5000] {
            let heard = Wire::new(&[(0, cut), (rest, b"\\")]).heard_in_a_transfer(250);
            assert_eq!(heard.messages, ["ac=data"], "its end {rest} ms later");
            assert_eq!(heard.text(), "");
        }
        let (down, _) = CLICK.split_at(CLICK.len() / 2);
        let wheel: &[u8] = b"\x1b[<65;12;5M";
        for (sent, gives) in [
            (&b"\r"[..], "<enter>"),
            (down, "<click>"),
            (wheel, "<mouse>"),
        ] {
            for (at, comes) in [(100, 250), (240, 250), (400, 400), (1000, 1000)] {
                for moves in [false, true] {
                    let mut pieces = vec![(0, cut), (at, sent)];
                    let after = (1..60).map(|n| (at + n * 50, MOVE));
                    pieces.extend(after.filter(|_| moves));
                    // Its end is lost, or comes once it's no message any more.
                    let heard = Wire::new(&pieces).heard_in_a_transfer(250);
                    let what = format!("{gives} at {at}, moves {moves}");
                    assert_eq!(heard.at(gives), comes, "{what}");
                    assert_eq!(heard.typed(), gives, "{what}");
                    assert!(heard.messages.is_empty(), "{what}");
                }
            }
        }
    }

    /// An answer whose end is lost has 2 s, and then what's typed arrives: with a mouse that never
    /// rests, though something is always there to read; and after a quiet time, the first key.
    #[cfg(unix)]
    #[test]
    fn an_answer_that_never_ends_is_given_up() {
        for answer in [&COLOUR[..COLOUR.len() - 2], &GRAPHICS[..GRAPHICS.len() - 2]] {
            for cut in 5..=answer.len() {
                let start = [b"a", &answer[..cut]].concat();
                let what = shown(&[(0, &start)]);
                // Moves every 4 ms, each of which the loop takes as long to read, or none.
                for takes in [0, 4] {
                    let mut pieces: Vec<(u64, &[u8])> = vec![(0, &start)];
                    pieces.extend((1..900).map(|n| (n * 4, MOVE)));
                    let at = pieces.iter().position(|(at, _)| *at == 2100).unwrap();
                    pieces.insert(at, (2100, b"x"));
                    pieces.push((3600, b"y"));
                    let heard = Wire::new(&pieces).heard(250, 0, takes);
                    assert_eq!(heard.typed(), "axy", "{takes} ms, {what}");
                    assert_eq!(heard.text().matches("<move>").count(), 899, "{what}");
                    let late = heard.at("x") - 2100;
                    let most = if takes == 0 { 0 } else { 300 };
                    assert!(late <= most, "x {late} ms late, {what}");
                }
                // Nothing at all comes, and then the first key, even one that ends an answer.
                for key in ["x", "1", "\x07", "\x1b"] {
                    let pieces = [(0, &start[..]), (5000, key.as_bytes()), (6000, b"y")];
                    let heard = Wire::new(&pieces).heard(250, 0, 0);
                    assert_eq!(heard.text(), format!("a{key}y"), "{what}");
                }
                // An Esc pressed in it is given with no key behind it.
                let heard = Wire::new(&[(0, &start), (500, b"\x1b")]).heard(250, 0, 0);
                if cut < answer.len() {
                    // Read at 550, it has as long as any other: 100 ms.
                    assert_eq!(heard.text(), "a\x1b", "{what}");
                    assert_eq!(heard.at("\x1b"), 650, "{what}");
                } else {
                    // Behind all it says, it's taken for the end that was lost.
                    assert_eq!(heard.text(), "a", "{what}");
                }
                // What's typed before that is taken for the answer's, as in the releases.
                let heard = Wire::new(&[(0, &start), (1000, b"1"), (2500, b"y")]).heard(250, 0, 0);
                assert_eq!(
                    (heard.typed().as_str(), heard.colour),
                    ("ay", None),
                    "{what}"
                );
            }
        }
    }

    /// All of an answer was there while the loop drew for longer than it has: none of it's typed,
    /// and what came with it is. With its end lost, all that came since is typed.
    #[cfg(unix)]
    #[test]
    fn an_answers_end_that_was_there_already_is_heard_after_a_long_draw() {
        let long = [b"\x1b_Gi=31;ENOENT:", &[b'n'; 900][..], b"\x1b\\"].concat();
        for answer in [COLOUR, b"\x1b]11;rgb:ffff/fefe/fdfd\x07", GRAPHICS, &long] {
            for cut in 5..answer.len().min(40) {
                let (start, end) = answer.split_at(cut);
                let start = [b"a", start].concat();
                let end = [end, b"b"].concat();
                let pieces = [(0, &start[..]), (100, CLICK), (120, &end)];
                let heard = Wire::new(&pieces).heard(250, 3000, 0);
                let what = shown(&pieces);
                assert_eq!(heard.text(), "a<click><release>b", "{what}");
                assert_eq!(heard.colour, colour_of(answer), "{what}");
                let pieces = [(0, &start[..]), (100, b"xy"), (120, CLICK), (140, b"z")];
                let heard = Wire::new(&pieces).heard(250, 3000, 0);
                // Nor its end's ESC: all it says was there.
                assert_eq!(heard.text(), "axy<click><release>z", "{what}");
            }
        }
    }

    /// What's typed, in any pieces and at any pace, comes as the fork alone gives it, in order,
    /// though answers are asked for: 3000 at random, the seed named on red.
    #[cfg(unix)]
    #[test]
    fn typing_at_random_comes_as_typed() {
        let seed = std::env::var("CELLIX_SEED").map_or(20_251_225, |seed| seed.parse().unwrap());
        for seed in seed..seed + 3000 {
            let mut state = seed ^ 0x9e37_79b9_7f4a_7c15_u64;
            let mut any = |below: usize| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                usize::try_from(state >> 33).unwrap() % below
            };
            let bits: [&[u8]; 16] = [
                b"\x1b", b"\x1b", b"\x1b", b"[", b"]", b"_", b"1", b"11", b"x", b"?", b"G", b"\\",
                b"6;", b"2", b"\x1b[A", MOVE,
            ];
            let (mut at, mut pieces) = (0, Vec::new());
            for _ in 0..=any(9) {
                at += [0, 10, 80, 400][any(4)];
                pieces.push((at, bits[any(bits.len())]));
            }
            let plain = Wire::new(&pieces).keys_alone();
            let heard = Wire::new(&pieces).heard(250, 0, 0);
            assert_eq!(
                heard.text(),
                plain,
                "CELLIX_SEED={seed}: {}",
                shown(&pieces)
            );
        }
    }

    /// An Esc that comes as two ESC bytes is one press: with nothing asked, with a question out and
    /// with its answers owed, whatever comes behind it. In the midst of an answer cut anywhere it's
    /// no more presses than the same bytes are as keys: cut right behind an ESC of the answer's own,
    /// that's one more, which nobody can tell from a press.
    #[cfg(unix)]
    #[test]
    fn an_esc_read_as_two_is_one_press() {
        let escs = |text: &str| text.matches('\x1b').count();
        let mut wrong = Vec::new();
        for (after, given) in [
            ("", ""),
            ("j", "j"),
            ("[O", "<left>"),
            ("\x1b[A", "<up>"),
            ("\x1b[<35;12;5M", "<move>"),
            ("\x1b", "\x1b"),
        ] {
            for gap in [15, 80, 400] {
                // As the question goes out, past its time, and with nothing to come any more.
                for at in [0, 100, 1000, 21_300] {
                    // Later than an Esc is held, that's no sequence's rest.
                    let given = if after == "[O" && gap > 15 {
                        "[O"
                    } else {
                        given
                    };
                    let pieces = [(at, &b"\x1b\x1b"[..]), (at + gap, after.as_bytes())];
                    let text = Wire::new(&pieces).heard(250, 0, 0).text();
                    // The window's going behind another may go past an Esc that's held.
                    let past = given == "<left>" && text == "<left>\x1b";
                    if text != format!("\x1b{given}") && !past {
                        wrong.push(format!("{after:?} at {at} and {gap} more: {text:?}"));
                    }
                }
            }
        }
        let bell = b"\x1b]11;rgb:1010/1111/1414\x07";
        let size = b"\x1b[6;37;17t\x1b[?62;22c";
        for answer in [COLOUR, bell, GRAPHICS, size] {
            for cut in 1..answer.len() {
                let (start, end) = answer.split_at(cut);
                let end = [end, b"x"].concat();
                for (first, next) in [(10, 10), (10, 80), (10, 200), (80, 10), (80, 80)] {
                    let pieces = [
                        (0, start),
                        (first, &b"\x1b\x1b"[..]),
                        (first + next, &end[..]),
                    ];
                    let heard = Wire::new(&pieces).heard(250, 0, 0).text();
                    let keys = Wire::new(&pieces).keys_alone();
                    if escs(&heard) > escs(&keys) {
                        wrong.push(format!("{}: {heard:?}, as keys {keys:?}", shown(&pieces)));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), wrong.join("\n"));
    }

    /// A cell's size, or the attributes behind it, cut after its Esc is told in its place among
    /// what's typed, though no paste events are on. A `c` typed behind a report's start that was
    /// given back is a letter.
    #[cfg(unix)]
    #[test]
    fn a_cells_answer_cut_after_its_esc_is_told_in_its_place() {
        let asked = || {
            let mut replies = cellix_term::Replies::default();
            replies.asked_cell(Instant::now() + Duration::from_secs(60));
            replies
        };
        let given = |pieces: &[(u64, &str)]| read_asking_with(Osc::new(false), asked(), pieces).0;
        assert_eq!(given(&[(0, "a\x1b"), (80, "[6;40;21tb")]), "aSb");
        assert_eq!(given(&[(0, "\x1b"), (80, "[?62;22cx")]), "Dx");
        assert_eq!(given(&[(0, "\x1b[?62;"), (80, "22c")]), "\x1b[?62;22c");
    }

    /// An answer whose Esc was given as a key before the rest came is put together here, as
    /// each piece comes. One that began `ESC [ ?` in one piece and stopped has had its time where
    /// it was read: it's keys at once (codex-review on c120c0ea4, 2), and so is the rest, however
    /// soon it's there (on 1041eac99, 1).
    #[cfg(unix)]
    #[test]
    fn a_reports_rest_is_waited_for_once() {
        for (start, end) in [("[?62;", "22c"), ("[?997;", "1n"), ("[?1016;", "2$y")] {
            let end = format!("{end}x");
            // The rest right behind that Esc or later.
            for next in [0, 1, 80] {
                let (given, _) = read_apart(&[(0, "\x1b"), (next, start), (next + 20, &end)]);
                // The attributes are told, as whole ones are. The others are nobody's.
                let told = if start == "[?62;" { "Dx" } else { "x" };
                assert_eq!(given, told, "{start} after {next} ms");
            }
            let whole = format!("\x1b{start}");
            let (given, waited) = read_apart(&[(0, &whole)]);
            assert_eq!(given, whole);
            assert!(waited < Duration::from_millis(1), "{start}: {waited:?}");
            for next in [0, 1, 80] {
                let (given, _) = read_apart(&[(0, &whole), (next, &end)]);
                assert_eq!(given, format!("{whole}{end}"), "after {next} ms");
            }
        }
        // An Esc alone has its moment.
        let (given, waited) = read_apart(&[(0, "\x1b")]);
        assert_eq!(given, "\x1b");
        assert!(waited >= OSC_PATIENCE);
    }

    /// The colour's answer, cut anywhere, is the terminal's as long as its question waits: longer
    /// than what's held waits otherwise. Then a start that's no more than keys is given as typed.
    #[cfg(unix)]
    #[test]
    fn the_colours_answer_is_held_as_long_as_its_question() {
        let answer = "\x1b]11;rgb:1010/1111/1414\x07";
        let asking = || {
            let mut replies = cellix_term::Replies::default();
            replies.asked(Instant::now() + Duration::from_millis(250));
            replies
        };
        for cut in 1..answer.len() {
            let (start, rest) = (&answer[..cut], format!("{}x", &answer[cut..]));
            let (given, _) = read_asking(asking(), &[(0, start), (200, &rest)]);
            assert_eq!(given, "x", "cut at {cut}");
        }
        for typed in ["\x1b", "\x1b]1"] {
            let (given, waited) = read_asking(asking(), &[(0, typed)]);
            assert_eq!(given, typed);
            assert!(waited <= Duration::from_millis(250), "{waited:?}");
        }
        // Answered, nothing waits for it any more.
        let whole = format!("{answer}\x1b[A");
        let (given, waited) = read_asking(asking(), &[(0, &whole)]);
        assert_eq!(given, "\x1b[A");
        assert!(waited < Duration::from_millis(1), "{waited:?}");
    }

    /// A resize is a signal's, and a cell's size, the device attributes and the window's coming and
    /// going are the terminal's: none ends an answer or a message that it comes in the midst of.
    /// Nor does a pause in a message's end, or an answer within one, cut after its Esc.
    #[cfg(unix)]
    #[test]
    fn a_resize_or_a_pause_ends_no_answer_and_no_message() {
        let key = |c: char| match c {
            '\x1b' => ct::Event::Key(KeyCode::Esc.into()),
            '\x07' => ct::Event::Key(ct::KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL)),
            c => ct::Event::Key(KeyCode::Char(c).into()),
        };
        let passing = [
            ct::Event::Resize(90, 30),
            ct::Event::CellSize(17, 37),
            ct::Event::DeviceAttributes,
            ct::Event::FocusGained,
            ct::Event::FocusLost,
        ];
        let read = |passes: &ct::Event, transfer: bool, pieces: &[&str]| {
            let (mut osc, mut replies) = (Osc::new(!transfer), cellix_term::Replies::default());
            osc.transfer_on = transfer;
            replies.asked(Instant::now() + Duration::from_secs(60));
            let (mut given, mut said) = (Vec::new(), Vec::new());
            for piece in pieces {
                let last = piece.chars().count() - 1;
                let events = piece.chars().map(key).enumerate();
                for (at, event) in events.chain([(last, passes.clone())]) {
                    // Nothing more there, however long it's waited for, once a piece is read.
                    let poll = |_| Ok(at < last);
                    let (events, _) = read_from(
                        (|| Ok(event), poll, Instant::now),
                        &mut osc,
                        &mut replies,
                        &mut said,
                        false,
                    )
                    .unwrap();
                    given.extend(events.into_iter().filter(|event| event != passes));
                }
            }
            (given, said, replies.take_background())
        };
        let answer = "\x1b]11;rgb:1010/1111/1414\x07";
        let colour = Some(b"rgb:1010/1111/1414".to_vec());
        for passes in passing {
            let (given, said, heard) =
                read(&passes, false, &["\x1b]11;rgb:10", "10/1111/1414\x07"]);
            assert_eq!((given.len(), said.len(), heard), (0, 0, colour.clone()));
            for (transfer, start) in [(false, "\x1b]5522;"), (true, "\x1b]5113;")] {
                let begun = format!("{start}one ");
                let (given, said, _) = read(&passes, transfer, &[&begun, "two\x1b", "\\"]);
                assert_eq!(given, [], "{start}");
                assert_eq!(said.len(), 1, "{start}");
                assert_eq!(said[0].1, "one two", "{start}");
                let (given, said, heard) = read(
                    &passes,
                    transfer,
                    &[&begun, "\x1b", &answer[1..], "two\x1b\\"],
                );
                assert_eq!(given, [], "{start}");
                assert_eq!(said[0].1, "one two", "{start}");
                assert_eq!(heard, colour, "{start}");
            }
        }
    }

    /// An Esc is held for the colour's answer till 250 ms after that was asked, and for as long
    /// as any other time where that ends later: 100 ms from when it was read.
    #[cfg(unix)]
    #[test]
    fn an_esc_near_the_questions_end_waits_no_longer_than_ever() {
        // By when it's read as a key, 50 ms after its byte.
        for (read, comes) in [(50, 250), (60, 250), (149, 250), (150, 250), (280, 380)] {
            for moves in [false, true] {
                let mut pieces = vec![(read - 50, &b"\x1b"[..])];
                let after = (1..200).map(|n| (read + n * 10, MOVE));
                pieces.extend(after.filter(|_| moves));
                let heard = Wire::new(&pieces).heard(250, 0, 0);
                assert_eq!(heard.typed(), "\x1b");
                assert_eq!(heard.at("\x1b"), comes, "read at {read}, moves {moves}");
            }
        }
        assert_eq!(OSC_PATIENCE, Duration::from_millis(100));
    }

    /// As Cellix leaves, no wait for the rest of what's cut goes past the question's end.
    #[test]
    fn a_wait_has_an_end_as_cellix_leaves() {
        let now = Instant::now();
        let ms = Duration::from_millis;
        assert_eq!(no_later(ms(90), None, now), ms(90));
        assert_eq!(no_later(ms(90), Some(now + ms(200)), now), ms(90));
        assert_eq!(no_later(ms(90), Some(now + ms(20)), now), ms(20));
        assert_eq!(no_later(ms(90), Some(now), now + ms(1)), Duration::ZERO);
    }

    /// Desktop's window is looked at once a turn: a resize between two looks gave the new size to
    /// what tells a change, over a grid laid out for the old one (codex-review on #341).
    #[test]
    fn a_resize_between_two_looks_is_never_half_seen() {
        let (old, new) = ((100, 32, 1600, 1172), (126, 33, 2016, 1208));
        let looks = std::cell::Cell::new(0);
        let window = || {
            looks.set(looks.get() + 1);
            Some(if looks.get() == 1 { old } else { new })
        };
        let (lines, once) = looked(true, window, || Ok((126, 33))).unwrap();
        assert_eq!((lines, once), ((100, 32), Some(old)));
        assert_eq!(looks.get(), 1);
        // Its next turn sees the change.
        let mut kept = once;
        assert!(window_changed(&mut kept, window(), false));
        // Elsewhere, and where there's no telling, the lines are asked as before.
        let none = || -> Option<WindowSize> { None };
        assert_eq!(
            looked(true, none, || Ok((80, 24))).unwrap(),
            ((80, 24), None)
        );
        // A look that fails has the grid by the lines alone, and a resize may come behind it:
        // that settles nothing, and the next good look is a change, which settles.
        let mut kept = Some((90, 30, 1440, 1100));
        let mut asked = None;
        let mut turn = |once: Option<WindowSize>, regrid: bool| {
            if window_changed(&mut kept, once, regrid) {
                asked = Some(Instant::now());
            }
            (settled_unseen(once.is_some(), &mut asked), asked.is_some())
        };
        let (lines, once) = looked(true, none, || Ok((100, 32))).unwrap();
        assert_eq!((lines, once), ((100, 32), None));
        assert_eq!(turn(once, true), (false, true), "it stays due");
        assert_eq!(turn(once, false), (false, true));
        let (lines, once) = looked(true, || Some(new), || panic!("asked")).unwrap();
        assert_eq!((lines, once), ((126, 33), Some(new)));
        assert_eq!(turn(once, true), (true, false));
        // With a frame on the screen it's asked in its time.
        let mut asked = Some(Instant::now());
        assert!(!settled_unseen(false, &mut asked) && asked.is_some());
        let unasked = || -> Option<WindowSize> { panic!("asked") };
        let lines = looked(false, unasked, || Ok((80, 24))).unwrap();
        assert_eq!(lines, ((80, 24), None));
    }

    /// From the window's change no press is let through till a frame painted since that was
    /// settled is acknowledged: not at an older one's acknowledgement, a frame while it settles,
    /// or the size's coming, equal or not. A second change starts it again. It's said once.
    #[test]
    fn a_press_waits_for_a_frame_painted_since_the_window_settled() {
        let down = MouseEventKind::Down(MouseButton::Left);
        let now = sized(19);
        let mut aim = Aim::new(now);
        aim.painted(now);
        aim.hold();
        assert!(!aim.change(), "nothing was held down");
        assert_eq!(aim.misses(down, now), (true, true));
        // An older frame's, and one painted as it settles.
        aim.acknowledged();
        assert_eq!(aim.misses(down, now), (true, false), "said once");
        aim.painted(now);
        aim.hold();
        aim.acknowledged();
        assert!(aim.misses(down, now).0);
        // One painted before the size came, held as it does.
        aim.painted(now);
        aim.hold();
        assert!(aim.settled() && !aim.settled());
        assert!(aim.misses(down, now).0, "the size and a press in one read");
        aim.acknowledged();
        assert!(aim.misses(down, now).0);
        // Painted since, and the window changes again before that's acknowledged.
        aim.painted(now);
        aim.hold();
        assert!(!aim.change());
        aim.acknowledged();
        assert!(aim.misses(down, now).0);
        assert!(aim.settled());
        assert!(aim.misses(down, now).0);
        aim.painted(now);
        assert!(aim.misses(down, now).0);
        aim.hold();
        aim.acknowledged();
        assert_eq!(aim.misses(down, now), (false, false));
        // And said again at the next.
        aim.change();
        assert_eq!(aim.misses(down, now), (true, true));
    }

    /// The wheel and a passing pointer go on meanwhile. A button that was down drags nothing
    /// more, and its release comes where it was last, or where it was pressed for a server that
    /// doesn't let go of what it dragged.
    #[test]
    fn a_drag_ends_as_the_window_changes() {
        let left = MouseButton::Left;
        let at = |kind, x| MouseEvent {
            kind,
            x,
            y: 5,
            fine_x: f32::from(x),
            fine_y: 5.0,
            mods: Mods::default(),
        };
        let now = sized(19);
        for (dropped, x) in [(true, 60), (false, 3)] {
            let mut aim = Aim::new(now);
            assert!(!aim.misses(MouseEventKind::Down(left), now).0);
            aim.let_through(left, at(MouseKind::Left, 3));
            for x in [40, 60] {
                assert!(!aim.misses(MouseEventKind::Drag(left), now).0);
                aim.let_through(left, at(MouseKind::Drag, x));
            }
            assert!(aim.change(), "a drag to let go of");
            assert!(!aim.change(), "once");
            assert!(!aim.misses(MouseEventKind::ScrollDown, now).0);
            assert!(!aim.misses(MouseEventKind::Moved, now).0);
            assert_eq!(aim.misses(MouseEventKind::Drag(left), now), (true, false));
            assert!(!aim.misses(MouseEventKind::Up(left), now).0);
            let up = at(MouseKind::Up, 90);
            assert_eq!(aim.release(left, up, now, dropped), at(MouseKind::Up, x));
        }
        // Held till all is certain again, it still drags nothing, and its release is its own;
        // but a server that still has what it dragged would drop it there.
        for (dropped, x) in [(true, 90), (false, 3)] {
            let mut aim = Aim::new(now);
            assert!(!aim.misses(MouseEventKind::Down(left), now).0);
            aim.let_through(left, at(MouseKind::Left, 3));
            aim.let_through(left, at(MouseKind::Drag, 60));
            aim.change();
            aim.settled();
            aim.painted(now);
            aim.hold();
            aim.acknowledged();
            assert!(!aim.astray(now));
            assert!(aim.misses(MouseEventKind::Drag(left), now).0);
            assert!(!aim.misses(MouseEventKind::Up(left), now).0);
            let up = at(MouseKind::Up, 90);
            assert_eq!(aim.release(left, up, now, dropped), at(MouseKind::Up, x));
            // The next press is as any other.
            assert!(!aim.misses(MouseEventKind::Down(left), now).0);
            aim.let_through(left, at(MouseKind::Left, 7));
            assert!(!aim.misses(MouseEventKind::Drag(left), now).0);
            assert_eq!(aim.release(left, up, now, dropped), up);
        }
    }

    fn sized(width: usize) -> Placing {
        Placing {
            cell: Some((width, 40)),
            row: None,
        }
    }

    /// Once a frame at another size has been painted, a press may have been made on it: none
    /// answers, the first size come back or a third painted, till the latest is acknowledged.
    /// Then they do, so it never lasts (codex-review on 670a4bbf9, 2).
    #[test]
    fn a_press_answers_again_once_the_latest_frame_is_acknowledged() {
        let down = MouseEventKind::Down(MouseButton::Left);
        let mut aim = Aim::new(sized(19));
        for width in [21, 19, 23, 19] {
            aim.painted(sized(width));
            aim.hold();
            for now in [19, 21, 23] {
                assert!(aim.misses(down, sized(now)).0, "{width} painted, {now} now");
            }
        }
        aim.acknowledged();
        assert!(!aim.misses(down, sized(19)).0);
        // An acknowledgement of nothing new changes nothing.
        aim.painted(sized(21));
        aim.acknowledged();
        assert!(aim.misses(down, sized(19)).0 && aim.misses(down, sized(21)).0);
        aim.hold();
        // Painted under a scroll after it, and not held: it waits for its own.
        aim.painted(sized(23));
        aim.acknowledged();
        assert!(aim.misses(down, sized(21)).0 && aim.misses(down, sized(23)).0);
        aim.painted(sized(23));
        aim.hold();
        aim.acknowledged();
        assert!(!aim.misses(down, sized(23)).0);
    }

    /// A run that ends with an error says too what couldn't be written as it did: the comments
    /// of a waited file, each on its line, were dropped for the other error (#308).
    #[test]
    fn a_run_that_ends_with_an_error_still_says_the_comments() {
        let gone = || io::Error::new(io::ErrorKind::BrokenPipe, "the terminal has gone");
        let words = || io::Error::other("plan.md couldn't be written:\n- Line 1: a\n- Line 9: b");
        let said = both(Err(gone()), Err(words())).unwrap_err();
        assert_eq!(said.kind(), io::ErrorKind::BrokenPipe);
        assert_eq!(said.to_string(), format!("{}\n{}", gone(), words()));
        let one = |ended, finished| both(ended, finished).unwrap_err().to_string();
        assert_eq!(one(Err(gone()), Ok(())), gone().to_string());
        assert_eq!(one(Ok(()), Err(words())), words().to_string());
        assert!(both(Ok(()), Ok(())).is_ok());
    }

    /// A press the terminal says before the resize it had already reflowed for: while a
    /// dialog is timed, the read leaves it unseen before anything in it acts, by a resize
    /// anywhere in the read or by the size the terminal says now; with none timed, the
    /// terminal isn't asked (Codex's review of bde23a36, 3; claude-5 on #138, g).
    #[test]
    fn a_dialog_is_unseen_under_a_press_read_before_its_resize() {
        let press = ct::Event::Mouse(ct::MouseEvent {
            kind: ct::MouseEventKind::Down(ct::MouseButton::Left),
            column: 40,
            row: 20,
            modifiers: KeyModifiers::NONE,
        });
        let drawn = (100, 30);
        let read = [press.clone(), ct::Event::Resize(120, 30)];
        assert!(moved_under(&read, true, drawn, || Some(drawn)));
        // Reflowed, and not said yet.
        let alone = std::slice::from_ref(&press);
        assert!(moved_under(alone, true, drawn, || Some((120, 30))));
        assert!(moved_under(alone, true, drawn, || None));
        assert!(!moved_under(alone, true, drawn, || Some(drawn)));
        // No dialog timed: no system call, whatever came.
        assert!(!moved_under(&read, false, drawn, || panic!(
            "asked the terminal"
        )));
    }

    fn embedded_spaces() -> (tempfile::TempDir, Workspaces) {
        let dir = tempfile::tempdir().unwrap();
        let mut spaces = Workspaces::new(
            (100, 30),
            "test".into(),
            Box::new(|root, size| {
                let mut app = App::new(root, size);
                app.use_desktop("dark".into());
                Workspace {
                    space: app.into(),
                    server: None,
                }
            }),
        );
        spaces.bar = false;
        spaces.open(dir.path().to_owned());
        (dir, spaces)
    }

    /// A terminal that scrolls smoothly, or can't be written to.
    #[derive(Default)]
    struct Glides {
        gliding: bool,
        fails: bool,
        written: usize,
    }

    impl Backend for Glides {
        fn present(&mut self, _: &Grid, _: &mut dyn Write) -> io::Result<()> {
            if self.fails {
                return Err(io::Error::other("the terminal has gone"));
            }
            self.written += 1;
            Ok(())
        }

        fn gliding(&self) -> Option<Duration> {
            self.gliding.then_some(Duration::from_millis(8))
        }

        fn invalidate(&mut self) {}
    }

    /// A frame as the loop makes one, the last written `since` ago: what's to acknowledge.
    fn frame(
        spaces: &mut Workspaces,
        backend: &mut Glides,
        since: Duration,
    ) -> io::Result<(Grid, Option<crate::workspaces::Presented>)> {
        let (width, height) = spaces.size();
        let mut grid = Grid::new(width, height, spaces.space().background());
        spaces.draw(&mut grid);
        let written = put_up(backend, &grid, &mut Vec::new(), since)?;
        let gliding = backend.gliding().is_some();
        Ok((grid, seen_now(spaces, written, gliding)))
    }

    /// Presses Review's `[Accept]` where `grid` has it.
    fn accept(spaces: &mut Workspaces, grid: &Grid) {
        let (x, y) = (0..grid.height())
            .find_map(|y| {
                let row = grid.row_text(y);
                let at = row.find("[Accept]")?;
                Some((row[..at].chars().count() as u16 + 1, y))
            })
            .unwrap_or_else(|| panic!("no Accept:\n{}", grid.text()));
        spaces.handle(Event::Mouse(cellix_input::MouseEvent {
            kind: cellix_input::MouseKind::Left,
            x,
            y,
            fine_x: f32::from(x),
            fine_y: f32::from(y) + 0.5,
            mods: cellix_input::Mods::default(),
        }));
    }

    /// A window this process draws shows a change once it's written, whole: one that came under
    /// a scroll, drawn and not written, or written under the rows that move, isn't what a press
    /// on the old one's Accept answers, nor one whose write failed, nor one a waiting press was
    /// made before. After the scroll it's shown, and answered (codex-review on d84ae682a).
    #[test]
    fn a_change_drawn_and_not_written_takes_no_answer_till_it_is() {
        let (dir, mut spaces) = embedded_spaces();
        let path = dir.path().join("notes.txt");
        std::fs::write(&path, "notes\n").unwrap();
        let mut backend = Glides::default();
        let propose = |spaces: &mut Workspaces, text: &str| {
            let app = spaces.space_mut().as_local_mut().expect("local");
            app.propose_for_test(&path, text)
        };
        let _old = propose(&mut spaces, "first\n");
        let (old, shown) = frame(&mut spaces, &mut backend, SCROLL_PRESENT).unwrap();
        spaces.acknowledge(shown.expect("written"));
        for why in ["skipped", "under the scroll", "failed", "press waiting"] {
            let new = propose(&mut spaces, &format!("{why}\n"));
            (backend.gliding, backend.fails) = (why != "failed" && why != "press waiting", false);
            let written = backend.written;
            let since = match why {
                "skipped" => Duration::ZERO,
                _ => SCROLL_PRESENT,
            };
            backend.fails = why == "failed";
            let made = frame(&mut spaces, &mut backend, since);
            let mut waiting = None;
            match why {
                "failed" => assert!(made.is_err()),
                "press waiting" => waiting = Some(made.unwrap().1.expect("written")),
                _ => {
                    assert!(made.unwrap().1.is_none(), "{why}");
                    assert_eq!(backend.written > written, why != "skipped", "{why}");
                }
            }
            let unseen = |spaces: &Workspaces| spaces.app().view.draws.borrow().is_covered();
            // While rows move, none stands as seen: no button takes a press by where it stood.
            assert_eq!(unseen(&spaces), backend.gliding, "{why}");
            accept(&mut spaces, &old);
            assert!(new.try_recv().is_err(), "{why}: answered unseen");
            if let Some(waiting) = waiting {
                spaces.acknowledge(waiting);
            }
            // The scroll ends, and what was owed is written.
            (backend.gliding, backend.fails) = (false, false);
            let (grid, shown) = frame(&mut spaces, &mut backend, Duration::ZERO).unwrap();
            spaces.acknowledge(shown.expect("written"));
            assert!(!spaces.app().view.draws.borrow().is_covered(), "{why}");
            accept(&mut spaces, &grid);
            let answer = new.try_recv();
            assert!(answer.is_ok(), "{why}: {}", spaces.app().message_for_test());
            assert_eq!(answer.unwrap()[0], "FILE_SAVED", "{why}");
            std::fs::write(&path, "notes\n").unwrap();
            let _old = propose(&mut spaces, "first\n");
            let (_, shown) = frame(&mut spaces, &mut backend, SCROLL_PRESENT).unwrap();
            spaces.acknowledge(shown.expect("written"));
        }
    }

    /// A press on the old change's Accept, read after the look at the input that ran out of its
    /// time: the frame with the new one, presented before either, is acknowledged only once
    /// nothing that was waiting is left (codex-review on 91b07d51c, 3).
    #[test]
    fn a_press_at_the_end_of_a_split_read_goes_by_the_screen_before() {
        let (dir, mut spaces) = embedded_spaces();
        let path = dir.path().join("notes.txt");
        std::fs::write(&path, "notes\n").unwrap();
        let mut backend = Glides::default();
        let _old = (spaces.app_mut()).propose_for_test(&path, "first\n");
        let (old, shown) = frame(&mut spaces, &mut backend, SCROLL_PRESENT).unwrap();
        spaces.acknowledge(shown.expect("none waits"));
        let new = (spaces.app_mut()).propose_for_test(&path, "second\n");
        // Moves are waiting, and a press after them.
        let (_, shown) = frame(&mut spaces, &mut backend, SCROLL_PRESENT).unwrap();
        spaces.hold(shown.expect("written"));
        // The moves, for as long as a look may take; and a frame between the two.
        let (_, shown) = frame(&mut spaces, &mut backend, SCROLL_PRESENT).unwrap();
        spaces.hold(shown.expect("written"));
        accept(&mut spaces, &old);
        assert!(new.try_recv().is_err(), "answered unseen");
        spaces.acknowledge_held();
        let (now, shown) = frame(&mut spaces, &mut backend, SCROLL_PRESENT).unwrap();
        spaces.acknowledge(shown.expect("none waits"));
        accept(&mut spaces, &now);
        assert_eq!(new.try_recv().unwrap(), ["FILE_SAVED", "second\n"]);
    }

    /// The same with the side pane's edge dragged in the first look: the frame on the screen has
    /// Reject where the acknowledged one has Accept, or the other way round, and the press on
    /// it, in the next look, takes neither (codex-review on b5b3bd992, 1).
    #[test]
    fn a_press_in_a_split_read_takes_no_button_that_moved_there() {
        let place = |grid: &Grid, word: &str| {
            (0..grid.height()).find_map(|y| {
                let row = grid.row_text(y);
                (row.contains("[Accept]") && row.contains("Reject")).then_some(())?;
                Some((row[..row.find(word)?].chars().count() as u16 + 2, y))
            })
        };
        for (was, now) in [("[Accept]", "Reject"), ("Reject", "[Accept]")] {
            let (dir, mut spaces) = embedded_spaces();
            spaces.handle(Event::Resize(200, 36));
            let path = dir.path().join("notes.txt");
            std::fs::write(&path, "notes\n").unwrap();
            let mut backend = Glides::default();
            // The side pane open, for its edge to be dragged.
            spaces.app_mut().tab_for("Codex", "one");
            let answer = (spaces.app_mut()).propose_for_test(&path, "first\n");
            let mut at_width = |spaces: &mut Workspaces, width: u16| {
                spaces.app_mut().set_pane_width(width);
                let (grid, shown) = frame(spaces, &mut backend, SCROLL_PRESENT).unwrap();
                (grid, shown.expect("written"))
            };
            let grids: Vec<_> = (60..100)
                .map(|width| {
                    let (grid, shown) = at_width(&mut spaces, width);
                    spaces.acknowledge(shown);
                    (width, grid)
                })
                .collect();
            let (first, other, (x, y)) = (grids.iter())
                .find_map(|(first, before)| {
                    let spot = place(before, was)?;
                    let (other, _) = (grids.iter()).find(|(_, g)| place(g, now) == Some(spot))?;
                    Some((*first, *other, spot))
                })
                .expect("two widths with one's place the other's");
            let press = |spaces: &mut Workspaces| {
                spaces.handle(Event::Mouse(cellix_input::MouseEvent {
                    kind: cellix_input::MouseKind::Left,
                    x,
                    y,
                    fine_x: f32::from(x),
                    fine_y: f32::from(y) + 0.5,
                    mods: cellix_input::Mods::default(),
                }));
            };
            let (_, shown) = at_width(&mut spaces, first);
            spaces.acknowledge(shown);
            // The drag's moves are taken, and the press after them still waits.
            let (_, shown) = at_width(&mut spaces, other);
            spaces.hold(shown);
            press(&mut spaces);
            assert!(answer.try_recv().is_err(), "{was} to {now}: answered");
            assert!(!spaces.app().asking(), "{was} to {now}: asked");
            let said = spaces.app().message_for_test();
            assert_eq!(said, crate::app::MOVED, "{was} to {now}");
            spaces.acknowledge_held();
            let (_, shown) = at_width(&mut spaces, other);
            spaces.acknowledge(shown);
            press(&mut spaces);
            if now == "Reject" {
                let (grid, _) = at_width(&mut spaces, other);
                assert!(grid.text().contains("Why reject it?"), "{}", grid.text());
            } else {
                assert_eq!(answer.try_recv().unwrap(), ["FILE_SAVED", "first\n"]);
            }
        }
    }

    /// Another workspace switched to in the first look, with a press on this one's Accept left
    /// for the next: the one now on the screen takes nothing, though its own Accept stands
    /// there, as it did when it was last shown. Once nothing waits, a press is its own
    /// (codex-review on ada17e45f, 7).
    #[test]
    fn a_press_made_before_a_switch_answers_nothing_in_the_workspace_switched_to() {
        let (dir, mut spaces) = embedded_spaces();
        let other = dir.path().join("other");
        std::fs::create_dir(&other).unwrap();
        spaces.open(other);
        let mut backend = Glides::default();
        let mut answers = Vec::new();
        let mut last = None;
        for index in [1, 0] {
            spaces.switch(index);
            let path = spaces.space().root().join("notes.txt");
            std::fs::write(&path, "notes\n").unwrap();
            answers.push((spaces.app_mut()).propose_for_test(&path, "changed\n"));
            for _ in 0..2 {
                let (grid, shown) = frame(&mut spaces, &mut backend, SCROLL_PRESENT).unwrap();
                spaces.acknowledge(shown.expect("none waits"));
                last = Some(grid);
            }
        }
        let first = last.expect("drawn");
        spaces.switch(1);
        let (_, shown) = frame(&mut spaces, &mut backend, SCROLL_PRESENT).unwrap();
        spaces.hold(shown.expect("written"));
        accept(&mut spaces, &first);
        for answer in &answers {
            assert!(
                answer.try_recv().is_err(),
                "answered by a press on the other"
            );
        }
        spaces.acknowledge_held();
        let (now, shown) = frame(&mut spaces, &mut backend, SCROLL_PRESENT).unwrap();
        spaces.acknowledge(shown.expect("none waits"));
        accept(&mut spaces, &now);
        assert_eq!(answers[0].try_recv().unwrap()[0], "FILE_SAVED");
        assert!(answers[1].try_recv().is_err());
    }

    /// A quit that waited while a frame was written takes the last workspace away, and the
    /// frame held is acknowledged after it: there's none left to have shown it, and Cellix ends
    /// rather than panics (codex-review on 33769ec8a, 1).
    #[test]
    fn a_quit_that_waited_as_a_frame_was_written_ends_quietly() {
        let (_dir, mut spaces) = embedded_spaces();
        let mut backend = Glides::default();
        let (_, shown) = frame(&mut spaces, &mut backend, SCROLL_PRESENT).unwrap();
        spaces.hold(shown.expect("written"));
        spaces.handle(Event::Key(cellix_input::KeyEvent::ctrl('q')));
        assert!(spaces.quit && spaces.list.is_empty(), "the last one went");
        spaces.acknowledge_held();
        spaces.no_input_waiting();
        assert!(spaces.quit);
    }

    fn desktop_request(key: char) -> ct::Event {
        ct::Event::Key(CtKey::new(
            KeyCode::Char(key),
            KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT,
        ))
    }

    #[test]
    fn desktop_quit_reports_cancel_then_save_before_exit() {
        let (dir, mut spaces) = embedded_spaces();
        let mut quit = DesktopQuit::default();
        let mut out = Vec::new();
        let path = dir.path().join("notes.txt");
        std::fs::write(&path, "notes").unwrap();
        spaces.app_mut().open(&path).unwrap();
        spaces.app_mut().keep_keys_in_file();
        spaces.handle(Event::Key(KeyEvent::plain(Key::Char('x'))));
        assert!(quit.intercept(&mut spaces, &desktop_request('k'), true));
        quit.sync(&mut out, &mut spaces).unwrap();
        assert!(spaces.app().asking());
        assert!(
            std::str::from_utf8(&out)
                .unwrap()
                .ends_with("\"dirty\":true,\"quit_result\":\"pending\"}\x1b\\")
        );
        spaces.handle(Event::Key(KeyEvent::plain(Key::Esc)));
        quit.sync(&mut out, &mut spaces).unwrap();
        assert!(!spaces.quit);
        assert!(
            std::str::from_utf8(&out)
                .unwrap()
                .contains("\"quit_result\":\"cancelled\"")
        );
        assert!(quit.intercept(&mut spaces, &desktop_request('q'), true));
        // The question drawn, as the window draws before the person answers it.
        let (width, height) = spaces.size();
        spaces.draw(&mut Grid::new(width, height, spaces.space().background()));
        spaces.presented();
        spaces.handle(Event::Key(KeyEvent::plain(Key::Char('y'))));
        spaces.handle(Event::Key(KeyEvent::plain(Key::Enter)));
        quit.sync(&mut out, &mut spaces).unwrap();
        assert!(spaces.quit);
        assert!(std::fs::read_to_string(path).unwrap().contains('x'));
        assert!(
            std::str::from_utf8(&out)
                .unwrap()
                .ends_with("\"quit_result\":\"stopped\"}\x1b\\")
        );
    }

    #[test]
    fn desktop_quit_requires_ready_and_one_workspace() {
        let (_dir, mut spaces) = embedded_spaces();
        let mut quit = DesktopQuit::default();
        let mut out = Vec::new();
        let request = desktop_request('k');
        assert!(quit.intercept(&mut spaces, &request, false));
        assert!(!quit.intercept(&mut spaces, &desktop_request('a'), true));
        assert!(!spaces.quit);
        quit.sync(&mut out, &mut spaces).unwrap();
        let initial = out.clone();
        quit.sync(&mut out, &mut spaces).unwrap();
        assert_eq!(out, initial);
        assert!(quit.intercept(&mut spaces, &request, true));
        quit.sync(&mut out, &mut spaces).unwrap();
        assert!(spaces.quit);
        assert!(
            std::str::from_utf8(&out)
                .unwrap()
                .ends_with("\"quit_result\":\"kept\"}\x1b\\")
        );

        let (_dir, mut spaces) = embedded_spaces();
        let second = tempfile::tempdir().unwrap();
        spaces.open(second.path().to_owned());
        assert!(quit.intercept(&mut spaces, &request, true));
        quit.sync(&mut out, &mut spaces).unwrap();
        assert_eq!(spaces.list.len(), 2);
        assert!(
            std::str::from_utf8(&out)
                .unwrap()
                .ends_with("\"quit_result\":\"cancelled\"}\x1b\\")
        );
    }

    /// In Cellix Desktop the pane is rarely a whole number of lines, and Desktop says in the
    /// window's pixel height what it has left under the last one. Cellix's rows take it: they
    /// are fitted to the lines and that, the foot stands evenly in what they leave over
    /// (padding the tiles may reach into), and a Desktop that reported points gives nothing.
    #[test]
    fn in_desktop_rows_take_what_is_left_under_the_last_line() {
        assert_eq!(desktop_under(33 * 36 + 30, 33, 36), 30);
        assert_eq!(
            desktop_under(600, 33, 36),
            0,
            "points, from an older Desktop"
        );
        assert_eq!(
            desktop_under(35 * 36 + 5, 33, 36),
            71,
            "less than two lines"
        );
        let mut display = ghostty(100);
        display.cell = Some((16, 36));
        display.fit = true;
        display.lines = 33;
        let (_, bare) = display.grid_size((120, 33));
        let bare_row = display.row().unwrap();
        let bare_left = 33 * 36 - bare as usize * bare_row;
        assert_eq!(display.bleed(), Bleed::default());
        display.under = 30;
        let (_, rows) = display.grid_size((120, 33));
        let row = display.row().unwrap();
        let tall = 33 * 36 + 30;
        let left = tall - rows as usize * row;
        assert!(rows as usize * row <= tall, "{rows} rows of {row}");
        // The rows reach past the lines into what Desktop left, which would otherwise all
        // lie under the bar, and leave less than half a row over.
        assert!(
            rows as usize * row > 33 * 36 && left < row / 2 && left < bare_left + 30,
            "{left} px left under {rows} rows of {row}, against {bare_left} without"
        );
        assert_eq!(
            display.bleed(),
            Bleed {
                cols: 0,
                rows: 1,
                padding: 30
            }
        );
        // More than a line under them, and the last tile reaches a line further.
        display.under = 50;
        assert_eq!(display.bleed().rows, 2);
    }

    /// A row's height is fitted to the window, a twentieth either side of what Settings
    /// asks, so little is left over under the last row: all of what was left stood under the
    /// bar at the foot, up to a whole row of it. A press in what's left, where the bar is
    /// drawn down to stand in its middle, is a press on the bar.
    #[test]
    fn a_rows_height_is_fitted_to_the_window() {
        // A row's height is fitted to the window: of the heights near 50 px, the one that
        // leaves least of 57 lines of 36 px over, which 50 itself does, with 2.
        assert_eq!(fitted(50, 36, 57), 50);
        // 56 lines are 42 rows of 48 exactly, where rows of 50 left 16 px under the bar.
        assert_eq!(fitted(50, 36, 56), 48);
        // In a window of up to 63 lines, 45 rows, a quarter of a row is left at most, where
        // it was up to a whole one. A taller window can hold about as many rows as a row
        // has pixels, and then no near height leaves less: the bar stands in the middle of
        // what's left.
        for lines in 12..64u16 {
            let row = fitted(50, 36, lines);
            assert!((47..=53).contains(&row), "{lines} lines: {row}");
            assert!(
                lines as usize * 36 % row <= 12,
                "{lines} lines leave too much"
            );
        }
        // Never a row no taller than the line.
        assert!(fitted(37, 36, 40) > 36);
        // A press under the last row, where the bar is drawn down into what the window has
        // left, is a press on the bar's row. One anywhere else is where it was.
        let press = |y: u16| {
            Event::Mouse(MouseEvent {
                kind: MouseKind::Left,
                x: 3,
                y,
                fine_x: 3.5,
                fine_y: f32::from(y) + 0.2,
                mods: Mods::default(),
            })
        };
        let Event::Mouse(under) = on_the_grid(press(40), (80, 40)) else {
            panic!("a press stays a press");
        };
        assert_eq!((under.x, under.y), (3, 39));
        assert!(under.fine_y > 39.0 && under.fine_y < 40.0);
        let Event::Mouse(inside) = on_the_grid(press(12), (80, 40)) else {
            panic!("a press stays a press");
        };
        assert_eq!((inside.y, inside.fine_y), (12, 12.2));
    }

    /// A foot of two rows stands them evenly in what's under the sheets, so each is drawn
    /// below where it begins, and a press is on the row drawn under it. Rows of 50 px, forty
    /// of them: the status bar's picture is 20 px down and the workspaces' 40, so a press
    /// 1955 px down the window is on the status bar, though the fortieth row begins at 1950.
    #[test]
    fn a_press_at_a_foot_of_two_rows_is_on_the_row_drawn_there() {
        let press = |pixel: usize, drops: &[usize]| {
            let event = Event::Mouse(MouseEvent {
                kind: MouseKind::Left,
                x: 3,
                y: (pixel / 50) as u16,
                fine_x: 3.5,
                fine_y: pixel as f32 / 50.0,
                mods: Mods::default(),
            });
            match on_the_grid(on_the_foot(event, 40, 50, drops), (80, 40)) {
                Event::Mouse(mouse) => (mouse.y, (mouse.fine_y * 100.0).round() as u32),
                _ => panic!("a press stays a press"),
            }
        };
        let two = [20, 40];
        assert_eq!(press(1899, &two), (37, 3798), "over the foot, as it was");
        assert_eq!(
            press(1905, &two),
            (38, 3800),
            "over the status bar's picture"
        );
        assert_eq!(
            press(1955, &two),
            (38, 3870),
            "on it, past where its row ends"
        );
        assert_eq!(press(1975, &two), (38, 3899), "under it, and nearer to it");
        assert_eq!(press(1985, &two), (39, 3900), "nearer to the workspaces");
        assert_eq!(press(2010, &two), (39, 3940), "on them, under the last row");
        assert_eq!(press(2070, &two), (39, 3999), "under them, in the padding");
        // One row at the foot is whatever is under the sheets, as before.
        assert_eq!(press(1955, &[30]), (39, 3910));
        assert_eq!(press(2010, &[30]), (39, 3999));
        // Each row's middle, where the harness presses: the foot's two are lower.
        let middles = row_middles(40, 50, &two);
        let middles: Vec<&str> = middles.lines().collect();
        assert_eq!(middles.len(), 40);
        assert_eq!(middles[37..], ["1875", "1945", "2015"]);
        assert_eq!(press(1945, &two).0, 38);
        assert_eq!(press(2015, &two).0, 39);
    }

    /// A row of Cellix's own is as many of the terminal's lines tall as Settings says, and
    /// `CELLIX_ROW_HEIGHT` says otherwise for the harness. One no taller than a line is a
    /// line, whichever said so.
    #[test]
    fn a_row_of_cellixs_own_is_as_tall_as_settings_says() {
        assert_eq!(own_rows(None, 1.4), Some(1.4), "airy");
        assert_eq!(own_rows(None, 1.2), Some(1.2), "comfortable");
        assert_eq!(own_rows(None, 1.0), None, "the terminal's own line");
        assert_eq!(own_rows(Some("1"), 1.4), None, "the variable turns it off");
        assert_eq!(own_rows(Some(" 1.25 "), 1.0), Some(1.25), "or on");
        assert_eq!(
            own_rows(Some("tall"), 1.2),
            Some(1.2),
            "nonsense is nothing said"
        );
        assert_eq!(
            own_rows(Some("9"), 1.4),
            None,
            "a window has to keep some rows"
        );
    }

    /// A display as Ghostty's is on this machine: tiles placed directly, presses in pixels,
    /// a cell of 17 by 36, Airy rows, and rows kept the height asked.

    #[test]
    fn new_normal_has_the_old_larger_type_and_icons() {
        let display = ghostty(100);
        assert_eq!(display.own_cell(), Some((19, 40)));
        assert_eq!(display.type_row(), Some(40));
    }

    fn ghostty(size: u16) -> Display {
        Display {
            placement: Some(Placement::Direct),
            cell: Some((17, 36)),
            told_cell: false,
            answers_cell: true,
            closes_cell: true,
            pixel_mouse: true,
            paste_events: false,
            light: None,
            background: None,
            multiplexer: cellix_term::Multiplexer::None,
            passthrough: false,
            smooth: None,
            remote: false,
            bleed: Bleed::default(),
            own_rows: Some(1.4),
            size,
            font: Default::default(),
            lines: 0,
            fit: false,
            files: None,
            desktop: false,
            under: 0,
        }
    }

    #[test]
    fn guest_folder_picker_has_room_for_the_search_field_and_selected_icon() {
        let mut display = ghostty(100);
        display.desktop = true;
        display.fit = true;
        display.fit_folder_picker();
        for lines in 18..60 {
            display.lines = lines;
            let row = display.grid_cell().unwrap().1;
            // A 24 px icon with eight pixels on either side, inside a band
            // that fills 78 percent of the row at this size.
            assert!(row * 78 / 100 >= 40, "{lines} lines, {row} px");
            assert_eq!(display.type_row(), Some(40));
        }
    }

    #[test]
    fn interface_size_scales_text_and_footer_icons_together() {
        use cellix_render::{Icon, Paint, Rasterizer, Rgb, Style, UNIT};
        let dir = tempfile::tempdir().unwrap();
        let mut previous = [0; 5];
        for percent in crate::settings::INTERFACE_SIZES {
            let display = ghostty(percent);
            let (cw, ch) = display.grid_cell().unwrap();
            let line = display.type_row().unwrap();
            let mut raster = SoftwareRasterizer::new(cw, ch).unwrap().with_type_row(line);
            let mut app = App::new(dir.path().to_owned(), display.grid_size((160, 60)));
            app.set_measure(display.measure());
            let (cols, rows) = app.size();
            let mut screen = Grid::new(cols, rows, app.background());
            app.draw(&mut screen);
            let white = Rgb(255, 255, 255);
            let style = Style {
                fg: white,
                bg: Rgb(0, 0, 0),
                ..Style::default()
            };
            // Isolate each real mark from the status background and its neighbours.
            let mut sample = Grid::new(16, 1, style);
            sample.label(0, 0, "H", style, 3);
            sample.put_str(3, 0, "H", style, 6);
            for (i, wanted) in [Icon::Bell, Icon::Settings, Icon::Power]
                .into_iter()
                .enumerate()
            {
                let mut bounds = screen
                    .paint_on_row(rows - 1)
                    .find_map(|p| match p {
                        Paint::Icon { icon, bounds, .. } if *icon == wanted => Some(*bounds),
                        _ => None,
                    })
                    .expect("footer icon");
                bounds.x = (6 + 3 * i as i32) * UNIT;
                bounds.y -= i32::from(rows - 1) * UNIT;
                sample.paint.push(Paint::Icon {
                    bounds,
                    icon: wanted,
                    color: white,
                });
            }
            let image = raster.row(&sample, 0);
            let heights = std::array::from_fn::<_, 5, _>(|i| {
                (0..ch)
                    .filter(|y| {
                        (3 * i * cw..3 * (i + 1) * cw)
                            .any(|x| image.rgb[(y * image.width + x) * 3] > 100)
                    })
                    .count()
            });
            assert!(
                heights[0].abs_diff(heights[1]) <= 2,
                "{percent}% {heights:?}"
            );
            for (h, old) in heights.into_iter().zip(previous) {
                assert!(h > old, "{percent}% {heights:?} after {previous:?}");
            }
            previous = heights;
        }
    }

    /// A 17 by 36 terminal cell becomes 19 by 40 at the new 100%.
    /// Mouse coordinates use the actual columns and rows at each setting.
    #[test]
    fn migrating_110_keeps_the_same_physical_grid_as_0383() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join("settings.json");
        std::fs::write(&file, r#"{"interface_size":110}"#).unwrap();
        let read = || crate::settings::Settings::load_with(Some(&file), home.path());
        for settings in [read(), read(), Default::default()] {
            let percent = crate::settings::interface_size_percent(settings.interface_size);
            let mut display = ghostty(percent);
            display.font = settings.code_font();
            assert_eq!(percent, 100);
            assert_eq!(display.font.points, 14);
            assert_eq!(display.font.family, "JetBrainsMono Nerd Font");
            for (width, line) in [(9, 18), (15, 33), (17, 36), (20, 42), (23, 51)] {
                display.cell = Some((width, line));
                // 0.38.3 scaled the terminal's base cell before rounding
                // the row height and fitting it to the physical window.
                let old = |n: usize| (n as f32 * (110_f32 / 100.)).round() as usize;
                assert_eq!(display.own_cell(), Some((old(width), old(line))));
                for ratio in [1.0, 1.2, 1.4] {
                    display.own_rows = Some(ratio);
                    let row = (old(line) as f32 * ratio).round() as usize;
                    for fit in [false, true] {
                        display.fit = fit;
                        display.lines = 45;
                        let expected = if fit {
                            fitted_in(row, old(line), 45 * line)
                        } else {
                            row
                        };
                        assert_eq!(display.grid_cell(), Some((old(width), expected)));
                    }
                }
            }
        }
    }

    #[test]
    fn interface_size_sizes_cellixs_own_cell() {
        let normal = ghostty(100);
        assert_eq!(normal.col(), Some(19), "the new base");
        assert_eq!(normal.row(), Some(56));
        assert_eq!(normal.grid_size((170, 46)), (152, 29));
        assert_eq!(normal.grid_cell(), Some((19, 56)));
        assert_eq!(normal.type_row(), Some(40));
        let larger = ghostty(125);
        assert_eq!(larger.own_cell(), Some((23, 50)));
        assert_eq!(larger.col(), Some(23));
        assert_eq!(larger.row(), Some(70), "1.4 of the larger line");
        assert_eq!(
            larger.type_row(),
            Some(50),
            "words take their size from that line"
        );
        assert_eq!(larger.grid_size((170, 46)), (125, 23));
        assert_eq!(larger.grid_cell(), Some((23, 70)));
        let smaller = ghostty(80);
        assert_eq!(smaller.own_cell(), Some((15, 32)));
        assert_eq!(smaller.row(), Some(45));
        assert_eq!(smaller.grid_size((170, 46)), (192, 36));
        // On the terminal's own line a larger size still has rows of its own: the larger line.
        let mut lines = ghostty(125);
        lines.own_rows = None;
        assert_eq!(lines.row(), Some(50));
        assert_eq!(lines.grid_size((170, 46)), (125, 33));
        // Fitted to the window, a row stays near 1.4 of Cellix's line.
        let mut fitted = ghostty(80);
        fitted.fit = true;
        fitted.lines = 46;
        let row = fitted.row().unwrap();
        assert!((43..=47).contains(&row), "{row}");
        // A press 300 pixels across and 130 down is in column 13 and row 1 at 125%.
        let event = ct::Event::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 300,
            row: 130,
            modifiers: KeyModifiers::NONE,
        });
        let Some(Event::Mouse(press)) = translate(event, larger.grid_cell()) else {
            panic!("a press stays a press");
        };
        assert_eq!((press.x, press.y), (13, 1));
        // Past the last column, which leaves 15 px of the window at the right, it's on it.
        let Event::Mouse(edge) = on_the_grid(
            Event::Mouse(MouseEvent {
                x: 125,
                fine_x: 125.4,
                ..press
            }),
            (125, 23),
        ) else {
            panic!("a press stays a press");
        };
        assert_eq!(edge.x, 124);
        // Changing it says whether anything is laid out again.
        let mut changing = ghostty(100);
        assert!(changing.set_size(110));
        assert!(!changing.set_size(110), "the same size again");
        // Under tmux tiles are cells, and on the cell tier there are no tiles: neither has a
        // cell of its own, and the terminal's zoom is the one that sizes them.
        let mut tmux = ghostty(125);
        tmux.placement = Some(Placement::Placeholder);
        assert_eq!(tmux.own_cell(), Some((17, 36)));
        assert_eq!(tmux.grid_size((170, 46)), (170, 46));
        assert!(!tmux.set_size(150));
        let mut cells = ghostty(125);
        cells.placement = None;
        assert_eq!(cells.grid_size((170, 46)), (170, 46));
        let mut no_pixels = ghostty(125);
        no_pixels.pixel_mouse = false;
        assert_eq!(no_pixels.grid_size((170, 46)), (170, 46));
    }

    /// Forty-five lines of 37 pixels hold thirty-two rows of 52, and a press 130 pixels down
    /// is on the third of those, which is the fourth of the terminal's lines.
    #[test]
    fn a_press_under_taller_rows_lands_on_the_row_it_is_on() {
        assert_eq!(rows_in(45, 37, 52), 32);
        assert_eq!(rows_in(1, 37, 52), 1, "a window always has a row");
        let press = |pixels| {
            let event = ct::Event::Mouse(crossterm::event::MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: 40,
                row: 130,
                modifiers: KeyModifiers::NONE,
            });
            match translate(event, Some(pixels)) {
                Some(Event::Mouse(mouse)) => (mouse.x, mouse.y),
                _ => panic!("a press is a mouse event"),
            }
        };
        assert_eq!(press((17, 37)), (2, 3), "on the terminal's own lines");
        assert_eq!(press((17, 52)), (2, 2), "on rows of 52 pixels");
    }

    fn key(code: KeyCode, kind: KeyEventKind) -> ct::Event {
        ct::Event::Key(CtKey {
            code,
            modifiers: if matches!(code, KeyCode::Char('~' | '(' | 'A')) {
                KeyModifiers::SHIFT
            } else {
                KeyModifiers::NONE
            },
            kind,
            state: KeyEventState::NONE,
        })
    }

    /// Text as a Windows console delivers it: each key pressed, then released.
    fn keys(text: &str) -> Vec<ct::Event> {
        text.chars()
            .flat_map(|c| {
                let code = match c {
                    '\n' => KeyCode::Enter,
                    '\t' => KeyCode::Tab,
                    '\x1b' => KeyCode::Esc,
                    c => KeyCode::Char(c),
                };
                [
                    key(code, KeyEventKind::Press),
                    key(code, KeyEventKind::Release),
                ]
            })
            .collect()
    }

    fn pastes(events: &[ct::Event]) -> Vec<String> {
        events
            .iter()
            .filter_map(|e| match e {
                ct::Event::Paste(text) => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    /// The loop waits as long as it always did while nothing turns; with a spinner on screen,
    /// no longer than its next step, and a step that's due is drawn at once.
    #[test]
    fn a_spinner_wakes_the_loop_only_for_its_next_step() {
        let now = Instant::now();
        let ms = Duration::from_millis;
        assert_eq!(wait_for(POLL, None, None, now), POLL, "nothing turning");
        assert_eq!(wait_for(POLL, Some(ms(8)), None, now), ms(8), "a glide");
        assert_eq!(wait_for(POLL, None, Some(now + ms(20)), now), ms(20));
        assert_eq!(wait_for(ms(8), None, Some(now + ms(20)), now), ms(8));
        assert_eq!(wait_for(POLL, None, Some(now - ms(5)), now), Duration::ZERO);
        // A grid with nothing turning on it asks for nothing; one with a spinner, its next
        // step, which is never further off than a step.
        let mut grid = Grid::new(20, 3, cellix_render::Style::default());
        assert_eq!(next_turn(&grid, now), None);
        grid.dot(
            2.0,
            1,
            0.5,
            cellix_render::Rgb(1, 2, 3),
            cellix_render::Style::default(),
        );
        assert_eq!(next_turn(&grid, now), None, "a dot is still");
        grid.turn = None;
        grid.spinner(
            2.0,
            1,
            0.5,
            cellix_render::Rgb(1, 2, 3),
            cellix_render::Style::default(),
        );
        assert_eq!(
            next_turn(&grid, now),
            None,
            "nor does a spinner with motion off"
        );
        grid.turn = Some(3);
        grid.spinner(
            2.0,
            1,
            0.5,
            cellix_render::Rgb(1, 2, 3),
            cellix_render::Style::default(),
        );
        let due = next_turn(&grid, now).expect("turning");
        assert!(due > now && due <= now + cellix_render::spinner::STEP);
    }

    /// A second of a spinner turning with nothing else changing draws the interface once, at
    /// the start, and takes every step after on the frame shown; a change while it turns
    /// draws everything again, and the steps go on from that frame.
    #[test]
    fn a_spinner_step_alone_draws_nothing_again() {
        use cellix_render::spinner::{self, STEP};
        let start = Instant::now();
        // The interface: a spinner on its first row, and a count of what's changed on its
        // second, which only a whole draw shows.
        let draw = |step: u8, changes: usize| {
            let mut grid = Grid::new(20, 2, cellix_render::Style::default());
            grid.turn = Some(step);
            grid.spinner(
                1.0,
                0,
                0.65,
                cellix_render::Rgb(1, 2, 3),
                Default::default(),
            );
            grid.put_str(0, 1, &changes.to_string(), Default::default(), 20);
            grid
        };
        let (mut whole, mut steps, mut changes) = (0, 0, 0);
        let mut shown: Option<Grid> = None;
        let mut turning = None;
        let mut redraw = true;
        let mut clock = Duration::ZERO;
        while clock < Duration::from_secs(1) {
            let now = start + clock;
            // Half way, something else changes.
            if clock == Duration::from_millis(500) {
                changes += 1;
                redraw = true;
            }
            let step = spinner::step_at(clock);
            match frame_now(redraw, turning, shown.is_some(), now) {
                Frame::Whole => {
                    whole += 1;
                    let grid = draw(step, changes);
                    turning = grid.spinning.then(|| now + spinner::until_next(clock));
                    shown = Some(grid);
                    redraw = false;
                }
                Frame::Step => {
                    steps += 1;
                    let grid = shown.as_mut().unwrap();
                    grid.turn_to(step);
                    assert_eq!(*grid, draw(step, changes), "the frame a whole draw makes");
                    turning = grid.spinning.then(|| now + spinner::until_next(clock));
                }
                Frame::Same => {}
            }
            clock += Duration::from_millis(5);
        }
        assert_eq!(whole, 2, "the first frame, and the change");
        assert!(
            (9..=11).contains(&steps),
            "{steps} steps in a second of {STEP:?} each"
        );
        assert_eq!(
            shown.unwrap().row_text(1).trim(),
            "1",
            "the change is on screen"
        );
        // Nothing turning, nothing is due.
        assert_eq!(frame_now(false, None, true, start), Frame::Same);
        assert_eq!(
            frame_now(false, Some(start), false, start),
            Frame::Whole,
            "nothing to step"
        );
    }

    /// The wheel's glide keeps the pace it had at the far end of SSH when it's turned off and
    /// on again in Settings, where it fell back to the local pace.
    #[test]
    fn the_glide_keeps_its_pace_over_ssh_when_turned_back_on() {
        assert_eq!(
            scrolling(true, true).map(|s| s.frame),
            Some(REMOTE_SCROLL_FRAME)
        );
        assert_eq!(scrolling(true, false).map(|s| s.frame), Some(SCROLL_FRAME));
        assert_eq!(scrolling(false, true), None);
    }

    #[test]
    fn a_quiet_session_is_read_less_often_until_something_happens() {
        // A key or a line of output just came: read as often as typing needs.
        assert_eq!(session_wait(Duration::ZERO), SESSION_POLL);
        assert_eq!(session_wait(Duration::from_millis(200)), SESSION_POLL);
        // At its prompt for a while: a fifth as many wake-ups, and still no slower than a
        // window with no session at all.
        let resting = session_wait(Duration::from_secs(2));
        assert!(resting >= SESSION_POLL * 5, "{resting:?}");
        assert!(resting <= POLL, "{resting:?}");
        assert_eq!(session_wait(Duration::from_secs(3600)), resting);
    }

    /// One read of input, with nothing before it.
    fn once(events: Vec<ct::Event>) -> Vec<ct::Event> {
        pasted_keys(events, &mut Pasting::default(), Instant::now())
    }

    /// Keys as crossterm makes them of what a terminal sent, each byte one key.
    fn taken(
        replies: &mut cellix_term::Replies<ct::Event>,
        event: ct::Event,
        bytes: Option<Vec<u8>>,
    ) -> Vec<ct::Event> {
        let marks = cellix_term::Marks::default();
        replies.take(event, bytes.as_deref(), marks, Instant::now())
    }

    fn sent_as_keys(bytes: &str, split_escapes: bool) -> Vec<ct::Event> {
        let mut out = Vec::new();
        let mut chars = bytes.chars().peekable();
        while let Some(c) = chars.next() {
            let (code, modifiers) = match c {
                '\x1b' if !split_escapes && chars.peek().is_some() => {
                    (KeyCode::Char(chars.next().unwrap()), KeyModifiers::ALT)
                }
                '\x1b' => (KeyCode::Esc, KeyModifiers::NONE),
                '\x07' => (KeyCode::Char('g'), KeyModifiers::CONTROL),
                c if c.is_ascii_uppercase() => (KeyCode::Char(c), KeyModifiers::SHIFT),
                c => (KeyCode::Char(c), KeyModifiers::NONE),
            };
            out.push(ct::Event::Key(CtKey {
                code,
                modifiers,
                kind: KeyEventKind::Press,
                state: KeyEventState::NONE,
            }));
        }
        out
    }

    fn osc_messages(osc: &mut Osc, events: Vec<ct::Event>) -> (Vec<String>, usize) {
        let (mut messages, mut keys) = (Vec::new(), 0);
        for event in events {
            match osc.take(event) {
                Took::Held => {}
                Took::Keys(k) => keys += k.len(),
                Took::Message(_, m) => messages.push(m),
            }
        }
        keys += osc.release().len();
        (messages, keys)
    }

    #[test]
    fn a_clipboard_message_comes_back_whole_from_keys() {
        let two = "\x1b]5522;type=read:status=OK\x1b\\\x1b]5522;type=read:status=DONE\x07";
        // Alt+] and Alt+\ as crossterm makes them, or Esc and the character when a read ends
        // between the two bytes: either way, two messages and no keys.
        for split in [false, true] {
            let (messages, keys) = osc_messages(&mut Osc::new(true), sent_as_keys(two, split));
            assert_eq!(
                messages,
                vec!["type=read:status=OK", "type=read:status=DONE"],
                "split {split}"
            );
            assert_eq!(keys, 0, "split {split}");
        }
        // Typing Alt+] and then text is keys, held only until it's clear.
        let (messages, keys) = osc_messages(&mut Osc::new(true), sent_as_keys("\x1b]55x", false));
        assert!(messages.is_empty());
        assert_eq!(keys, 4, "Alt+], 5, 5 and x go on as typed");
        // Where paste events are off, nothing is held at all.
        let (messages, keys) = osc_messages(&mut Osc::new(false), sent_as_keys(two, false));
        assert!(messages.is_empty());
        assert!(keys > 0);
    }

    /// A file transfer's message is the transfer's with paste events on too, as in kitty from
    /// 0.44.1: both starts end in `;`, and checked a byte at a time against both, `ESC ] 5113 ;`
    /// once came out as the clipboard's, so Receive Files and Save to Local never heard the
    /// terminal. A clipboard message beside it is still the clipboard's.
    #[test]
    fn a_transfer_message_is_the_transfers_with_paste_events_on() {
        let said = "\x1b]5113;ac=status;id=cellix;st=T0s=\x1b\\\x1b]5522;type=read:status=OK\x1b\\";
        for on in [false, true] {
            for split in [false, true] {
                let mut osc = Osc::new(on);
                osc.transfer_on = true;
                let mut kinds = Vec::new();
                for event in sent_as_keys(said, split) {
                    if let Took::Message(kind, body) = osc.take(event) {
                        kinds.push((kind, body));
                    }
                }
                let mut want = vec![(Msg::Transfer, "ac=status;id=cellix;st=T0s=".to_string())];
                if on {
                    want.push((Msg::Clipboard, "type=read:status=OK".to_string()));
                }
                assert_eq!(kinds, want, "paste events {on}, split {split}");
            }
        }
    }

    /// What reaches Cellix of keys read in one go, as the loop takes them: through the
    /// answers' filter, then the clipboard's reader, with what's held given back at the end.
    fn through(events: Vec<ct::Event>) -> (Vec<ct::Event>, Vec<String>) {
        let mut replies = cellix_term::Replies::default();
        let mut osc = Osc::new(true);
        let (mut keys, mut messages) = (Vec::new(), Vec::new());
        for event in events {
            let bytes = bytes_of(&event);
            for event in taken(&mut replies, event, bytes) {
                through_osc(&mut osc, event, &mut keys, &mut messages);
            }
        }
        for event in replies.release() {
            through_osc(&mut osc, event, &mut keys, &mut messages);
        }
        keys.extend(osc.release());
        (
            keys,
            messages
                .into_iter()
                .map(|(_, body)| body)
                .collect::<Vec<String>>(),
        )
    }

    /// An answer that comes after its wait is read by the loop as the keys crossterm makes of
    /// it, and none of them reach Cellix: they were typed into the open file.
    #[test]
    fn an_answer_crossterm_makes_keys_of_never_reaches_cellix() {
        let x = sent_as_keys("x", false);
        // Alt+] and a key a character, or Esc and the rest where a read ends after an ESC.
        for answer in [
            "\x1b]11;rgb:1010/1111/1414\x1b\\",
            "\x1b]11;rgb:1010/1111/1414\x07",
            "\x1b_Gi=31;OK\x1b\\",
            "\x1b_Gi=32;EINVAL:refused\x1b\\",
        ] {
            for split in [false, true] {
                let (keys, said) = through(sent_as_keys(&format!("{answer}x"), split));
                assert_eq!(keys, x, "{answer:?}, split {split}");
                assert!(said.is_empty());
            }
        }
        // crossterm swallows these when it reads them whole, but not after a lone ESC.
        for answer in [
            "\x1b[?62;22c",
            "\x1b[6;37;17t",
            "\x1b[?1016;2$y",
            "\x1b[?5522;2$y",
        ] {
            let (keys, _) = through(sent_as_keys(&format!("{answer}x"), true));
            assert_eq!(keys, x, "{answer:?}");
        }
        // The clipboard's messages still reach its reader, and what's typed still arrives.
        let (keys, said) = through(sent_as_keys("\x1b]5522;type=read:status=OK\x1b\\", false));
        assert_eq!(said, ["type=read:status=OK"]);
        assert!(keys.is_empty());
        for typed in [
            "\x1b]",
            "\x1b",
            "\x1b]1x",
            "11;rgb:1010/1111/1414",
            "\x1b_Gx",
        ] {
            let (keys, _) = through(sent_as_keys(typed, false));
            assert_eq!(keys, sent_as_keys(typed, false), "{typed:?}");
        }
    }

    /// An Alt+] alone, held by the answers' filter before the clipboard's reader sees it, is
    /// still waited for a moment where paste events are on, as when the reader held it: a
    /// message the terminal's write split after its `ESC ]` comes back whole. Anywhere else,
    /// with no answers owed, it goes at once, and so does what isn't held.
    #[test]
    fn what_may_start_a_clipboard_message_is_still_waited_for() {
        let now = Instant::now();
        let alt_bracket = sent_as_keys("\x1b]", false).remove(0);
        let mut replies = cellix_term::Replies::default();
        let bytes = bytes_of(&alt_bracket);
        assert!(taken(&mut replies, alt_bracket, bytes).is_empty());
        assert_eq!(patience(&Osc::new(true), &replies, now), OSC_PATIENCE);
        assert_eq!(patience(&Osc::new(false), &replies, now), LOOK);
        let nothing = cellix_term::Replies::default();
        assert_eq!(patience(&Osc::new(true), &nothing, now), LOOK);
    }

    /// A file transfer's packets come back whole wherever the terminal's write is split, with
    /// the rest a moment later, as under load: paste events on or off. The answers' filter
    /// held a packet's ESC, read last on its own, and with paste events off it was waited for
    /// only a tenth of a millisecond, then given back as Esc: the packet's rest came as keys,
    /// and Receive Files said the terminal had sent 8322 of 12418 bytes.
    #[test]
    fn a_transfer_split_anywhere_comes_back_whole() {
        let packets = [
            "\x1b]5113;ac=data;id=cellix;fid=f1;d=AAEC/w==\x1b\\",
            "\x1b]5113;ac=data;id=cellix;fid=f1;d=Zm9v+A==\x1b\\",
            "\x1b]5113;ac=end_data;id=cellix;fid=f1\x1b\\",
        ];
        let stream = packets.concat();
        let want: Vec<String> = packets
            .iter()
            .map(|p| p["\x1b]5113;".len()..p.len() - 2].to_string())
            .collect();
        // The rest comes later than a glance and sooner than a message is waited for.
        let gap = OSC_PATIENCE / 10;
        for on in [false, true] {
            for at in 1..stream.len() {
                let mut replies = cellix_term::Replies::default();
                let mut osc = Osc::new(on);
                osc.transfer_on = true;
                let (mut keys, mut said) = (Vec::new(), Vec::new());
                for read in [&stream[..at], &stream[at..]] {
                    // As `read_events`, with crossterm's keys for this read.
                    for event in sent_as_keys(read, false) {
                        let bytes = bytes_of(&event);
                        for event in taken(&mut replies, event, bytes) {
                            through_osc(&mut osc, event, &mut keys, &mut said);
                        }
                    }
                    let last = read.len() == stream.len() - at;
                    if last || patience(&osc, &replies, Instant::now()) < gap {
                        for event in replies.release() {
                            through_osc(&mut osc, event, &mut keys, &mut said);
                        }
                        keys.extend(osc.release());
                    }
                }
                let bodies: Vec<String> = said.into_iter().map(|(_, body)| body).collect();
                assert_eq!(bodies, want, "paste events {on}, split at {at}");
                assert!(
                    keys.is_empty(),
                    "paste events {on}, split at {at}: {keys:?}"
                );
            }
        }
    }

    #[test]
    fn a_paste_the_console_hands_over_in_two_reads_stays_one_paste() {
        let now = Instant::now();
        // Without markers: its last line break, read alone, would be Enter and take a
        // suggestion. It's the paste's.
        let mut pasting = Pasting::default();
        let first = pasted_keys(keys("pasted(\n\ttext\nmore"), &mut pasting, now);
        assert_eq!(pastes(&first), ["pasted(\n\ttext\nmore"]);
        let rest = pasted_keys(keys("\n"), &mut pasting, now + Duration::from_millis(5));
        assert_eq!(rest, vec![ct::Event::Paste("\n".into())]);
        // Typed a moment after the paste's last part, Enter is a key again.
        let typed = now + Duration::from_millis(5) + PASTE_TAIL * 2;
        let later = pasted_keys(keys("\n"), &mut pasting, typed);
        assert!(pastes(&later).is_empty(), "{later:?}");
        let mut pasting = Pasting::default();
        let _ = pasted_keys(keys("a(\n\tb"), &mut pasting, now);
        let after = pasted_keys(keys("\n"), &mut pasting, now + PASTE_TAIL * 2);
        assert!(pastes(&after).is_empty(), "{after:?}");
        // Between markers, the rest is the paste's however late, up to the closing marker.
        let mut pasting = Pasting::default();
        let first = pasted_keys(keys("\x1b[200~a(\n"), &mut pasting, now);
        assert_eq!(first, vec![ct::Event::Paste("a(\n".into())]);
        let later = now + Duration::from_secs(1);
        let rest = pasted_keys(keys("\tb\n\x1b[201~x"), &mut pasting, later);
        assert_eq!(pastes(&rest), ["\tb\n"]);
        assert_eq!(rest.len(), 2, "what follows the marker is typed: {rest:?}");
        // A closing marker that comes on its own isn't typed.
        let mut pasting = Pasting::default();
        let _ = pasted_keys(keys("x(\n\ty\n"), &mut pasting, now);
        let rest = pasted_keys(keys("\x1b[201~"), &mut pasting, now);
        assert!(
            rest.iter().all(|e| matches!(e, ct::Event::Paste(_))),
            "{rest:?}"
        );
    }

    #[test]
    fn keys_that_paste_on_windows_become_a_paste() {
        // Between a bracketed paste's markers, whatever the text.
        let marked = once(keys("\x1b[200~f(x)\x1b[201~"));
        assert_eq!(marked, vec![ct::Event::Paste("f(x)".into())]);
        let marked = once(keys("\x1b[200~a(\n\tb\n\x1b[201~"));
        assert_eq!(pastes(&marked), ["a(\n\tb\n"]);
        // Without markers, lines typed faster than anyone types.
        let unmarked = once(keys("pasted(\n\ttext\nmore\n"));
        assert_eq!(
            unmarked,
            vec![ct::Event::Paste("pasted(\n\ttext\nmore\n".into())]
        );
        // Typing stays typing: a word, a word and Enter, a shortcut, an Escape.
        for typed in ["new ", "from a human\n", "n\n", "\x1b", "A"] {
            let events = keys(typed);
            let presses: Vec<_> = events
                .iter()
                .filter(|e| !matches!(e, ct::Event::Key(k) if k.kind == KeyEventKind::Release))
                .cloned()
                .collect();
            assert_eq!(once(events), presses, "{typed:?}");
        }
        let ctrl_s = ct::Event::Key(CtKey::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
        let mut events = keys("a\nb");
        events.insert(2, ctrl_s.clone());
        assert!(pastes(&once(events)).is_empty());
    }

    #[test]
    fn the_wheel_tipped_sideways_arrives_as_itself() {
        let sideways = |kind| {
            let event = ct::Event::Mouse(ct::MouseEvent {
                kind,
                column: 5,
                row: 3,
                modifiers: KeyModifiers::SHIFT,
            });
            translate(event, None)
        };
        let Some(Event::Mouse(left)) = sideways(MouseEventKind::ScrollLeft) else {
            panic!("dropped");
        };
        assert_eq!((left.kind, left.x, left.y), (MouseKind::ScrollLeft, 5, 3));
        let Some(Event::Mouse(right)) = sideways(MouseEventKind::ScrollRight) else {
            panic!("dropped");
        };
        assert_eq!(right.kind, MouseKind::ScrollRight);
        assert!(right.mods.shift);
    }
}
