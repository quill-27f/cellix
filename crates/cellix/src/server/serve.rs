//! `cellix serve <folder>`: the workspace's server behind the folder's socket. It holds the
//! socket as the folder's broker did (the route, `cellix_agent::route`), answering agents,
//! their hooks and the CLI; a client that says `view 1` there is handed to `Core`. The
//! workspace's `App` is made when the first client comes, so until then it's the broker it
//! always was, and starts in no time. It ends, as the broker did, when no client is attached,
//! nothing asked of it is under way and nothing it looks after runs, writing the workspace's
//! state first; and on `Shutdown`, SIGTERM or SIGINT, writing it as well.

use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use cellix_wire::{ClientMsg, ServerMsg, Stream, StreamOptions};

use super::{Core, read_raw};
use crate::App;

/// How long the route has to let go of the socket once the server has ended.
const LET_GO: Duration = Duration::from_secs(3);

/// The workspace's App, made as a window makes it, attached to this process's own route as a
/// window is: every request path (hooks, `cellix open`, plans, IDE calls) reaches it as it did
/// a window's.
fn workspace(root: &Path) -> io::Result<Core> {
    let mut app = App::new(root.to_path_buf(), (80, 24));
    app.restore_state();
    let modes = (false, app.agents_may_start(), false);
    let never = || Err(io::Error::other("the server holds the route itself"));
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
    super::start_headless()?;
    let root = dunce::canonicalize(root)?;
    // Connections handed over and not yet gone: the route lives while any is.
    let count = Arc::new(AtomicUsize::new(0));
    // Sessions in the App's own side pane, which end with this process.
    let running = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    let (conns, incoming) = std::sync::mpsc::channel::<Stream<ServerMsg, ClientMsg>>();
    let views: cellix_agent::route::Views = {
        let count = count.clone();
        Box::new(move |reader, writer| {
            count.fetch_add(1, Ordering::SeqCst);
            let stream = Stream::<ServerMsg, ClientMsg>::waking(
                reader,
                writer,
                StreamOptions::default(),
                crate::wake::poke,
            );
            if conns.send(stream).is_err() {
                count.fetch_sub(1, Ordering::SeqCst);
            }
            crate::wake::poke();
        })
    };
    let (desk, start_desk) = crate::broker::desk(&root, Some(views), stop.clone())?;
    let showing = desk.showing.clone();
    let held = crate::hold::folder_of(&root);
    let busy = {
        let (count, running) = (count.clone(), running.clone());
        move || {
            count.load(Ordering::SeqCst) > 0
                || running.load(Ordering::SeqCst)
                || !crate::hold::left_running(&held).is_empty()
        }
    };
    let (bound, ready) = std::sync::mpsc::channel();
    let route_done = Arc::new(AtomicBool::new(false));
    let route = {
        let (root, route_done) = (root.clone(), route_done.clone());
        std::thread::spawn(move || {
            let served = cellix_agent::route::serve(&root, busy, Some(desk), move |windows| {
                start_desk(windows);
                let _ = bound.send(());
            });
            route_done.store(true, Ordering::SeqCst);
            crate::wake::poke();
            served
        })
    };
    // Bound, or another holds the folder and it's theirs.
    if ready.recv().is_err() {
        return route
            .join()
            .map_err(|_| io::Error::other("workspace route panicked"))?;
    }
    let ran = super::run_headless(incoming, count, &running, &route_done, || {
        let mut core = workspace(&root)?;
        core.showing = Some(showing);
        Ok(core)
    });
    // The route lets the socket go with the server, whoever is still attached to it.
    stop.store(true, Ordering::SeqCst);
    let deadline = Instant::now() + LET_GO;
    while !route.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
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
    let program = crate::hold::own_program()?;
    crate::apart::start(
        &program,
        &[std::ffi::OsStr::new("serve"), root.as_os_str()],
        root,
        "broker",
    )?;
    Ok(())
}

/// Connects to `root`'s server as a client: the folder's socket, `view 1`, and the binary
/// protocol from there. Gives the two halves, for a `Stream` or a bridge.
pub fn connect(root: &Path) -> io::Result<(UnixStream, UnixStream)> {
    let path = cellix_agent::socket_path(root);
    let mut stream = UnixStream::connect(path)?;
    writeln!(stream, "{}", cellix_wire::GREETING)?;
    let reader = stream.try_clone()?;
    Ok((reader, stream))
}

/// How long a client waits for a server it started to answer.
const START_TIME: Duration = Duration::from_secs(5);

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
    writer.write_all(hello)?;
    writer.flush()?;
    reader.set_read_timeout(Some(START_TIME))?;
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
    reader.set_read_timeout(None)?;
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
    let Ok(stream) = UnixStream::connect(cellix_agent::socket_path(root)) else {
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
    let deadline = Instant::now() + START_TIME;
    let mut launched: Option<Instant> = None;
    loop {
        // Again now and then: one started while another was still letting the folder go
        // finds it held, and leaves.
        if launched.is_none_or(|at| at.elapsed() > Duration::from_millis(500)) {
            launch(root)?;
            launched = Some(Instant::now());
        }
        match connect(root).and_then(|pair| greet(pair, hello)) {
            Ok(reached) => return Ok(reached),
            Err(e) if Instant::now() > deadline => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

/// Asks `root`'s server to step down, keeping its sessions, and waits for it to go: what
/// retires a server whose program an upgrade took away. Says whether a server took it; a
/// broker from before servers doesn't, and is signalled instead.
pub fn step_down(root: &Path) -> bool {
    let Ok((reader, mut writer)) = connect(root) else {
        return false;
    };
    let _ = reader.set_read_timeout(Some(Duration::from_secs(5)));
    let hello = ClientMsg::Hello(cellix_wire::Hello {
        major: cellix_wire::MAJOR,
        minor: cellix_wire::MINOR,
        version: env!("CARGO_PKG_VERSION").into(),
        client: cellix_wire::ClientKind::Terminal,
        runtime: None,
        display: cellix_wire::Display::default(),
        caps: cellix_wire::Caps::default(),
    });
    let shutdown = ClientMsg::Shutdown {
        keep_sessions: true,
    };
    let said = cellix_wire::write(&mut writer, &hello, false)
        .and_then(|_| cellix_wire::write(&mut writer, &shutdown, false))
        .and_then(|_| writer.flush());
    if said.is_err() {
        return false;
    }
    let mut reader = BufReader::new(reader);
    // Its answer to the hello says it's a server; a broker of before closes it unanswered.
    let answered = match cellix_wire::read(&mut reader) {
        Ok(cellix_wire::Incoming::Msg(payload)) => matches!(
            cellix_wire::decode::<ServerMsg>(&payload),
            Ok(ServerMsg::Welcome(_) | ServerMsg::Refused(_))
        ),
        _ => false,
    };
    if !answered {
        return false;
    }
    // Then it goes: its end closes the connection.
    while reader.fill_buf().is_ok_and(|b| !b.is_empty()) {
        let n = reader.buffer().len();
        reader.consume(n);
    }
    true
}
