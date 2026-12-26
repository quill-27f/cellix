//! `cellix serve <folder>`: the workspace's server behind the folder's socket. It holds the
//! socket as the folder's broker did (the route, `cellix_agent::route`), answering agents,
//! their hooks and the CLI; a client that says `view 1` there is handed to `Core`. The
//! workspace's `App` is made when the first client comes, so until then it's the broker it
//! always was, and starts in no time. It ends, as the broker did, when no client is attached,
//! nothing asked of it is under way and nothing it looks after runs, writing the workspace's
//! state first; and on `Shutdown`, SIGTERM or SIGINT, writing it as well.

use std::io::{self, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use cellix_wire::{ClientMsg, ServerMsg, Stream};

use super::{Core, START_MOST, read_raw};
use crate::App;

/// How long the route has to let go of the socket once the server has ended.
const LET_GO: Duration = Duration::from_secs(3);

/// How often a server looks whether its workspace folder is still there.
const FOLDER_LOOK: Duration = Duration::from_secs(2);

/// The device the folder `path` is on.
fn device(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().map(|m| m.dev())
}

/// Whether `root`, on `device` when the server started, is gone for good: its lookup says it
/// isn't there, and the nearest folder above it that is sits on that same device, as when it
/// was deleted or moved away, with the folder that held it or not (a test's own temporary
/// folder goes with its project). A volume that unmounted leaves the folder above it on another
/// device, and a network home that didn't answer, or any other error (I/O, permissions), isn't
/// "not there": the folder may come back, and the person would be surprised to find the
/// server ended.
fn folder_gone(root: &Path, device: u64) -> bool {
    use std::os::unix::fs::MetadataExt;
    match std::fs::metadata(root) {
        Ok(_) => false,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let mut above = root.parent();
            while let Some(folder) = above {
                match std::fs::metadata(folder) {
                    Ok(found) => return found.is_dir() && found.dev() == device,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => above = folder.parent(),
                    Err(_) => return false,
                }
            }
            false
        }
        Err(_) => false,
    }
}

/// Keeps `went` set while the folder is gone (`folder_gone`) at two looks in a row: a project
/// deleted or moved away, or a test's folder removed as the test ended. The server then ends
/// once it holds no session (`run_headless`), as otherwise its windows kept it, looking at a
/// folder that wasn't there, git and all, for hours. A folder that comes back clears it. Gives
/// what tells whether the folder is gone now, asked again right before the server ends.
fn end_when_folder_goes(root: PathBuf, went: Arc<AtomicBool>) -> impl Fn() -> bool {
    let on = device(&root);
    let looked = root.clone();
    if let Some(on) = on {
        std::thread::spawn(move || {
            let mut missing = 0;
            loop {
                std::thread::sleep(FOLDER_LOOK);
                if !folder_gone(&looked, on) {
                    missing = 0;
                    went.store(false, Ordering::SeqCst);
                    continue;
                }
                missing += 1;
                if missing >= 2 && !went.swap(true, Ordering::SeqCst) {
                    crate::wake::poke();
                }
            }
        });
    }
    move || on.is_some_and(|on| folder_gone(&root, on))
}

/// The workspace's App, made as a window makes it, attached to this process's own route as a
/// window is: every request path (hooks, `cellix open`, plans, IDE calls) reaches it as it did
/// a window's.
fn workspace(root: &Path, ledger: crate::ledger::Ledger) -> io::Result<Core> {
    let mut app = App::new(root.to_path_buf(), (80, 24));
    app.ledger = ledger;
    app.restore_state();
    let modes = (false, app.agents_may_start(), false);
    let never = || -> io::Result<()> { Err(io::Error::other("the server holds the route itself")) };
    let (server, _) = cellix_agent::attach(root, app.comments.clone(), modes, never)?;
    if let Some(words) = server.words() {
        app.attach_team(words);
    }
    // A view reached through the stdio bridge has no terminal workspace list.
    // Mark the folder for passive Desktop discovery before sending Welcome.
    crate::hold::mark_project(root);
    app.restore_unsent();
    let kept = crate::hold::folder_of(root).join("ide.json");
    app.ide = cellix_agent::ide::IdeServer::start_kept(root, &kept).ok();
    let path = crate::browser_socket::path_for(root);
    if let Err(e) = app.answer_terminal_browser(&path) {
        app.say(format!(
            "terminal-browser can't open pages in the side pane: {e}"
        ));
    }
    app.rejoin_sessions();
    Ok(Core::new(app, Some(server)))
}

/// Runs the server for `root` until it ends. Returns at once if another holds the folder.
pub fn run(root: &Path) -> io::Result<()> {
    run_after(root, None)
}

