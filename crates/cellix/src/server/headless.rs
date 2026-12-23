//! Run a workspace without a terminal. The route hands over accepted connections and
//! checks the counters to know when it can let the folder go.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use cellix_wire::{ByeReason, ClientMsg, ServerMsg, Stream};

use super::Core;

/// How many times the process was asked to end, by SIGTERM or SIGINT: a second ends it at
/// once.
static STOPPED: AtomicUsize = AtomicUsize::new(0);

extern "C" fn stop(_: libc::c_int) {
    STOPPED.fetch_add(1, Ordering::Relaxed);
    crate::wake::poke();
}

/// Whether the process was asked to end, by SIGTERM or SIGINT, since `start_headless`.
pub(crate) fn stopped() -> bool {
    STOPPED.load(Ordering::Relaxed) > 0
}

/// Prepare the server process before it starts accepting connections.
pub fn start_headless() -> io::Result<()> {
    crate::wake::start_headless()?;
    // SAFETY: this dedicated process has no terminal. The handler only sets an atomic
    // and writes one byte to the nonblocking wake pipe. The loop does the saving.
    unsafe {
        libc::signal(libc::SIGHUP, libc::SIG_IGN);
        libc::signal(libc::SIGTERM, stop as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, stop as *const () as libc::sighandler_t);
    }
    cellix_lang::wake_with(crate::wake::poke);
    cellix_agent::wake_with(crate::wake::poke);
    Ok(())
}

/// The route counts a client before handing over its connection. The core releases
/// that count when the client goes. Delay loading files and sessions until a client
/// actually needs the workspace. While `gone` is set, the workspace's folder was deleted or
/// moved away: it ends nothing, and ends itself once it holds no session at all and
/// `still_gone` says the folder is still gone (`App::sessions_running`).
/// Whatever would end it, a signal, the route letting go, the folder gone, it ends only as
/// `Core::leave` lets it: never while unsaved edits aren't on disk, or with work of its own
/// (Codex's third look at #107, 1 and 2). Until then it stays and tries again.
pub fn run_headless(
    incoming: Receiver<Stream<ServerMsg, ClientMsg>>,
    count: Arc<AtomicUsize>,
    running: &AtomicBool,
    route_done: &AtomicBool,
    gone: &AtomicBool,
    still_gone: impl Fn() -> bool,
    make: impl FnOnce() -> io::Result<Core>,
) -> io::Result<()> {
    let mut make = Some(make);
    let mut core: Option<Core> = None;
    // What it said still runs, once its folder went.
    let mut said_before: Vec<String> = Vec::new();
    let mut leaving = Leaving::default();
    loop {
        if gone.load(Ordering::SeqCst) {
            // Never made, it holds no session: what hosts keep for the folder runs on.
            let Some(server) = &mut core else {
                return Ok(());
            };
            // Nothing is ended. It goes only once it holds no session at all, and only if the
            // folder is still gone then, as one put back just after a look keeps its server;
            // even then, only once its edits are on disk (Codex's r4 look at #107, 1).
            let running = server.app().sessions_running();
            if running.is_empty() && still_gone() && leaving.went(server, true, ByeReason::Shutdown)
            {
                return Ok(());
            }
            if !running.is_empty() && running != said_before {
                server.app().note_kept(&running);
                said_before = running;
            }
        } else {
            // Back: should it go again, it's said again.
            said_before.clear();
        }
        let signals = STOPPED.load(Ordering::Relaxed);
        let stopped = signals > 0;
        // A signal is the system or the person ending the process, as at a logout, and what
        // follows a refusal is SIGKILL, which loses more: it ends what it runs itself, after
        // writing what it holds (`Core::leave_signalled`). A second ends it after the write,
        // whatever that found (claude-1's ruling for 0.40).
        if stopped {
            let Some(server) = &mut core else {
                return Ok(());
            };
            if leaving.signalled(server, signals > 1) {
                return Ok(());
            }
        }
        // Its folder given up, it still serves the windows it has while what it runs itself
        // runs: ending it would end them, and Cellix ends no session by itself.
        let owns = core
            .as_ref()
            .is_some_and(|server| !server.app().sessions_ending_with_server().is_empty());
        if !stopped && route_done.load(Ordering::SeqCst) && !owns {
            let Some(server) = &mut core else {
                return Ok(());
            };
            let reason = if server.clients() > 0 {
                ByeReason::Replaced
            } else {
                ByeReason::Shutdown
            };
            if leaving.went(server, true, reason) {
                return Ok(());
            }
        }
        while let Ok(conn) = incoming.try_recv() {
            if let Some(start) = make.take() {
                let mut workspace = start()?;
                workspace.count_in(count.clone());
                core = Some(workspace);
            }
            if let Some(server) = &mut core {
                take(server, Box::new(conn))?;
            }
        }
        let look = Duration::from_secs(1);
        let mut wait = look;
        if let Some(server) = &mut core {
            let step = server.step(Instant::now());
            running.store(server.running(), Ordering::SeqCst);
            if step.ended {
                return Ok(());
            }
            if let Some(at) = step.next {
                wait = at.saturating_duration_since(Instant::now()).min(look);
            }
        }
        if let Err(error) = crate::wake::wait_alone(wait) {
            let Some(server) = &mut core else {
                return Err(error);
            };
            if leaving.went(server, true, ByeReason::Shutdown) {
                return Err(error);
            }
            std::thread::sleep(look);
        }
    }
}

