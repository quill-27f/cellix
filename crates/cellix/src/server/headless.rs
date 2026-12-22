//! Run a workspace without a terminal. The route hands over accepted connections and
//! checks the counters to know when it can let the folder go.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use cellix_wire::{ByeReason, ClientMsg, ServerMsg, Stream};

use super::Core;

static STOPPED: AtomicBool = AtomicBool::new(false);

extern "C" fn stop(_: libc::c_int) {
    STOPPED.store(true, Ordering::Relaxed);
    crate::wake::poke();
}

/// Whether the process was asked to end, by SIGTERM or SIGINT, since `start_headless`.
pub(crate) fn stopped() -> bool {
    STOPPED.load(Ordering::Relaxed)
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
    loop {
        if gone.load(Ordering::SeqCst) {
            // Never made, it holds no session: what hosts keep for the folder runs on.
            let Some(server) = &mut core else {
                return Ok(());
            };
            // Nothing is ended. It goes only once it holds no session at all, and only if the
            // folder is still gone then, as one put back just after a look keeps its server.
            let running = server.app().sessions_running();
            if running.is_empty() && still_gone() {
                server.shutdown(true, ByeReason::Shutdown);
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
        let stopped = STOPPED.load(Ordering::Relaxed);
        // Its folder given up, it still serves the windows it has while what it runs itself
        // runs: ending it would end them, and Cellix ends no session by itself.
        let owns = core
            .as_ref()
            .is_some_and(|server| !server.app().sessions_ending_with_server().is_empty());
        if stopped || (route_done.load(Ordering::SeqCst) && !owns) {
            if let Some(core) = &mut core {
                let reason = if !stopped && core.clients() > 0 {
                    ByeReason::Replaced
                } else {
                    ByeReason::Shutdown
                };
                core.shutdown(true, reason);
            }
            return Ok(());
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
            if let Some(server) = &mut core {
                server.shutdown(true, ByeReason::Shutdown);
            }
            return Err(error);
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
            || Ok(Core::new(crate::App::new(root.clone(), (80, 24)), None)),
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
}