/// `run`, but where another server holds the folder, it waits up to `wait` for that one to let
/// go, and serves it from then (`launch_after`).
pub fn run_after(root: &Path, wait: Option<Duration>) -> io::Result<()> {
    super::start_headless()?;
    let root = dunce::canonicalize(root)?;
    // Connections handed over and not yet gone: the route lives while any is.
    let count = Arc::new(AtomicUsize::new(0));
    // Sessions in the App's own side pane, which end with this process.
    let running = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    let (conns, incoming) = std::sync::mpsc::channel::<Stream<ServerMsg, ClientMsg>>();
    // Each client's writer, so one that has stopped reading holds up nobody (#411).
    let writers = cellix_wire::Writers::default();
    let views: cellix_agent::route::Views = {
        let (count, writers) = (count.clone(), writers.clone());
        Box::new(move |reader, writer, shut| {
            count.fetch_add(1, Ordering::SeqCst);
            let room = cellix_wire::Room::default();
            // None as the process ends: it's closed, as the ones after it aren't taken either.
            let stream = Stream::<ServerMsg, ClientMsg>::queued(
                reader,
                writer,
                shut,
                room,
                &writers,
                crate::wake::poke,
            );
            if stream.is_none_or(|stream| conns.send(stream).is_err()) {
                count.fetch_sub(1, Ordering::SeqCst);
            }
            crate::wake::poke();
        })
    };
    // What the broker starts and the workspace holds, in one place from its first moment.
    let ledger = crate::ledger::Ledger::default();
    let (desk, start_desk) = crate::broker::desk(&root, Some(views), stop.clone(), ledger.clone())?;
    let showing = desk.showing.clone();
    let jobs = desk.jobs.clone();
    let held = crate::hold::folder_of(&root);
    let busy = {
        let (count, running, ledger) = (count.clone(), running.clone(), ledger.clone());
        move || {
            count.load(Ordering::SeqCst) > 0
                || running.load(Ordering::SeqCst)
                || ledger.unsettled()
                || !crate::hold::left_running(&held).is_empty()
        }
    };
    let (bound, ready) = std::sync::mpsc::channel();
    let route_done = Arc::new(AtomicBool::new(false));
    let route = {
        let (root, route_done) = (root.clone(), route_done.clone());
        std::thread::spawn(move || {
            // One in line for the folder ends when it's asked to, as at a logout or a Stop,
            // rather than hold them up for as long as it waits (#109 review).
            let given_up = super::headless::stopped;
            let served = cellix_agent::route::serve_after(
                &root,
                wait,
                given_up,
                busy,
                Some(desk),
                move |windows: cellix_agent::route::Windows| {
                    start_desk(windows.clone());
                    let _ = bound.send(windows);
                },
            );
            route_done.store(true, Ordering::SeqCst);
            crate::wake::poke();
            served
        })
    };
    // Bound, or another holds the folder and it's theirs.
    let Ok(windows) = ready.recv() else {
        return route
            .join()
            .map_err(|_| io::Error::other("workspace route panicked"))?;
    };
    let went = Arc::new(AtomicBool::new(false));
    let still_gone = end_when_folder_goes(root.clone(), went.clone());
    let ran = super::run_headless(
        incoming,
        count,
        &running,
        &route_done,
        &went,
        still_gone,
        || {
            let mut core = workspace(&root, ledger)?;
            // The windows showing it, read here: a server asking its own socket under load
            // was told nothing, and a Stop it had just shown was let go (the Keep Running test).
            let views = showing.clone();
            let here = windows.clone();
            core.app.windows_here = Some(Box::new(move || {
                let views = *views.lock().ok()?;
                here.showing_named(views)
            }));
            core.windows = Some(windows);
            core.showing = Some(showing);
            core.jobs = Some(jobs);
            Ok(core)
        },
    );
    // Nothing it started runs on once it has stopped: a git reading a file's history, slow on
    // a loaded machine, ran on 30 s after (claude-2, 0.39).
    cellix_review::end_helpers();
    // The route lets the socket go with the server, whoever is still attached to it.
    stop.store(true, Ordering::SeqCst);
    // What was said last to the clients, to all together and beside the route's letting go: the
    // loop has let go of them all, and doesn't wait for one.
    let last = if super::headless::stopped() {
        super::LAST_WORDS_SIGNALLED
    } else {
        super::LAST_WORDS
    };
    let written = std::thread::spawn(move || writers.finish(last));
    let deadline = Instant::now() + LET_GO;
    while !route.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = written.join();
    if route.is_finished() {
        let routed = route
            .join()
            .map_err(|_| io::Error::other("workspace route panicked"))?;
        routed?;
    }
    ran
}

/// Starts `root`'s server apart from this process, its terminal and the app that runs it
/// (`crate::apart`), so nothing that ends them reaches it. It answers on the folder's socket a
/// moment later.
pub fn launch(root: &Path) -> io::Result<()> {
    launch_watched(root).map(|_| ())
}

/// `launch`, and what it started, to tell a server that's still starting from one that ended.
pub(crate) fn launch_watched(root: &Path) -> io::Result<crate::apart::Started> {
    let program = crate::hold::own_program()?;
    let (_, started) = crate::apart::start_watched(
        &program,
        &[std::ffi::OsStr::new("serve"), root.as_os_str()],
        root,
        "broker",
    )?;
    Ok(started)
}

/// How long a server `launch_after` started waits for the one before it to let the folder go:
/// as long as that one has to step down, or to be ended once it hasn't, and more.
pub const AFTER: Duration = Duration::from_secs(30);