/// A server asked to end, trying again while it can't: at most once a second, and saying
/// why once for each reason.
#[derive(Default)]
struct Leaving {
    tried: Option<Instant>,
    said: Option<String>,
}

impl Leaving {
    /// `went`, for a signal: tried at once, and again each second while the write fails,
    /// unless `at_once`.
    fn signalled(&mut self, server: &mut Core, at_once: bool) -> bool {
        if !at_once
            && self
                .tried
                .is_some_and(|at| at.elapsed() < Duration::from_secs(1))
        {
            return false;
        }
        self.tried = Some(Instant::now());
        match server.leave_signalled(at_once) {
            Ok(()) => true,
            Err(why) => {
                if self.said.as_ref() != Some(&why) {
                    server
                        .app_mut()
                        .say(format!("The workspace's server stays: {why}"));
                    self.said = Some(why);
                }
                false
            }
        }
    }

    fn went(&mut self, server: &mut Core, keep_sessions: bool, reason: ByeReason) -> bool {
        if self
            .tried
            .is_some_and(|at| at.elapsed() < Duration::from_secs(1))
        {
            return false;
        }
        self.tried = Some(Instant::now());
        match server.leave(keep_sessions, reason) {
            Ok(()) => true,
            Err(why) => {
                if self.said.as_ref() != Some(&why) {
                    server
                        .app_mut()
                        .say(format!("The workspace's server stays: {why}"));
                    self.said = Some(why);
                }
                false
            }
        }
    }
}