/// Starts this Cellix's server for `root`, as `launch` does, to serve it once the server that
/// holds it now lets it go: as that one steps down, the folder is this one's, before a window
/// of an older Cellix starts that Cellix's again as it reconnects (#109). It waits `AFTER` at
/// most, and ends then if the folder is still held. Returns once it's in line; fails if it ends
/// first, or isn't in line within `IN_LINE_MOST`, when it's ended. `waiting` is called once
/// should that take past `IN_LINE_SAID`.
pub fn launch_after(root: &Path, mut waiting: impl FnMut()) -> io::Result<()> {
    let program = crate::hold::own_program()?;
    let after = cellix_agent::socket_path(root).with_extension("after");
    if let Some(sockets) = after.parent() {
        cellix_agent::private_beside(sockets)?;
    }
    let _ = std::fs::remove_file(after);
    let (_, started) = crate::apart::start_watched(
        &program,
        &[
            std::ffi::OsStr::new("serve"),
            std::ffi::OsStr::new("--after"),
            root.as_os_str(),
        ],
        root,
        "broker",
    )?;
    // In line for the folder before the server that holds it is asked to go: one asked first,
    // as when this waited only 5 s and a start on a busy machine took longer, leaves the folder
    // to whichever window reconnects first (#109, verify57).
    let began = Instant::now();
    let deadline = began + IN_LINE_MOST;
    let marker = cellix_agent::socket_path(root).with_extension("after");
    let mut said = false;
    loop {
        let (in_line_now, running) = (cellix_agent::route::waiting(root), started.running());
        match in_line(Instant::now(), deadline, in_line_now, running) {
            InLine::Ready => return Ok(()),
            InLine::Ended => return Err(io::Error::other("ended as it started")),
            InLine::TooLate => {
                // Not left to take the folder once it's ready, after the restart has failed.
                let late = format!("wasn't ready within {} s", IN_LINE_MOST.as_secs());
                let ended =
                    ended_for_certain(|| started.end(), || started.running(), &marker, ENDING_MOST);
                let why = if ended {
                    late
                } else {
                    format!("{late}, and couldn't be ended: {}", still_runs(&started))
                };
                return Err(io::Error::new(io::ErrorKind::TimedOut, why));
            }
            InLine::Waiting => {}
        }
        if !said && began.elapsed() >= IN_LINE_SAID {
            said = true;
            waiting();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// What `launch_after` makes of one look at the server it started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InLine {
    /// In line for the folder in time.
    Ready,
    /// It ended before it was in line.
    Ended,
    /// Not in line by the deadline.
    TooLate,
    /// Not yet.
    Waiting,
}

/// One look at the server `launch_after` started: `now` is when the look was over, taken
/// after the rest, `marker` whether its in-line file was there, `running` whether it runs
/// (None while that can't be told). The time goes first: a look that comes late, as when this
/// process got no time for a while, takes nothing it finds then as in time. An in-line file
/// left by one that has ended is no one in line (claude-1's Linux check of 9c25d688).
fn in_line(now: Instant, deadline: Instant, marker: bool, running: Option<bool>) -> InLine {
    if now >= deadline {
        return InLine::TooLate;
    }
    if running == Some(false) {
        return InLine::Ended;
    }
    if marker {
        InLine::Ready
    } else {
        InLine::Waiting
    }
}

/// Ends the server `launch_after` started once it's too late, before the old one is told
/// anything, one that got in line meanwhile too: asked to end (`end`), then seen gone
/// (`running` false) within `most`, when the in-line file it may have left goes with it. One
/// still running then, or that can't be told, isn't taken for ended: false, and its file is
/// left, as it's still in line.
fn ended_for_certain(
    end: impl Fn(),
    running: impl Fn() -> Option<bool>,
    marker: &Path,
    most: Duration,
) -> bool {
    end();
    let until = Instant::now() + most;
    loop {
        if running() == Some(false) {
            let _ = std::fs::remove_file(marker);
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// What still runs of a started server that wasn't ended, and how the person ends it.
fn still_runs(started: &crate::apart::Started) -> String {
    match started {
        crate::apart::Started::Process(pid) => {
            format!("process {pid} still runs; `kill {pid}` ends it")
        }
        crate::apart::Started::Job { label, .. } => {
            format!("its job {label} still runs; `launchctl remove {label}` ends it")
        }
    }
}

/// How long `launch_after` waits to see a server it ended gone.
const ENDING_MOST: Duration = Duration::from_secs(10);

/// How long `launch_after` waits for the server it started to be in line for the folder: a
/// first start after an update, or a start beside other work, takes longer than the 5 s it
/// once had.
const IN_LINE_MOST: Duration = Duration::from_secs(30);
/// After this, `launch_after` says it's waiting.
const IN_LINE_SAID: Duration = Duration::from_secs(3);

/// Connects to `root`'s server as a client: the folder's socket, `view 1`, and the binary
/// protocol from there. Gives the two halves, for a `Stream` or a bridge.
pub fn connect(root: &Path) -> io::Result<(UnixStream, UnixStream)> {
    let path = cellix_agent::socket_path(root);
    let mut stream = cellix_agent::connect(&path)?;
    writeln!(stream, "{}", cellix_wire::GREETING)?;
    let reader = stream.try_clone()?;
    Ok((reader, stream))
}

/// How long a client waits for an old broker to let the folder go.
const START_TIME: Duration = Duration::from_secs(5);
/// After this, a client says the server is starting.
const START_SAID: Duration = Duration::from_secs(1);
/// How many times a server started here may end before answering: one ends at once when
/// another holds the folder, as one that is letting it go does.
const ENDS_ALLOWED: u32 = 2;

/// The message a whole frame holds, if it's one.
fn message_of(frame: &[u8]) -> Option<ServerMsg> {
    let payload = match *frame.first()? {
        cellix_wire::frame::MSG => frame.get(5..)?.to_vec(),
        cellix_wire::frame::DEFLATED => cellix_wire::inflate(frame.get(5..)?).ok()?,
        _ => return None,
    };
    cellix_wire::decode(&payload).ok()
}

/// A connection to the folder's server that has answered a client's hello.
pub struct Reached {
    pub socket: UnixStream,
    /// The answer as it came, a whole frame, to pass on.
    pub answer: Vec<u8>,
    pub said: ServerMsg,
}

/// The first folder can load while the terminal learns its cell size. Send
/// only the route greeting until the display is known. A reconnect to a
/// particular runtime must always use the ordinary identity check in reach.
pub(crate) struct Preparing {
    root: std::path::PathBuf,
    socket: std::thread::JoinHandle<io::Result<(UnixStream, UnixStream)>>,
}

impl Preparing {
    pub(crate) fn start(root: &Path) -> Option<Self> {
        let folder = root.to_path_buf();
        let socket = std::thread::Builder::new()
            .spawn(move || {
                match connect(&folder) {
                    Ok(pair) => return Ok(pair),
                    Err(e)
                        if !matches!(
                            e.kind(),
                            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                        ) =>
                    {
                        return Err(e);
                    }
                    Err(_) => {}
                }
                launch(&folder)?;
                let started = Instant::now();
                loop {
                    match connect(&folder) {
                        Err(_) if started.elapsed() < Duration::from_millis(500) => {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        result => return result,
                    }
                }
            })
            .ok()?;
        Some(Self {
            root: root.into(),
            socket,
        })
    }

    pub(crate) fn finish(self, root: &Path, hello: &[u8]) -> Option<Reached> {
        if self.root != root {
            return None;
        }
        greet(self.socket.join().ok()?.ok()?, hello).ok()
    }
}

/// Says `hello` (a whole frame) to a connected server and takes its answer.
fn greet((mut reader, mut writer): (UnixStream, UnixStream), hello: &[u8]) -> io::Result<Reached> {
    // Before the hello, as a server can answer and close at once; one that has closed already
    // is read for what it said.
    cellix_agent::route::wait_at_most(&reader, Some(START_MOST))?;
    writer.write_all(hello)?;
    writer.flush()?;
    let answer = read_raw(&mut reader)?.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "the folder's broker isn't a server",
        )
    })?;
    let said = message_of(&answer).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "the folder's broker isn't a server",
        )
    })?;
    // Refused, with EINVAL, by macOS on a socket whose server has closed since it answered,
    // as one refusing a client may: the answer is what was asked for, and reads end there.
    let _ = reader.set_read_timeout(None);
    Ok(Reached {
        socket: writer,
        answer,
        said,
    })
}

/// Ends what holds the folder's socket without speaking the server's protocol, a broker
/// from before servers: it has no `App`, so nothing is lost, and the sessions it watched run
/// on in their hosts for the server to watch.
fn retire_broker(root: &Path) {
    let Ok(stream) = cellix_agent::connect(&cellix_agent::socket_path(root)) else {
        return;
    };
    let Some(pid) = cellix_agent::route::legacy_broker_pid(&stream) else {
        return;
    };
    if pid <= 1 || pid as u32 == std::process::id() {
        return;
    }
    // SAFETY: kill only sends a signal, or with 0 asks whether the process is there.
    unsafe {
        libc::kill(pid, libc::SIGTERM);
    }
    let deadline = Instant::now() + START_TIME;
    // SAFETY: as above.
    while unsafe { libc::kill(pid, 0) } == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Finds `root`'s server and says `hello` to it: the one that runs, else one started here.
/// With `runtime`, only that server: none is ever started, and its going is `NotFound`. What
/// holds the folder without speaking the protocol, a broker from before servers, is retired
/// and a server started in its place.
pub fn reach(root: &Path, hello: &[u8], runtime: Option<&str>) -> io::Result<Reached> {
    reach_saying(root, hello, runtime, || {})
}

/// `reach`, calling `starting` once when a server it started hasn't answered in a moment. It
/// waits while that server runs, or while another holds the folder, up to `START_MOST`; when
/// the server it started ends without answering, it starts one again, and fails after
/// `ENDS_ALLOWED` ends.
pub fn reach_saying(
    root: &Path,
    hello: &[u8],
    runtime: Option<&str>,
    mut starting: impl FnMut(),
) -> io::Result<Reached> {
    let gone = || io::Error::new(io::ErrorKind::NotFound, "the workspace's server is gone");
    match connect(root).and_then(|pair| greet(pair, hello)) {
        Ok(reached) => return Ok(reached),
        Err(e) if runtime.is_some() => {
            return Err(match e.kind() {
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => gone(),
                _ => e,
            });
        }
        Err(e) if e.kind() == io::ErrorKind::InvalidData => retire_broker(root),
        Err(_) => {}
    }
    // The folder a server started here would answer in, closed where it's this user's own.
    // Another account's is said at once, with what to do: a server could never answer there.
    if let Some(sockets) = cellix_agent::socket_path(root).parent() {
        cellix_agent::private_beside(sockets)?;
    }
    let began = Instant::now();
    let mut started = None;
    let (mut ends, mut said) = (0, false);
    loop {
        if started.is_none() {
            started = Some(launch_watched(root)?);
        }
        let failed = match connect(root).and_then(|pair| greet(pair, hello)) {
            Ok(reached) => return Ok(reached),
            Err(e) => e,
        };
        // One that ended without answering, while nothing else holds the folder: started
        // again, as one started while another was letting the folder go leaves at once.
        let ended = started.as_ref().and_then(crate::apart::Started::running) == Some(false)
            && !cellix_agent::route::held(root);
        if ended {
            ends += 1;
            if ends > ENDS_ALLOWED {
                return Err(io::Error::other(format!(
                    "the workspace's server ended as it started ({failed})"
                )));
            }
            started = None;
        } else if began.elapsed() > START_MOST {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!(
                    "the workspace's server didn't answer in {} s ({failed})",
                    START_MOST.as_secs()
                ),
            ));
        }
        if !said && began.elapsed() >= START_SAID {
            said = true;
            starting();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Asks `root`'s server to step down, keeping its sessions, and waits for it to go: what
/// retires a server whose program an upgrade took away. Says whether a server took it; a
/// broker from before servers doesn't, and is signalled instead.
pub fn step_down(root: &Path) -> bool {
    step_down_saying(root) == Ending::Gone
}

/// `step_down`, saying what came of it: a server that stays says why, and one that doesn't
/// answer is told apart from both (Codex's recheck of #107, 14).
pub fn step_down_saying(root: &Path) -> Ending {
    shutdown(root, true, None)
}

/// The server a stop or a restart is for: what names it (its runtime), and its process, where it
/// said. It says the first again on the connection that asks it to end, before it's asked.
pub type Chosen<'a> = (&'a str, Option<u32>);

/// `step_down`, of the server that is process `pid`, and answers as `runtime` where that's known:
/// asked only on a connection whose other end is that process. A socket bound again by another
/// server since is left alone.
pub fn step_down_of(root: &Path, pid: u32, runtime: Option<&str>) -> Ending {
    step_down_as(root, (true, false), pid, runtime)
}

fn step_down_as(root: &Path, how: (bool, bool), pid: u32, runtime: Option<&str>) -> Ending {
    shutdown_checked(
        &cellix_agent::socket_path(root),
        how,
        Some(pid),
        GO,
        None,
        false,
        runtime.map(|runtime| (runtime, Some(pid))),
    )
}

/// `step_down_of`, ending what can't be kept, as the person said to once told what it is.
pub fn step_down_ending_of(root: &Path, pid: u32, runtime: Option<&str>) -> Ending {
    step_down_as(root, (true, true), pid, runtime)
}

/// Asks `root`'s server to end, if it's still the one `chosen`, and what runs in it, and waits
/// for it to go: `cellix server stop`. Only while what it would end is what was listed under the
/// token `expect`.
pub fn stop(root: &Path, expect: &str, chosen: Chosen) -> Ending {
    stop_as(root, expect, chosen, false)
}

fn stop_as(root: &Path, expect: &str, chosen: Chosen, agreed: bool) -> Ending {
    shutdown_checked(
        &cellix_agent::socket_path(root),
        (false, false),
        None,
        GO,
        Some(expect),
        agreed,
        Some(chosen),
    )
}

/// `stop`, where the person agreed to stop whatever runs: a server from before it could check
/// what it would end is asked as such a server is, naming nothing, rather than refused; one
/// that can is asked by `expect`, its listed token or a stop of whatever runs (claude-1 on
/// batch 13's Linux check: "Restart it, then stop it" can't be the only way out).
pub fn stop_agreed(root: &Path, expect: &str, chosen: Chosen) -> Ending {
    stop_as(root, expect, chosen, true)
}

/// What came of asking a server to end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ending {
    /// It took it and went.
    Gone,
    /// It took a stop of whatever runs and went, ending these, as it counted them then.
    Ended(Vec<String>),
    /// None answered as a server.
    NotTaken,
    /// It answered that it stays (`ServerMsg::NotStopped`): what it would end changed since it
    /// was listed, or its unsaved edits couldn't be kept; or it can't check what it would end,
    /// being from before it could, and wasn't asked.
    Stays { changed: bool, why: String },
    /// It took the request and said nothing more in time, or its connection closed without
    /// its goodbye: never taken for gone (Codex's recheck of #107, 14).
    Unanswered,
    /// Another server than the one meant answers on the socket now, or it can't be told to be
    /// that one: nothing was asked of it.
    Elsewhere,
    /// It stays, as these would end with it, in the person's words (1.29): asked to keep its
    /// sessions, it can't keep them.
    Staying(Vec<String>),
}

impl Ending {
    /// Whether it went, as asked.
    pub fn went(&self) -> bool {
        matches!(self, Ending::Gone | Ending::Ended(_))
    }
}

fn shutdown(root: &Path, keep_sessions: bool, expect: Option<&str>) -> Ending {
    shutdown_checked(
        &cellix_agent::socket_path(root),
        (keep_sessions, false),
        None,
        GO,
        expect,
        false,
        None,
    )
}

/// How long a server that heard it's to end has to go: to write what it hadn't saved and leave.
const GO: Duration = Duration::from_secs(10);

/// How long asking a server to end waits on each step: to connect, to be heard, and for its
/// answer.
const ASK: Duration = Duration::from_secs(5);

/// `shutdown`, of the server listening at `socket`, asked only if that's process `meant`, where
/// one is meant: the connection's own other end is looked at before a word is written, as the
/// path can have been bound again by another server since. Each step is bounded: on Linux a
/// connect to a hung server whose backlog is full waits for good, and restart waited with it.
/// Once it heard, it has `go` in all to go: a server that keeps talking, or falls silent with
/// the connection open, hasn't gone.
#[cfg(test)]
fn shutdown_at(
    socket: &Path,
    (keep_sessions, end_unheld): (bool, bool),
    meant: Option<u32>,
    go: Duration,
) -> Ending {
    shutdown_checked(
        socket,
        (keep_sessions, end_unheld),
        meant,
        go,
        None,
        false,
        None,
    )
}