/// Takes `conn` into `server`. One that comes after the server has ended, as a window's beside
/// the step down that ended it, both taken in one look, is let go: the server ended as it was
/// asked to, which is no failure. Taken for one, `cellix serve` exited 1 under load.
pub(super) fn take(server: &mut Core, conn: cellix_wire::ServerConn) -> io::Result<()> {
    match server.connect(conn) {
        Err(_) if server.ended() => Ok(()),
        taken => taken,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_wire::{Conn, Hello, Input, StreamOptions, WireCommand};
    use std::os::unix::net::UnixStream;

    /// Run in a child so that installing SIGTERM and the global wake pipe can never
    /// affect the parent test runner or another test running in it.
    #[test]
    fn a_headless_server_saves_edits_and_says_goodbye_on_sigterm() {
        const CHILD: &str = "CELLIX_TEST_HEADLESS_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let home = tempfile::tempdir().unwrap();
            let test = std::thread::current();
            // Its output goes to a file, not the runner's, where it lands among other tests' lines
            // and hides their results from verify's count; a file, not a pipe, so nothing it started
            // that keeps it can hold the test up.
            let said = home.path().join("child.log");
            let log = std::fs::File::create(&said).unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", test.name().unwrap()])
                .env(CHILD, "1")
                .env("HOME", home.path())
                .env("XDG_CONFIG_HOME", home.path().join(".config"))
                .env("XDG_CACHE_HOME", home.path().join(".cache"))
                .stdout(log.try_clone().unwrap())
                .stderr(log)
                .status()
                .unwrap();
            assert!(
                status.success(),
                "{}",
                std::fs::read_to_string(&said).unwrap_or_default()
            );
            assert!(
                home.path().join("saved").is_file(),
                "the child ran the test"
            );
            return;
        }

        start_headless().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        std::fs::write(root.join("story.txt"), "once\n").unwrap();
        let (a, b) = UnixStream::pair().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(Stream::waking(
            a.try_clone().unwrap(),
            a,
            StreamOptions::default(),
            crate::wake::poke,
        ))
        .unwrap();
        let client = std::thread::spawn(move || {
            // Ensure a failed assertion in the peer cannot strand a waiting loop.
            struct Stop;
            impl Drop for Stop {
                fn drop(&mut self) {
                    stop(0);
                }
            }
            let _stop = Stop;
            let mut peer = Stream::<ClientMsg, ServerMsg>::new(
                b.try_clone().unwrap(),
                b,
                StreamOptions::default(),
            );
            peer.send(&ClientMsg::Hello(Hello {
                major: cellix_wire::MAJOR,
                minor: cellix_wire::MINOR,
                version: "test".into(),
                client: cellix_wire::ClientKind::Test,
                runtime: None,
                display: Default::default(),
                caps: Default::default(),
            }))
            .unwrap();
            peer.send(&ClientMsg::Command(WireCommand::OpenFile(
                "story.txt".into(),
            )))
            .unwrap();
            peer.send(&ClientMsg::Input(Input::Text("edited ".into())))
                .unwrap();
            let mut signalled = false;
            while let Some(msg) = peer.recv_timeout(Duration::from_secs(10)) {
                match msg {
                    ServerMsg::Summary(s) if s.quit.dirty && !signalled => {
                        signalled = true;
                        // SAFETY: this test is alone in the child with the server handler installed.
                        assert_eq!(unsafe { libc::raise(libc::SIGTERM) }, 0);
                    }
                    ServerMsg::Bye {
                        reason: ByeReason::Shutdown,
                    } if signalled => return,
                    _ => {}
                }
            }
            panic!("a dirty workspace should answer SIGTERM with Bye");
        });
        let count = Arc::new(AtomicUsize::new(1));
        run_headless(
            rx,
            count.clone(),
            &AtomicBool::new(false),
            &AtomicBool::new(false),
            &AtomicBool::new(false),
            || false,
            || {
                // As `serve::workspace` makes it: what was kept is read before it's written.
                let mut app = crate::App::new(root.clone(), (80, 24));
                app.restore_state();
                Ok(Core::new(app, None))
            },
        )
        .unwrap();
        client.join().unwrap();
        assert_eq!(count.load(Ordering::SeqCst), 0);
        let state =
            std::fs::read_to_string(crate::hold::folder_of(&root).join("state.json")).unwrap();
        assert!(state.contains("edited once"));
        assert_eq!(
            std::fs::read_to_string(root.join("story.txt")).unwrap(),
            "once\n"
        );
        std::fs::write(
            std::path::PathBuf::from(std::env::var_os("HOME").unwrap()).join("saved"),
            "ok",
        )
        .unwrap();
    }

    /// Whatever would end it, the route letting go, the folder gone, the server stays while
    /// its unsaved edits can't be put on disk, and goes once they are: it never ends with the
    /// only copy, by any path (Codex's third look at #107, 1 and 2). Run in a child, as above.
    #[test]
    fn a_server_never_ends_with_edits_it_couldnt_keep() {
        const CHILD: &str = "CELLIX_TEST_HEADLESS_KEEPS_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let home = tempfile::tempdir().unwrap();
            let test = std::thread::current();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", test.name().unwrap()])
                .env(CHILD, "1")
                .env("HOME", home.path())
                .env("XDG_CONFIG_HOME", home.path().join(".config"))
                .env("XDG_CACHE_HOME", home.path().join(".cache"))
                .status()
                .unwrap();
            assert!(status.success());
            assert!(home.path().join("kept").is_file(), "the child ran the test");
            return;
        }

        start_headless().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        std::fs::write(root.join("story.txt"), "once\n").unwrap();
        let state = crate::hold::folder_of(&root).join("state.json");
        let (a, b) = UnixStream::pair().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(Stream::waking(
            a.try_clone().unwrap(),
            a,
            StreamOptions::default(),
            crate::wake::poke,
        ))
        .unwrap();
        let route_done = Arc::new(AtomicBool::new(false));
        let gone = Arc::new(AtomicBool::new(false));
        let client = {
            let (route_done, gone, state) = (route_done.clone(), gone.clone(), state.clone());
            std::thread::spawn(move || {
                // A failed assertion here never strands the server: what's in the way goes,
                // and the route lets go.
                struct Unblock(std::path::PathBuf, Arc<AtomicBool>);
                impl Drop for Unblock {
                    fn drop(&mut self) {
                        let _ = std::fs::remove_dir_all(&self.0);
                        self.1.store(true, Ordering::SeqCst);
                        crate::wake::poke();
                    }
                }
                let _unblock = Unblock(state.clone(), route_done.clone());
                let mut peer = Stream::<ClientMsg, ServerMsg>::new(
                    b.try_clone().unwrap(),
                    b,
                    StreamOptions::default(),
                );
                peer.send(&ClientMsg::Hello(Hello {
                    major: cellix_wire::MAJOR,
                    minor: cellix_wire::MINOR,
                    version: "test".into(),
                    client: cellix_wire::ClientKind::Test,
                    runtime: None,
                    display: Default::default(),
                    caps: Default::default(),
                }))
                .unwrap();
                peer.send(&ClientMsg::Command(WireCommand::OpenFile(
                    "story.txt".into(),
                )))
                .unwrap();
                peer.send(&ClientMsg::Input(Input::Text("edited ".into())))
                    .unwrap();
                let mut dirty = || loop {
                    match peer.recv_timeout(Duration::from_secs(10)) {
                        Some(ServerMsg::Summary(s)) if s.quit.dirty => return,
                        Some(_) => {}
                        None => panic!("the edit never came"),
                    }
                };
                dirty();
                // Where state.json goes, a folder that can't be written over.
                let _ = std::fs::remove_file(&state);
                std::fs::create_dir_all(state.join("in the way")).unwrap();
                peer.send(&ClientMsg::Input(Input::Text("more ".into())))
                    .unwrap();
                // Each way the server could end, in turn, and none ends it.
                for why in [&route_done, &gone] {
                    why.store(true, Ordering::SeqCst);
                    crate::wake::poke();
                    let since = Instant::now();
                    while since.elapsed() < Duration::from_secs(3) {
                        if let Some(ServerMsg::Bye { .. }) =
                            peer.recv_timeout(Duration::from_millis(200))
                        {
                            panic!("it ended with edits it couldn't keep");
                        }
                    }
                }
                std::fs::remove_dir_all(&state).unwrap();
                crate::wake::poke();
                while let Some(msg) = peer.recv_timeout(Duration::from_secs(10)) {
                    if let ServerMsg::Bye { .. } = msg {
                        return;
                    }
                }
                panic!("once they're kept it goes");
            })
        };
        let count = Arc::new(AtomicUsize::new(1));
        run_headless(
            rx,
            count.clone(),
            &AtomicBool::new(false),
            &route_done,
            &gone,
            || true,
            || {
                let mut app = crate::App::new(root.clone(), (80, 24));
                app.restore_state();
                Ok(Core::new(app, None))
            },
        )
        .unwrap();
        client.join().unwrap();
        let kept = std::fs::read_to_string(&state).unwrap();
        assert!(kept.contains("edited more once"), "{kept}");
        std::fs::write(
            std::path::PathBuf::from(std::env::var_os("HOME").unwrap()).join("kept"),
            "ok",
        )
        .unwrap();
    }
}