/// `shutdown_at`, of the server `chosen`, where one is: it names itself in its welcome on this
/// very connection, and another is asked nothing (codex-review on #285). With `expect`, only while what it would end is what was listed under
/// that token, asked only of a server that checks it (Codex's recheck of #107, 11); one that
/// can't is asked naming nothing only where the person `agreed` to whatever runs. Gone only
/// once it says goodbye, or, from a server before goodbyes, closes the connection.
fn shutdown_checked(
    socket: &Path,
    (keep_sessions, end_unheld): (bool, bool),
    meant: Option<u32>,
    go: Duration,
    expect: Option<&str>,
    agreed: bool,
    chosen: Option<Chosen>,
) -> Ending {
    let Ok(mut writer) = cellix_agent::route::connect_within(socket, ASK) else {
        return Ending::NotTaken;
    };
    if let Some(meant) = meant
        && cellix_agent::route::stream_peer(&writer) != Some(meant)
    {
        return Ending::Elsewhere;
    }
    let _ = writer.set_write_timeout(Some(ASK));
    if writeln!(writer, "{}", cellix_wire::GREETING).is_err() {
        return Ending::NotTaken;
    }
    let Ok(reader) = writer.try_clone() else {
        return Ending::NotTaken;
    };
    let _ = reader.set_read_timeout(Some(ASK));
    let hello = ClientMsg::Hello(cellix_wire::Hello {
        major: cellix_wire::MAJOR,
        minor: cellix_wire::MINOR,
        version: env!("CARGO_PKG_VERSION").into(),
        client: cellix_wire::ClientKind::Terminal,
        runtime: None,
        display: cellix_wire::Display::default(),
        caps: cellix_wire::Caps::default(),
    });
    let said = cellix_wire::write(&mut writer, &hello, false).and_then(|_| writer.flush());
    if said.is_err() {
        return Ending::NotTaken;
    }
    // One deadline for all of it, the answer's first frame too: read by read, a server
    // sending a little now and then held the asking for good (batch 5 review, 6).
    let until = Instant::now() + go;
    let mut reader = BufReader::new(Until {
        stream: reader,
        until,
    });
    // Its answer to the hello says it's a server, and which: a broker of before closes it
    // unanswered. Only then is it asked, and only as it can be: a stop that names what it may
    // end goes only to a server that checks that (Codex's recheck of #107, 11).
    let minor = match cellix_wire::read(&mut reader) {
        Ok(cellix_wire::Incoming::Msg(payload)) => match cellix_wire::decode::<ServerMsg>(&payload)
        {
            Ok(ServerMsg::Welcome(welcome)) => {
                if chosen.is_some_and(|(runtime, _)| runtime != welcome.runtime) {
                    return Ending::Elsewhere;
                }
                welcome.minor
            }
            // One of another major doesn't say its runtime: its process tells it.
            Ok(ServerMsg::Refused(refused)) => {
                let same = |pid: Option<u32>| {
                    pid.is_some() && pid == cellix_agent::route::stream_peer(&writer)
                };
                if chosen.is_some_and(|(_, pid)| !same(pid)) {
                    return Ending::Elsewhere;
                }
                refused.minor
            }
            _ => return Ending::NotTaken,
        },
        _ => return Ending::NotTaken,
    };
    let checked = minor >= cellix_wire::STOP_CHECKED_SINCE;
    let expect = match expect {
        Some(_) if !checked && agreed => None,
        // What names an expectation came from a server that checks one, as each that lists a
        // token does: this is another, and what was agreed to is never dropped for it
        // (codex-review on #285, 3).
        Some(_) if !checked => {
            return Ending::Stays {
                changed: true,
                why: "another server runs there now, too old to check what you agreed to. Ask \
                      again"
                    .into(),
            };
        }
        expect => expect,
    };
    let shutdown = ClientMsg::Shutdown {
        keep_sessions,
        end_unheld,
        expect: expect.map(str::to_string),
    };
    let asked = cellix_wire::write(&mut writer, &shutdown, false).and_then(|_| writer.flush());
    if asked.is_err() {
        return Ending::NotTaken;
    }
    // Then it says goodbye and goes, or says it stays. One from before goodbyes were said to
    // the one asking only closed the connection. Asked to stop whatever runs, it says what it
    // ended first.
    let mut ended = None;
    loop {
        match cellix_wire::read(&mut reader) {
            Ok(cellix_wire::Incoming::Msg(payload)) => {
                match cellix_wire::decode::<ServerMsg>(&payload) {
                    Ok(ServerMsg::NotStopped { changed, why }) => {
                        return Ending::Stays { changed, why };
                    }
                    // A server from 1.29 on, asked to keep sessions it can't, says what would
                    // end, for the person to agree to (restart review, 3).
                    Ok(ServerMsg::Staying { ending }) => return Ending::Staying(ending),
                    Ok(ServerMsg::Ended { ended: names }) => ended = Some(names),
                    Ok(ServerMsg::Bye { .. }) => return ended.map_or(Ending::Gone, Ending::Ended),
                    _ => {}
                }
            }
            Ok(_) => {}
            Err(e)
                if !checked
                    && matches!(
                        e.kind(),
                        io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset
                    ) =>
            {
                return Ending::Gone;
            }
            Err(_) => return Ending::Unanswered,
        }
    }
}

/// A stream read against one deadline in all: each read waits only what's left, and a read
/// that waits past it says TimedOut, however little comes before.
struct Until {
    stream: std::os::unix::net::UnixStream,
    until: Instant,
}

impl io::Read for Until {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        loop {
            let left = self.until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            cellix_agent::route::wait_at_most(&self.stream, Some(left.min(ASK)))?;
            match io::Read::read(&mut self.stream, into) {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock
                            | io::ErrorKind::TimedOut
                            | io::ErrorKind::Interrupted
                    ) => {}
                read => return read,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{InLine, device, ended_for_certain, folder_gone, in_line};
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    /// A restart's look at the server it started goes by the time first: one that comes late,
    /// as when the restart got no time for a while, takes nothing it finds then as in time,
    /// and the server is ended. Its in-line file left by one that has ended is no one in line
    /// (claude-1's linux-check of 9c25d688: a restart said "Restarted" where its server was in
    /// line only after 45 s).
    #[test]
    fn a_restarts_server_in_line_only_after_its_time_is_too_late() {
        use std::time::Instant;
        let began = Instant::now();
        let deadline = began + Duration::from_secs(30);
        let (early, at, late) = (
            began + Duration::from_secs(29),
            deadline,
            began + Duration::from_secs(46),
        );
        let cases = [
            (early, false, Some(true), InLine::Waiting),
            (early, false, None, InLine::Waiting),
            (early, true, Some(true), InLine::Ready),
            (early, true, None, InLine::Ready),
            (early, false, Some(false), InLine::Ended),
            (early, true, Some(false), InLine::Ended),
            (at, false, Some(true), InLine::TooLate),
            (at, true, Some(true), InLine::TooLate),
            (late, true, Some(true), InLine::TooLate),
            (late, true, None, InLine::TooLate),
            (late, false, Some(false), InLine::TooLate),
        ];
        let wrong: Vec<String> = cases
            .into_iter()
            .filter_map(|(now, marker, running, meant)| {
                let got = in_line(now, deadline, marker, running);
                (got != meant).then(|| {
                    format!(
                        "{:?} after the start, in line {marker}, running {running:?}: \
                         {got:?}, not {meant:?}",
                        now - began
                    )
                })
            })
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// Too late, the server a restart started is ended for certain before the old one is told
    /// anything: it's seen gone, with any in-line file it left; one that still runs is said,
    /// so the old one keeps the folder and nothing is in line behind it unsaid.
    #[test]
    fn a_restarts_server_too_late_is_seen_ended_or_said() {
        use std::cell::Cell;
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("s.after");
        // Ends a few looks after it's asked to.
        std::fs::write(&marker, "1").unwrap();
        let (asked, looks) = (Cell::new(false), Cell::new(0));
        let running = || {
            if asked.get() {
                looks.set(looks.get() + 1);
            }
            Some(looks.get() < 3)
        };
        let ended = ended_for_certain(|| asked.set(true), running, &marker, Duration::from_secs(5));
        assert!(ended && asked.get());
        assert!(looks.get() >= 3, "seen gone, not taken for gone");
        assert!(!marker.exists(), "its in-line file goes with it");
        // Never ends: not taken for ended, and its file stays, as it's still in line.
        std::fs::write(&marker, "1").unwrap();
        let ended = ended_for_certain(|| {}, || Some(true), &marker, Duration::from_millis(200));
        assert!(!ended);
        assert!(marker.exists());
        // Can't be told: not taken for ended either.
        let ended = ended_for_certain(|| {}, || None, &marker, Duration::from_millis(200));
        assert!(!ended);
    }

    /// A stop that names what it may end goes only to a server that checks it, read from its
    /// welcome first; and one that took the stop and said nothing more is never taken for
    /// gone (Codex's recheck of #107, 11 and 14).
    #[test]
    fn a_stop_goes_only_where_its_checked_and_only_a_goodbye_is_gone() {
        use cellix_wire::{ClientMsg, Incoming, STOP_CHECKED_SINCE, ServerMsg, Welcome};
        use std::io::BufRead;
        for minor in [STOP_CHECKED_SINCE - 1, STOP_CHECKED_SINCE] {
            let dir = tempfile::tempdir_in("/tmp").unwrap();
            let path = dir.path().join("s.sock");
            let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
            let (asked, heard) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let _hello = cellix_wire::read(&mut reader);
                // Before the welcome: an asker that leaves on it has closed by then.
                let wait = Some(Duration::from_secs(2));
                reader.get_ref().set_read_timeout(wait).unwrap();
                let welcome = ServerMsg::Welcome(Welcome {
                    major: cellix_wire::MAJOR,
                    minor,
                    version: "0.0.0".into(),
                    runtime: "r".into(),
                    view: 1,
                    folder: "/".into(),
                });
                cellix_wire::write(&mut stream, &welcome, false).unwrap();
                let stop = matches!(
                    cellix_wire::read(&mut reader),
                    Ok(Incoming::Msg(payload))
                        if matches!(
                            cellix_wire::decode::<ClientMsg>(&payload),
                            Ok(ClientMsg::Shutdown { .. })
                        )
                );
                let _ = asked.send(stop);
                // Nothing more is said, and it doesn't go, past the asker's wait.
                std::thread::sleep(super::ASK + Duration::from_secs(2));
            });
            let ending = super::shutdown_checked(
                &path,
                (false, false),
                None,
                super::GO,
                Some("listed"),
                false,
                None,
            );
            let stop = heard.recv().unwrap();
            if minor < STOP_CHECKED_SINCE {
                assert!(!stop, "a server that can't check it isn't asked");
                assert!(
                    matches!(&ending, super::Ending::Stays { changed: true, why }
                        if why.contains("too old to check")),
                    "{ending:?}"
                );
            } else {
                assert!(stop);
                assert_eq!(ending, super::Ending::Unanswered);
            }
        }
    }

    /// A step-down to a server that's hung with its backlog full gives up, rather than wait on
    /// the connection for good, as a connect there does on Linux.
    #[test]
    fn a_step_down_to_a_full_backlog_gives_up() {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let path = dir.path().join("hung.sock");
        // A listener that never accepts, with the smallest backlog: as a server stopped dead.
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        // SAFETY: listen again on the listener's own descriptor, only to shrink its backlog.
        unsafe { libc::listen(std::os::fd::AsRawFd::as_raw_fd(&listener), 0) };
        let mut knocks = Vec::new();
        while let Ok(stream) =
            cellix_agent::route::connect_within(&path, Duration::from_millis(300))
        {
            knocks.push(stream);
            assert!(knocks.len() < 1000, "the backlog never filled");
        }
        let (said, heard) = std::sync::mpsc::channel();
        let at = path.clone();
        std::thread::spawn(move || {
            let _ = said.send(super::shutdown_at(&at, (true, false), None, super::GO));
        });
        let stepped = heard
            .recv_timeout(Duration::from_secs(20))
            .expect("the step-down waited on its connection");
        assert!(!stepped.went(), "{stepped:?}");
        drop(listener);
    }

    /// Reads on `stream` end once it has been quiet for 300 ms. macOS refuses the timeout, with
    /// EINVAL, on a socket whose peer has already closed: then a read returns what it sent and
    /// then its end, with no timeout needed.
    fn quiet_after_300_ms(stream: &std::os::unix::net::UnixStream) {
        if let Err(e) = stream.set_read_timeout(Some(Duration::from_millis(300))) {
            assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput, "{e}");
        }
    }

    /// A server that answers what's asked of it as a test says, recording what it was sent.
    fn endpoint(
        then: impl FnOnce(&mut std::os::unix::net::UnixStream) + Send + 'static,
    ) -> (
        tempfile::TempDir,
        std::path::PathBuf,
        std::sync::mpsc::Receiver<Vec<u8>>,
    ) {
        use std::io::{Read, Write};
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let path = dir.path().join("server.sock");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let (sent, heard) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            // What came before it answered: the view's greeting, the hello and the request.
            quiet_after_300_ms(&stream);
            // All of it, until the line falls quiet: answering and closing after the first
            // part would fail the rest of the asking's writes, not its read.
            let mut got = Vec::new();
            let mut chunk = [0u8; 4096];
            while let Ok(n @ 1..) = stream.read(&mut chunk) {
                got.extend_from_slice(&chunk[..n]);
            }
            let heard_any = !got.is_empty();
            let _ = sent.send(got);
            if heard_any {
                let refused = cellix_wire::ServerMsg::Refused(cellix_wire::Refused {
                    reason: cellix_wire::RefuseReason::TooOld,
                    major: 1,
                    minor: 0,
                    version: "test".into(),
                });
                let _ = cellix_wire::write(&mut stream, &refused, false);
                let _ = stream.flush();
                // The request comes once it's answered, as a server's answer says how it can
                // be asked: it's read, as a server reads it, before what the test does next.
                while let Ok(1..) = stream.read(&mut chunk) {}
                then(&mut stream);
            }
        });
        (dir, path, heard)
    }

    /// An asker gone before the endpoint reads is heard for what it sent, nothing or more, and
    /// doesn't end the endpoint: macOS refuses a read's timeout, with EINVAL, on a socket whose
    /// peer has closed, as a step-down not meant for this process does at once, and
    /// `a_step_down_asks_only_the_process_meant` failed in a verify when it closed first.
    #[test]
    fn an_endpoint_hears_an_asker_that_already_left() {
        use std::io::Write;
        for said in [&b""[..], b"hello"] {
            for _ in 0..50 {
                let (_dir, path, heard) = endpoint(|_| {});
                let mut asker = std::os::unix::net::UnixStream::connect(&path).unwrap();
                asker.write_all(said).unwrap();
                drop(asker);
                assert_eq!(
                    heard.recv_timeout(Duration::from_secs(5)),
                    Ok(said.to_vec())
                );
            }
        }
    }

    /// A server that answers and closes at once is heard for its answer: macOS refuses a read's
    /// timeout, with EINVAL, on a socket whose peer has closed, and taking the timeout away once
    /// the answer was read failed the greeting with "Invalid argument". The endpoint closes as it
    /// answers, while the asker is still waking from its read.
    #[test]
    fn a_greeting_answered_then_closed_at_once_is_the_answer() {
        for _ in 0..20 {
            let (_dir, path, _heard) = endpoint(|_| {});
            let stream = std::os::unix::net::UnixStream::connect(&path).unwrap();
            let reader = stream.try_clone().unwrap();
            match super::greet((reader, stream), b"hello") {
                Ok(reached) => assert!(
                    matches!(reached.said, cellix_wire::ServerMsg::Refused(_)),
                    "answered {:?}",
                    reached.said
                ),
                Err(e) => panic!("the answer was lost: {e}"),
            }
        }
    }

    /// The same of a server that had closed before the asker got to wait for its answer, as where
    /// the machine gave the asker no time: refused, a client went on to start a server, or said
    /// "Invalid argument" (codex-review on #373). What's read and what's written are two
    /// connections here, so the one that answers is sure to be closed by then.
    #[test]
    fn a_greeting_answered_and_closed_before_its_waited_for_is_the_answer() {
        use std::os::unix::net::UnixStream;
        let (reader, mut answers) = UnixStream::pair().unwrap();
        let (writer, _hears) = UnixStream::pair().unwrap();
        let refused = cellix_wire::ServerMsg::Refused(cellix_wire::Refused {
            reason: cellix_wire::RefuseReason::TooOld,
            major: cellix_wire::MAJOR + 1,
            minor: 0,
            version: "0.0.0".into(),
        });
        cellix_wire::write(&mut answers, &refused, false).unwrap();
        drop(answers);
        match super::greet((reader, writer), b"hello") {
            Ok(reached) => assert!(
                matches!(reached.said, cellix_wire::ServerMsg::Refused(_)),
                "answered {:?}",
                reached.said
            ),
            Err(e) => panic!("the answer was lost: {e}"),
        }
    }

    /// Asked of the process meant only: a socket bound again by another since gets nothing, not
    /// even the greeting (batch 3 review, 3.5).
    #[test]
    fn a_step_down_asks_only_the_process_meant() {
        let (_dir, path, heard) = endpoint(|_| {});
        // The endpoint is this process; another is meant.
        let asked = super::shutdown_at(&path, (true, false), Some(1), Duration::from_secs(2));
        assert_eq!(asked, super::Ending::Elsewhere);
        let got = heard.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(got.is_empty(), "it was sent {} bytes", got.len());
        // The one meant is asked.
        let (_dir, path, heard) = endpoint(|_| {});
        let asked = super::shutdown_at(
            &path,
            (true, false),
            Some(std::process::id()),
            Duration::from_secs(2),
        );
        assert_eq!(asked, super::Ending::Gone);
        assert!(
            !heard
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .is_empty()
        );
    }

    /// A server that answers and then keeps talking hasn't gone, whatever it says: asking gives
    /// up at its deadline (batch 3 review, 3.12).
    #[test]
    fn a_step_down_to_a_server_that_keeps_talking_gives_up_by_its_deadline() {
        let (_dir, path, _heard) = endpoint(|stream| {
            use std::io::Write;
            // A frame now and then, for good.
            while stream.write_all(&[0u8; 16]).is_ok() {
                std::thread::sleep(Duration::from_millis(300));
            }
        });
        let (said, done) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let began = std::time::Instant::now();
            let asked = super::shutdown_at(&path, (true, false), None, Duration::from_secs(2));
            let _ = said.send((asked, began.elapsed()));
        });
        let (asked, took) = done
            .recv_timeout(Duration::from_secs(20))
            .expect("asking never gave up");
        assert!(!asked.went(), "{asked:?}");
        assert!(took < Duration::from_secs(5), "{took:?}");
    }

    /// A server that sends a little now and then before it answers, frames this Cellix doesn't
    /// know or an answer a byte at a time, is given up on by the same deadline (batch 5
    /// review, 6).
    #[test]
    fn a_step_down_to_a_server_that_trickles_before_answering_gives_up_by_its_deadline() {
        use std::io::{Read, Write};
        let trickle = |bytes: Vec<u8>| {
            let dir = tempfile::tempdir_in("/tmp").unwrap();
            let path = dir.path().join("server.sock");
            let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
            std::thread::spawn(move || {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                quiet_after_300_ms(&stream);
                let mut chunk = [0u8; 4096];
                while let Ok(1..) = stream.read(&mut chunk) {}
                for byte in bytes.iter().cycle() {
                    if stream.write_all(&[*byte]).is_err() {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
            });
            (dir, path)
        };
        // Frames of a kind it doesn't know, and an answer's head that promises more.
        let unknown = vec![0xee, 0, 0, 0, 1, 0];
        let begun = vec![1, 0, 0, 1, 0, b'{'];
        for bytes in [unknown, begun] {
            let (_dir, path) = trickle(bytes);
            let (said, done) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let began = std::time::Instant::now();
                let asked = super::shutdown_at(&path, (true, false), None, Duration::from_secs(2));
                let _ = said.send((asked, began.elapsed()));
            });
            let (asked, took) = done
                .recv_timeout(Duration::from_secs(20))
                .expect("asking never gave up");
            assert!(!asked.went(), "{asked:?}");
            assert!(took < Duration::from_secs(5), "{took:?}");
        }
    }

    /// One that answers and falls silent with the connection open hasn't gone either; one that
    /// answers and closes it has (batch 3 review, 3.12).
    #[test]
    fn only_the_end_of_its_connection_says_a_server_went() {
        let (_dir, path, _heard) = endpoint(|_| {
            std::thread::sleep(Duration::from_secs(5));
        });
        let asked = super::shutdown_at(&path, (true, false), None, Duration::from_secs(1));
        assert!(!asked.went(), "{asked:?}");
        let (_dir, path, _heard) = endpoint(|_| {});
        let asked = super::shutdown_at(&path, (true, false), None, Duration::from_secs(2));
        assert_eq!(asked, super::Ending::Gone);
    }

    /// Gone only when its lookup says it isn't there and the nearest folder above it is on the
    /// device it was on: deleted or moved, alone or with what held it. Behind an error, or
    /// under a folder on another device, as on a volume that unmounted, it may come back.
    #[test]
    fn a_folder_is_gone_only_when_not_there_on_the_device_it_was_on() {
        let dir = tempfile::tempdir().unwrap();
        let volume = dir.path().join("volume");
        let root = volume.join("project");
        std::fs::create_dir_all(&root).unwrap();
        let on = device(&root).unwrap();
        assert!(!folder_gone(&root, on), "there");
        // Unreadable, as a network home that didn't answer: an error other than NotFound.
        std::fs::set_permissions(&volume, std::fs::Permissions::from_mode(0o000)).unwrap();
        let denied = std::fs::metadata(&root).is_err();
        let gone = folder_gone(&root, on);
        std::fs::set_permissions(&volume, std::fs::Permissions::from_mode(0o755)).unwrap();
        if denied {
            assert!(!gone, "behind an error");
        }
        // Moved away with what held it, as a volume's folder is out of reach once it's
        // unmounted: what's above is on another device then.
        std::fs::rename(&volume, dir.path().join("away")).unwrap();
        assert!(
            !folder_gone(&root, on.wrapping_add(1)),
            "under another device"
        );
        assert!(folder_gone(&root, on), "gone with what held it");
        std::fs::rename(dir.path().join("away"), &volume).unwrap();
        std::fs::remove_dir(&root).unwrap();
        assert!(folder_gone(&root, on), "deleted");
        // The workspace is itself a volume's mount point (/Volumes/Ext), unmounted: the folder
        // above it is there, on another device.
        assert!(
            !folder_gone(&root, on.wrapping_add(1)),
            "a mount point, unmounted"
        );
        // On Linux a mount point stays as an empty folder on the disk it's on: a project in
        // it, unmounted, finds that folder there, on another device.
        std::fs::create_dir(&root).unwrap();
        let project = root.join("project");
        assert!(
            !folder_gone(&project, on.wrapping_add(1)),
            "under a mount point left as an empty folder"
        );
    }

    /// Nothing here uses a sockets' folder another account could have put something in: a
    /// window's own connection, which carries all that's typed, is refused where others can write
    /// to the folder, and made where they can only look; and through a link standing in the
    /// folder's place nothing is connected to, bound, removed or written. Each place that does so
    /// is tried itself, not only the check they share (claude-check on 0.40.1, 1 and 7).
    #[test]
    fn no_place_here_uses_a_sockets_folder_others_can_write_to() {
        use std::os::unix::net::UnixListener;
        const CHILD: &str = "CELLIX_TEST_SOCKETS_OF_ITS_OWN";
        // In a process of its own, as every test here shares one sockets' folder otherwise.
        if std::env::var_os(CHILD).is_none() {
            let tmp = tempfile::Builder::new()
                .prefix("cxf-")
                .tempdir_in("/tmp")
                .unwrap();
            let test = std::thread::current();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", test.name().unwrap()])
                .env(CHILD, "1")
                .env("TMPDIR", tmp.path())
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && said.contains("1 passed"),
                "{said}"
            );
            return;
        }
        let root = std::env::temp_dir().join("work");
        let socket = cellix_agent::socket_path(&root);
        let sockets = socket.parent().unwrap();
        std::fs::create_dir(sockets).unwrap();
        let listener = UnixListener::bind(&socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        let open = |mode| {
            std::fs::set_permissions(sockets, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        let mut wrong = Vec::new();
        let refused = |made: std::io::Result<()>| {
            made.is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied)
        };
        open(0o777);
        if !refused(super::connect(&root).map(drop)) || listener.accept().is_ok() {
            wrong.push("a window connected where others can write");
        }
        open(0o755);
        if super::connect(&root).is_err() || listener.accept().is_err() {
            wrong.push("a window's own server was lost where others can only look");
        }
        // Now a link another account could have put there, to a folder of its own.
        let theirs = std::env::temp_dir().join("theirs");
        std::fs::rename(sockets, &theirs).unwrap();
        std::os::unix::fs::symlink(&theirs, sockets).unwrap();
        let browsers = crate::browser_socket::path_for(&root);
        std::fs::write(&browsers, "kept").unwrap();
        if !refused(super::connect(&root).map(drop)) || listener.accept().is_ok() {
            wrong.push("a window connected through a link");
        }
        if !refused(crate::browser_socket::Listener::bind(&browsers).map(drop)) {
            wrong.push("terminal-browser was answered through a link");
        }
        if std::fs::read(&browsers).ok().as_deref() != Some(b"kept") {
            wrong.push("what stood at terminal-browser's socket was removed");
        }
        if crate::browser_socket::trusted_path(&root).is_some() {
            wrong.push("an agent was told of a terminal-browser socket through a link");
        }
        if !refused(crate::pane::frames_folder(&root).map(drop))
            || theirs
                .join(
                    browsers
                        .with_extension("")
                        .with_extension("pane")
                        .file_name()
                        .unwrap(),
                )
                .exists()
        {
            wrong.push("the pane's pictures went through a link");
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
