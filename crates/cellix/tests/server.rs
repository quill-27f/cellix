//! A workspace server in its own process, driven through the public protocol.

#![cfg(unix)]

#[path = "support/signal.rs"]
mod signal;
#[path = "../src/test_program.rs"]
mod test_program;

use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use cellix_wire::{
    Caps, ClientKind, ClientMsg, Display, Hello, Input, Key, Mods, ServerMsg, WireCommand, grid,
    ledger,
};

/// How long a test waits for what it expects, as the PTY tests do: a loaded machine is slow.
const WAIT: Duration = Duration::from_secs(60);

/// A project and a home of its own, with sockets and sessions of its own: nothing reaches
/// the person's, or another test's.
struct Place {
    _dir: tempfile::TempDir,
    _tmp: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
    tmp: PathBuf,
}

impl Place {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let root = base.join("work");
        let home = base.join("home");
        // Short: a socket's path has to fit in about a hundred bytes.
        let sockets = tempfile::Builder::new()
            .prefix("cxs-")
            .tempdir_in("/tmp")
            .unwrap();
        let tmp = sockets.path().to_path_buf();
        for folder in [&root, &home, &tmp] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(root.join("notes.txt"), "one\n").unwrap();
        Self {
            _dir: dir,
            _tmp: sockets,
            root,
            home,
            tmp,
        }
    }

    /// The cache, which holds the session hosts' sockets: in the short folder, as a Mac's own
    /// temporary folder is too long for one, and no host started on GitHub's.
    fn cache(&self) -> PathBuf {
        self.tmp.join("cache")
    }

    fn cellix(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cellix"));
        command
            .current_dir(&self.root)
            .env("HOME", &self.home)
            .env("TMPDIR", &self.tmp)
            .env("XDG_CONFIG_HOME", self.home.join(".config"))
            .env("XDG_CACHE_HOME", self.cache())
            .env("XDG_DATA_HOME", self.home.join(".local/share"))
            .env("SHELL", "/bin/sh")
            // Never launchd's: a test's server is its own session's.
            .env("CELLIX_APART", "session")
            .env_remove("CELLIX_WIRE_MAJOR_FOR_TEST")
            .env_remove("CELLIX_AGENT")
            .env_remove("CELLIX_WORKSPACE")
            .env_remove("CELLIX_HELD")
            .env_remove("CELLIX_NAME");
        command
    }

    /// The folder's socket, as the server's process sees it.
    fn socket(&self) -> PathBuf {
        let root = dunce::simplified(&self.root).to_string_lossy().into_owned();
        let hash = root.bytes().fold(0xcbf29ce484222325u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        });
        // SAFETY: getuid has no preconditions.
        let uid = unsafe { libc::getuid() };
        self.tmp
            .join(format!("cellix-{uid}"))
            .join(format!("{hash:016x}.sock"))
    }

    /// Where the server keeps the workspace's state: its sessions folder, as `hold` names it.
    fn state(&self) -> PathBuf {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        self.root.hash(&mut hasher);
        (self.cache().join("cellix/sessions"))
            .join(format!("{:016x}", hasher.finish()))
            .join("state.json")
    }
}

/// A client attached through the bridge, keeping its grid as Desktop does.
struct Client {
    child: Child,
    input: Box<dyn Write + Send>,
    said: Receiver<ServerMsg>,
    grid: grid::Mirror,
    bitmaps: ledger::Held,
    /// What came besides frames, in order.
    heard: Vec<ServerMsg>,
}

fn hello(size: (u16, u16), major: u16) -> ClientMsg {
    hello_minor(size, major, cellix_wire::MINOR)
}

fn hello_minor(size: (u16, u16), major: u16, minor: u16) -> ClientMsg {
    ClientMsg::Hello(Hello {
        major,
        minor,
        version: "test".into(),
        client: ClientKind::Test,
        runtime: None,
        display: Display {
            cols: size.0,
            rows: size.1,
            ..Display::default()
        },
        caps: Caps {
            bitmaps: true,
            ..Caps::default()
        },
    })
}

impl Client {
    fn attach(place: &Place, args: &[&str], env: &[(&str, &str)], major: u16) -> Self {
        Self::attach_in(place, &place.root, args, env, major)
    }

    /// Attached to `folder`'s server, with `place`'s home: another workspace on the machine.
    fn attach_in(
        place: &Place,
        folder: &Path,
        args: &[&str],
        env: &[(&str, &str)],
        major: u16,
    ) -> Self {
        Self::attach_as(place, folder, args, env, major, cellix_wire::MINOR)
    }

    /// Attached as a client of wire `minor`: an older Desktop than this build.
    fn attach_as(
        place: &Place,
        folder: &Path,
        args: &[&str],
        env: &[(&str, &str)],
        major: u16,
        minor: u16,
    ) -> Self {
        let mut command = place.cellix();
        command
            .args(["attach", "--stdio"])
            .args(args)
            .arg(folder)
            .envs(env.iter().copied());
        Self::start(command, args, hello_minor((100, 30), major, minor))
    }

    /// Attached through `command`, which speaks the bridge's wire on its stdio.
    fn start(mut command: Command, args: &[&str], hello: ClientMsg) -> Self {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let armored = args.contains(&"--armor");
        let mut input: Box<dyn Write + Send> = if armored {
            Box::new(cellix_wire::armor::Writer::new(stdin))
        } else {
            Box::new(stdin)
        };
        let (sender, said) = channel();
        std::thread::spawn(move || {
            let mut reader: Box<dyn Read> = if armored {
                Box::new(cellix_wire::armor::Reader::new(stdout))
            } else {
                Box::new(stdout)
            };
            while let Ok(msg) = next(&mut reader) {
                if sender.send(msg).is_err() {
                    break;
                }
            }
        });
        cellix_wire::write(&mut input, &hello, false).unwrap();
        input.flush().unwrap();
        Self {
            child,
            input,
            said,
            grid: grid::Mirror::new(),
            bitmaps: ledger::Held::new(),
            heard: Vec::new(),
        }
    }

    fn send(&mut self, msg: &ClientMsg) {
        cellix_wire::write(&mut self.input, msg, false).unwrap();
        self.input.flush().unwrap();
    }

    fn key(&mut self, c: char) {
        self.send(&ClientMsg::Input(Input::Key {
            key: Key::Char(c),
            mods: Mods::default(),
            repeat: false,
        }));
    }

    /// Takes what came, applying frames and acknowledging them.
    fn take(&mut self, msg: ServerMsg) {
        match msg {
            ServerMsg::Frame(frame) => {
                let seq = self.grid.apply(frame, &self.bitmaps).unwrap();
                // A server that's ending sends its last frames with its goodbye, and the bridge
                // may be gone by the time they're acknowledged.
                let ack = ClientMsg::Ack { seq };
                let _ = cellix_wire::write(&mut self.input, &ack, false)
                    .and_then(|_| self.input.flush());
            }
            ServerMsg::Bitmap(head) => self.bitmaps.take(head).unwrap(),
            ServerMsg::ForgetBitmaps(ids) => self.bitmaps.forget(&ids),
            other => self.heard.push(other),
        }
    }

    fn text(&self) -> String {
        self.grid.grid().text()
    }

    /// Takes what the window is sent within `left`, if anything is.
    fn receive_quietly(&mut self, left: Duration) {
        if let Ok(msg) = self.said.recv_timeout(left) {
            self.take(msg);
        }
    }

    /// Takes the next message, or says why none came within `left`: whether the bridge ended
    /// and what it said, what was heard, and the screen.
    fn receive(&mut self, left: Duration) -> Result<(), String> {
        match self.said.recv_timeout(left) {
            Ok(msg) => {
                self.take(msg);
                Ok(())
            }
            Err(e) => {
                let status = self.child.try_wait();
                // What the bridge said when it ended, which says why.
                let mut said = String::new();
                if matches!(status, Ok(Some(_)))
                    && let Some(mut stderr) = self.child.stderr.take()
                {
                    let _ = stderr.read_to_string(&mut said);
                }
                Err(format!(
                    "bridge {e}, status {status:?}, said {said:?}, {}",
                    self.seen()
                ))
            }
        }
    }

    /// What was heard besides frames, and the screen, line by line.
    fn seen(&self) -> String {
        format!("heard {:?}, screen:\n{}", self.heard, self.text())
    }

    /// Waits for the screen to show `words`.
    #[track_caller]
    fn wait_for(&mut self, words: &str) {
        self.wait_for_or(words, &mut String::new);
    }

    /// `wait_for`, and if the words never come, what `also` says then besides.
    #[track_caller]
    fn wait_for_or(&mut self, words: &str, also: &mut dyn FnMut() -> String) {
        let start = Instant::now();
        while !self.text().contains(words) {
            if let Err(why) = self.receive_within(start) {
                panic!(
                    "never showed {words:?} in {:?}: {why}\n{}",
                    start.elapsed(),
                    also()
                );
            }
        }
    }

    /// `receive`, with what's left of `WAIT` from `start`.
    fn receive_within(&mut self, start: Instant) -> Result<(), String> {
        let left = (start + WAIT).saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(format!("out of time, {}", self.seen()));
        }
        self.receive(left)
    }

    /// Waits for the screen to stop showing `words`.
    #[track_caller]
    fn wait_gone(&mut self, words: &str) {
        let start = Instant::now();
        while self.text().contains(words) {
            if let Err(why) = self.receive_within(start) {
                panic!("still showed {words:?} after {:?}: {why}", start.elapsed());
            }
        }
    }

    /// Waits for a message other than a frame that `matches`.
    #[track_caller]
    fn wait_heard(&mut self, matches: impl Fn(&ServerMsg) -> bool) -> ServerMsg {
        let start = Instant::now();
        loop {
            if let Some(at) = self.heard.iter().position(&matches) {
                return self.heard.remove(at);
            }
            if let Err(why) = self.receive_within(start) {
                panic!("never heard it in {:?}: {why}", start.elapsed());
            }
        }
    }

    /// Lets go, as a closed Desktop tab does, and gives the bridge's exit code.
    fn detach(mut self) -> i32 {
        drop(std::mem::replace(
            &mut self.input,
            Box::new(std::io::sink()),
        ));
        wait_exit(&mut self.child)
    }
}

fn next(reader: &mut impl Read) -> std::io::Result<ServerMsg> {
    loop {
        let incoming = cellix_wire::read(reader)?;
        let cellix_wire::Incoming::Msg(payload) = incoming else {
            continue;
        };
        let mut msg: ServerMsg = cellix_wire::decode(&payload).unwrap_or(ServerMsg::Unknown);
        if let ServerMsg::Bitmap(head) = &mut msg {
            let cellix_wire::Incoming::Bytes(bytes) = cellix_wire::read(reader)? else {
                return Err(std::io::Error::other("missing bitmap data"));
            };
            head.bytes = std::sync::Arc::new(bytes);
        }
        return Ok(msg);
    }
}

fn wait_exit(child: &mut Child) -> i32 {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status.code().unwrap_or(-1);
        }
        assert!(Instant::now() < deadline, "never ended");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Opens the project's file with the keyboard in it, and types `text` at its start.
fn type_into_notes(client: &mut Client, place: &Place, text: &str) {
    let path = place.root.join("notes.txt").display().to_string();
    client.send(&ClientMsg::Command(WireCommand::OpenFile(path)));
    client.wait_for("one");
    for c in text.chars() {
        client.key(c);
    }
    client.wait_for(&format!("{text}one"));
}

#[track_caller]
fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The bridge relays a whole session both ways: a hello answered with the server's welcome,
/// frames that make the client's grid the server's, keys that come back typed, and a clean
/// exit once the client goes. With `--armor` the same goes as lines of base64.
#[test]
fn the_bridge_relays_a_whole_session_over_stdio() {
    let place = Place::new();
    let mut client = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    let welcome = client.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    let ServerMsg::Welcome(welcome) = welcome else {
        unreachable!()
    };
    assert_eq!(welcome.runtime.len(), 32);
    assert_eq!(Path::new(&welcome.folder), place.root);
    let list = place.cellix().arg("--desktop-sessions").output().unwrap();
    assert!(list.status.success(), "{list:?}");
    let sessions: Vec<(PathBuf, String)> = serde_json::from_slice(&list.stdout).unwrap();
    assert_eq!(sessions, [(place.root.clone(), welcome.runtime.clone())]);
    type_into_notes(&mut client, &place, "ab");
    assert_eq!(client.detach(), 0, "detached");

    // Armored, as on a Vitrine console, to the same server by its identity.
    let mut again = Client::attach(
        &place,
        &["--armor", "--runtime", &welcome.runtime],
        &[],
        cellix_wire::MAJOR,
    );
    again.wait_heard(|m| matches!(m, ServerMsg::Welcome(w) if w.runtime == welcome.runtime));
    again.wait_for("abone");
    again.key('c');
    again.wait_for("abcone");
    assert_eq!(again.detach(), 0);

    // Another identity, or one whose server is gone, is never this server or a replacement.
    let mut other = Client::attach(
        &place,
        &["--runtime", &"f".repeat(32)],
        &[],
        cellix_wire::MAJOR,
    );
    let refused = other.wait_heard(|m| matches!(m, ServerMsg::Refused(_)));
    assert!(
        matches!(refused, ServerMsg::Refused(r) if r.reason == cellix_wire::RefuseReason::WrongRuntime)
    );
    assert_eq!(other.detach(), 78, "that identity is gone");
}

/// A greeting pinned to an identity cannot launch a fresh workspace, even
/// when the runtime was specified only in the wire greeting.
#[test]
fn the_bridge_never_starts_a_server_for_a_missing_identity() {
    let place = Place::new();
    let mut child = place
        .cellix()
        .args(["attach", "--stdio"])
        .arg(&place.root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let ClientMsg::Hello(mut asked) = hello((86, 27), cellix_wire::MAJOR) else {
        unreachable!()
    };
    asked.runtime = Some("1".repeat(32));
    let mut input = child.stdin.take().unwrap();
    cellix_wire::write(&mut input, &ClientMsg::Hello(asked), false).unwrap();
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(78));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("mismatch"));
    assert!(!place.socket().exists());

    let gone = place
        .cellix()
        .args(["attach", "--stdio"])
        .arg(place.root.join("missing"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(gone.status.code(), Some(78));
    assert!(gone.stdout.is_empty());
    assert!(String::from_utf8_lossy(&gone.stderr).contains("missing"));
    let help = place.cellix().arg("--help").output().unwrap();
    let text = String::from_utf8_lossy(&help.stdout);
    assert!(
        text.contains("attach --stdio") && text.contains("--desktop-attach "),
        "{text}"
    );
}

/// A server with no client attached and nothing running ends by itself, keeping the
/// workspace's unsaved edits for the next.
#[test]
fn pty_a_server_with_no_client_and_nothing_running_ends() {
    let place = Place::new();
    let mut client = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    type_into_notes(&mut client, &place, "zz");
    let socket = place.socket();
    assert!(socket.exists(), "{}", socket.display());
    assert_eq!(client.detach(), 0);
    wait_until("the server never ended", || !socket.exists());
    let kept = std::fs::read_to_string(place.state()).unwrap();
    assert!(kept.contains("zzone"), "{kept}");
    // And the next finds them.
    let mut again = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    let path = place.root.join("notes.txt").display().to_string();
    again.send(&ClientMsg::Command(WireCommand::OpenFile(path)));
    again.wait_for("zzone");
    again.send(&ClientMsg::Shutdown {
        keep_sessions: true,
        end_unheld: false,
        expect: None,
    });
    again.wait_heard(|m| matches!(m, ServerMsg::Bye { .. }));
    assert_eq!(again.detach(), 0);
}

/// A server of another major refuses a client, which says the server's version and exits
/// 75; asked to step down, it writes the workspace's state and goes, and the server started
/// next has the unsaved edits.
#[test]
fn pty_an_outdated_server_is_restarted_without_losing_edits() {
    let place = Place::new();
    // A server that claims an older major, and a client of its own major.
    let old = [("CELLIX_WIRE_MAJOR_FOR_TEST", "0")];
    let mut first = Client::attach(&place, &[], &old, 0);
    type_into_notes(&mut first, &place, "kept");
    let ServerMsg::Welcome(old) = first.wait_heard(|m| matches!(m, ServerMsg::Welcome(_))) else {
        unreachable!()
    };
    assert_eq!(old.major, 0);

    // This one's major is newer: refused, and it asks the old one to step down.
    let mut newer = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    let refused = newer.wait_heard(|m| matches!(m, ServerMsg::Refused(_)));
    let ServerMsg::Refused(refused) = refused else {
        unreachable!()
    };
    assert_eq!(refused.major, 0);
    newer.send(&ClientMsg::Shutdown {
        keep_sessions: true,
        end_unheld: false,
        expect: None,
    });
    first.wait_heard(|m| {
        matches!(
            m,
            ServerMsg::Bye {
                reason: cellix_wire::ByeReason::Upgrading
            }
        )
    });
    let mut stderr = newer.child.stderr.take().unwrap();
    assert_eq!(newer.detach(), 75, "refused for its version");
    let mut said = String::new();
    stderr.read_to_string(&mut said).unwrap();
    assert!(said.contains("cellix: server "), "{said}");
    assert!(said.contains(" major 0"), "{said}");
    assert_eq!(first.detach(), 0);
    wait_until("the old server never let go", || !place.socket().exists());

    // A new server, of this major, reads the state the old one wrote.
    let mut next = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    let path = place.root.join("notes.txt").display().to_string();
    next.send(&ClientMsg::Command(WireCommand::OpenFile(path)));
    next.wait_for("keptone");
    next.wait_heard(|m| matches!(m, ServerMsg::Welcome(w) if w.runtime != old.runtime && w.major == cellix_wire::MAJOR));
    assert_eq!(
        std::fs::read_to_string(place.root.join("notes.txt")).unwrap(),
        "one\n"
    );
    assert_eq!(next.detach(), 0);
}

/// A client that goes and comes back finds the workspace as it left it: the same unsaved
/// text, and the agent it left running still running, with nothing asked.
#[test]
fn pty_detach_and_attach_keeps_unsaved_edits_and_the_agent_running() {
    let place = Place::new();
    let mut client = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    type_into_notes(&mut client, &place, "mine");
    // An agent of the folder's team, held by a host of its own, as `cellix agent run` starts.
    let starting = place
        .cellix()
        .args([
            "agent",
            "run",
            "--name",
            "helper",
            "sh",
            "-c",
            r#"echo "helper-ready-$$"
while IFS= read -r line; do echo "answered-$$-$line"; done"#,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A non-interactive CLI asks before starting an agent. Give permission for this run.
    client.wait_for("[Allow]");
    std::thread::sleep(READ);
    let (x, y) = client
        .text()
        .lines()
        .enumerate()
        .find_map(|(y, row)| {
            let (before, _) = row.split_once("[Allow]")?;
            Some((before.chars().count() as f32 + 3.5, y as f32 + 0.5))
        })
        .unwrap();
    for kind in [cellix_wire::MouseKind::Left, cellix_wire::MouseKind::Up] {
        client.send(&ClientMsg::Input(Input::Mouse {
            steps: 1,
            kind,
            x,
            y,
            mods: Mods::default(),
        }));
    }
    let started = starting.wait_with_output().unwrap();
    assert!(started.status.success(), "{started:?}");
    let read = || {
        place
            .cellix()
            .args(["agent", "read", "helper"])
            .output()
            .unwrap()
    };
    wait_until("the helper never started", || {
        String::from_utf8_lossy(&read().stdout).contains("helper-ready")
    });
    let before = String::from_utf8(read().stdout).unwrap();
    let pid: u32 = before
        .split_once("helper-ready-")
        .unwrap()
        .1
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let runtime = client
        .heard
        .iter()
        .find_map(|m| match m {
            ServerMsg::Welcome(w) => Some(w.runtime.clone()),
            _ => None,
        })
        .unwrap();
    client.child.kill().unwrap();
    client.child.wait().unwrap();
    drop(client);
    // Past the idle timeout a server without a running session would have gone.
    std::thread::sleep(Duration::from_secs(3));
    // Gone and back, to the same server.
    let mut again = Client::attach(&place, &["--runtime", &runtime], &[], cellix_wire::MAJOR);
    again.wait_heard(|m| matches!(m, ServerMsg::Welcome(w) if w.runtime == runtime));
    again.wait_for("mineone");
    again.wait_heard(|m| match m {
        ServerMsg::Summary(summary) => !summary.asking,
        _ => false,
    });
    let listed = place.cellix().args(["agent", "ls"]).output().unwrap();
    assert!(listed.status.success(), "{listed:?}");
    let listed = String::from_utf8_lossy(&listed.stdout).into_owned();
    assert!(listed.contains("helper"), "the agent runs on: {listed}");
    // A replay of the host's old output cannot answer a new message.
    let sent = place
        .cellix()
        .args(["agent", "send", "helper", "ping"])
        .output()
        .unwrap();
    assert!(sent.status.success(), "{sent:?}");
    let expected = format!("answered-{pid}-ping");
    wait_until("the original agent never answered", || {
        String::from_utf8_lossy(&read().stdout).contains(&expected)
    });
    // Stopped as a person stops it, by what it was listed as: a stop that names nothing is
    // refused (Codex's third look at #107, 8).
    let folder = place.root.display().to_string();
    let stopped = server(&place, &["stop", &folder, "--yes"]);
    assert!(stopped.status.success(), "{stopped:?}");
    again.wait_heard(|m| matches!(m, ServerMsg::Bye { .. }));
    assert_eq!(again.detach(), 0);
}

/// A legacy passive window can still discover the workspace. An old editing
/// window cannot take it over. Check that the view greeting and the first frame
/// can arrive together in the same socket write.
#[test]
fn the_folder_socket_hands_a_view_the_same_workspace_a_passive_window_finds() {
    use std::io::BufRead;
    use std::os::unix::net::UnixStream;
    for name in ["serve", "serve", "workspace-broker"] {
        let place = Place::new();
        std::fs::write(place.root.join("notes.txt"), "message from the route\n").unwrap();
        let mut command = place.cellix();
        let launch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap();
        let start = Instant::now();
        let mut child = command
            .env("CELLIX_LAUNCH_NS_FOR_TEST", launch.as_nanos().to_string())
            .arg(name)
            .arg(&place.root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let spawned = start.elapsed();
        // The socket's file is there from bind, a moment before the server listens on it: a
        // connect in that moment is refused, so it's tried again until the wait runs out.
        let open = || {
            let deadline = Instant::now() + WAIT;
            let stream = loop {
                match UnixStream::connect(place.socket()) {
                    Ok(stream) => break stream,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::ConnectionRefused
                            && Instant::now() < deadline =>
                    {
                        std::thread::sleep(Duration::from_millis(5))
                    }
                    Err(error) => panic!("connect: {error}"),
                }
            };
            stream.set_read_timeout(Some(WAIT)).unwrap();
            stream
        };
        let deadline = Instant::now() + WAIT;
        while !place.socket().exists() {
            assert!(
                child.try_wait().unwrap().is_none(),
                "{name} exited before binding"
            );
            assert!(Instant::now() < deadline, "the route didn't start");
            std::thread::sleep(Duration::from_millis(2));
        }
        let bound = start.elapsed();
        let mut client = open();
        let mut greeting = format!("{}\n", cellix_wire::GREETING).into_bytes();
        cellix_wire::write(&mut greeting, &hello((92, 29), cellix_wire::MAJOR), false).unwrap();
        client.write_all(&greeting).unwrap();
        let ServerMsg::Welcome(welcome) = next(&mut client).unwrap() else {
            panic!("welcome")
        };
        eprintln!(
            "{name} to spawn {spawned:?}, to bind {bound:?}, to welcome {:?}",
            start.elapsed()
        );
        assert_eq!(Path::new(&welcome.folder), place.root);
        assert!(matches!(next(&mut client).unwrap(), ServerMsg::Display(_)));
        let mut mirror = cellix_wire::grid::Mirror::new();
        let mut pictures = cellix_wire::ledger::Held::new();
        let mut opened = false;
        loop {
            match next(&mut client).unwrap() {
                ServerMsg::Bitmap(head) => pictures.take(head).unwrap(),
                ServerMsg::ForgetBitmaps(ids) => pictures.forget(&ids),
                ServerMsg::Frame(frame) => {
                    assert_eq!(frame.size, (92, 29));
                    let seq = mirror.apply(frame, &pictures).unwrap();
                    cellix_wire::write(&mut client, &ClientMsg::Ack { seq }, false).unwrap();
                    if !opened {
                        let cli = place.cellix().args(["open", "notes.txt"]).output().unwrap();
                        assert!(cli.status.success(), "{cli:?}");
                        opened = true;
                    } else if mirror.grid().text().contains("message from the route") {
                        break;
                    }
                }
                _ => {}
            }
        }
        for passive in [true, false] {
            let mut probe = open();
            let ask = serde_json::json!({"protocol":1, "version":"0.37.0", "passive":passive});
            writeln!(probe, "attach {ask}").unwrap();
            let mut line = String::new();
            BufReader::new(probe).read_line(&mut line).unwrap();
            let answer: serde_json::Value = serde_json::from_str(&line).unwrap();
            assert_eq!(answer["attached"], passive);
            if passive {
                assert_eq!(answer["runtime"], welcome.runtime);
                assert_eq!(answer["protocol"], 1);
            } else {
                assert_eq!(answer["protocol"], cellix_agent::route::PROTOCOL);
            }
        }
        cellix_wire::write(
            &mut client,
            &ClientMsg::Shutdown {
                keep_sessions: true,
                end_unheld: false,
                expect: None,
            },
            false,
        )
        .unwrap();
        loop {
            if let ServerMsg::Bye { reason } = next(&mut client).unwrap() {
                assert_eq!(reason, cellix_wire::ByeReason::Upgrading);
                break;
            }
        }
        assert_eq!(wait_exit(&mut child), 0);
        assert!(!place.socket().exists());
    }
}

/// A listener that gives no view response might already have been replaced
/// by the time the client looks again. Only retire an identified older broker.
#[test]
fn a_failed_view_handshake_alone_never_identifies_an_old_broker() {
    use std::io::BufRead;
    use std::os::unix::net::{UnixListener, UnixStream};
    let place = Place::new();
    let path = place.tmp.join("probe.sock");
    let listener = UnixListener::bind(&path).unwrap();
    for (reply, old) in [
        ("unrelated", false),
        (r#"{"attached":true,"protocol":2}"#, false),
        (r#"{"attached":false,"protocol":1}"#, true),
    ] {
        let client = UnixStream::connect(&path).unwrap();
        let (mut socket, _) = listener.accept().unwrap();
        let answer = std::thread::spawn(move || {
            let mut line = String::new();
            BufReader::new(&socket).read_line(&mut line).unwrap();
            assert!(line.starts_with("attach "));
            writeln!(socket, "{reply}").unwrap();
        });
        let pid = cellix_agent::route::legacy_broker_pid(&client);
        drop(client);
        answer.join().unwrap();
        assert_eq!(pid, old.then_some(std::process::id() as i32));
    }
}

/// What a running bridge says on stderr, read as it comes.
fn stderr_of(client: &mut Client) -> std::sync::Arc<std::sync::Mutex<Vec<u8>>> {
    let kept = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let into = kept.clone();
    let mut stderr = client.child.stderr.take().unwrap();
    std::thread::spawn(move || {
        let mut buf = [0; 512];
        while let Ok(n) = stderr.read(&mut buf) {
            if n == 0 {
                break;
            }
            into.lock().unwrap().extend_from_slice(&buf[..n]);
        }
    });
    kept
}

const STARTING: &str = "\x1b]777;cellix;1;starting\x1b\\";

/// A server that takes longer to start than a client once waited (5 s), as a first start after
/// an update or one on a busy machine does, is waited for while it runs. Desktop is told it's
/// starting after a moment, and the workspace comes (#116).
#[test]
fn a_server_slow_to_start_is_waited_for_and_said_to_be_starting() {
    let place = Place::new();
    let began = Instant::now();
    let mut client = Client::attach(
        &place,
        &[],
        &[("CELLIX_SERVE_DELAY_FOR_TEST", "7000")],
        cellix_wire::MAJOR,
    );
    let said = stderr_of(&mut client);
    client.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    assert!(
        began.elapsed() >= Duration::from_secs(7),
        "the start was slowed"
    );
    let said = String::from_utf8_lossy(&said.lock().unwrap()).to_string();
    assert!(
        said.contains(STARTING),
        "the bridge said it's starting: {said:?}"
    );
    client.wait_for("notes.txt");
    assert_eq!(client.detach(), 0);
}

/// A server that ends as it starts fails the client at once, saying so, rather than after a
/// wait: the bridge gives up in moments, with the reason Desktop shows.
#[test]
fn a_server_that_ends_as_it_starts_fails_the_client_at_once() {
    let place = Place::new();
    let began = Instant::now();
    let mut client = Client::attach(
        &place,
        &[],
        &[("CELLIX_SERVE_FAIL_FOR_TEST", "1")],
        cellix_wire::MAJOR,
    );
    let said = stderr_of(&mut client);
    let code = wait_exit(&mut client.child);
    let took = began.elapsed();
    let said = String::from_utf8_lossy(&said.lock().unwrap()).to_string();
    assert_eq!(code, 1, "{said}");
    // Well short of the minute a server that runs is given, on however busy a machine.
    assert!(
        took < Duration::from_secs(20),
        "failed in {took:?}, not at once: {said}"
    );
    assert!(said.contains("ended as it started"), "{said}");
}

/// Starts an agent stand-in named `name` in the folder's side pane, as `cellix agent run`
/// does, allowing it in `client`'s window as a person does, and gives its process.
#[track_caller]
fn start_helper(client: &mut Client, place: &Place, name: &str) -> u32 {
    start_program(
        client,
        place,
        name,
        r#"echo "helper-ready-$$"
while IFS= read -r line; do echo "answered-$$-$line"; done"#,
    )
}

/// `start_helper`, running `script` in sh, which says `helper-ready-$$` first.
#[track_caller]
fn start_program(client: &mut Client, place: &Place, name: &str, script: &str) -> u32 {
    // Asked before the workspace has drawn for this window, the request finds no window to ask
    // in: wait for it first. One allowed before is gone first, or its button is pressed again.
    client.wait_for("notes.txt");
    client.wait_gone("[Allow]");
    let starting = place
        .cellix()
        .args(["agent", "run", "--name", name, "sh", "-c", script])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Never shown: whether `agent run` was still asking then, or had ended, and what it said.
    let mut starting = starting;
    client.wait_for_or("[Allow]", &mut || match starting.try_wait() {
        Ok(None) => "agent run still ran, asking".to_string(),
        ended => {
            let mut said = String::new();
            if let Some(mut stderr) = starting.stderr.take() {
                let _ = stderr.read_to_string(&mut said);
            }
            format!("agent run ended: {ended:?}, said {said:?}")
        }
    });
    std::thread::sleep(READ);
    let (x, y) = client
        .text()
        .lines()
        .enumerate()
        .find_map(|(y, row)| {
            let (before, _) = row.split_once("[Allow]")?;
            Some((before.chars().count() as f32 + 3.5, y as f32 + 0.5))
        })
        .unwrap();
    for kind in [cellix_wire::MouseKind::Left, cellix_wire::MouseKind::Up] {
        client.send(&ClientMsg::Input(Input::Mouse {
            steps: 1,
            kind,
            x,
            y,
            mods: Mods::default(),
        }));
    }
    let started = starting.wait_with_output().unwrap();
    assert!(started.status.success(), "{started:?}");
    let read = || {
        let out = place
            .cellix()
            .args(["agent", "read", name])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).to_string()
    };
    wait_until("the helper never started", || {
        read().contains("helper-ready")
    });
    read()
        .split_once("helper-ready-")
        .unwrap()
        .1
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

/// Whether process `pid` still runs: there, and not a zombie. One ended is a zombie until its
/// parent takes its status, launchd for a server, which on a busy machine can be a moment after
/// restart has seen it end, as Cellix sees one: `kill(pid, 0)` alone counted it alive, which
/// made `server_restart_ends_a_stopped_server_whose_backlog_is_full` fail now and then.
fn alive(pid: u32) -> bool {
    // SAFETY: kill with signal 0 only asks whether the process is there.
    if unsafe { libc::kill(pid as i32, 0) } != 0 {
        return false;
    }
    let Ok(out) = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
    else {
        return true;
    };
    let stat = String::from_utf8_lossy(&out.stdout);
    let stat = stat.trim();
    !stat.is_empty() && !stat.starts_with('Z')
}

/// `cellix server ls --json`, as a script reads it.
fn server_ls(place: &Place) -> Vec<serde_json::Value> {
    let out = place
        .cellix()
        .args(["server", "ls", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}

/// The pid of the place's one server. A busy one that doesn't answer in `ls`'s 2 s is listed
/// without its facts, or named on standard error alone: asked again, as a person would.
fn server_pid(place: &Place) -> u64 {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let out = server(place, &["ls", "--json"]);
        assert!(out.status.success(), "{out:?}");
        let listed: Vec<serde_json::Value> = serde_json::from_slice(&out.stdout).unwrap();
        if let Some(pid) = listed.first().and_then(|s| s["pid"].as_u64()) {
            return pid;
        }
        assert!(
            Instant::now() < deadline,
            "the server never answered: {out:?}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Stops the place's server and what it runs, as the person does: Cellix ends nothing by
/// itself, so an agent a test started runs on after it otherwise.
fn stop_server(place: &Place, helper: u32) {
    let folder = dunce::canonicalize(&place.root).unwrap();
    let stopped = server(place, &["stop", &folder.display().to_string(), "--yes"]);
    assert!(stopped.status.success(), "{stopped:?}");
    wait_until("the agent outlived its server's stop", || !alive(helper));
}

fn server(place: &Place, args: &[&str]) -> std::process::Output {
    place
        .cellix()
        .arg("server")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// A folder whose name begins with two dashes, after `--`, is a folder: Desktop names a far
/// folder the way its bookmark spells it, and one called `--all` restarted every server on the
/// machine, one called `--force` the server where the command ran, with no question (Codex's
/// restart review, 1). The server running for the workspace itself is left alone.
#[test]
fn a_folder_named_like_a_flag_after_two_dashes_is_only_a_folder() {
    let place = Place::new();
    let mut client = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    client.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    let pid = server_pid(&place) as u32;
    for name in ["--all", "--force"] {
        std::fs::create_dir(place.root.join(name)).unwrap();
        let ran = server(&place, &["restart", "--", name]);
        let said = String::from_utf8_lossy(&ran.stderr);
        assert_eq!(ran.status.code(), Some(3), "{name}: {said}");
        assert!(said.contains(name), "{name}: {said}");
        let ran = server(&place, &["stop", "--yes", "--", name]);
        assert_eq!(ran.status.code(), Some(3), "{name}: {ran:?}");
    }
    assert!(alive(pid), "the workspace's own server was ended");
    assert_eq!(server_ls(&place)[0]["pid"].as_u64(), Some(u64::from(pid)));
    let _ = client.detach();
    let folder = dunce::canonicalize(&place.root).unwrap();
    let stopped = server(
        &place,
        &["stop", "--yes", "--", &folder.display().to_string()],
    );
    assert!(stopped.status.success(), "{stopped:?}");
    wait_until("the stop left the server running", || !alive(pid));
}

/// A restart told which server it's for (`--runtime=`, as Desktop names the one it reached)
/// leaves another alone: a bookmark's link repointed since named a healthy workspace that
/// Desktop never reached (Codex's restart review, 2).
#[test]
fn a_restart_for_another_server_leaves_this_one_alone() {
    let place = Place::new();
    let mut client = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    client.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    let pid = server_pid(&place) as u32;
    let folder = dunce::canonicalize(&place.root).unwrap();
    let folder = folder.display().to_string();
    let ran = server(&place, &["restart", "--runtime=another", "--", &folder]);
    let said = String::from_utf8_lossy(&ran.stderr);
    assert_eq!(ran.status.code(), Some(1), "{said}");
    assert!(said.contains("left alone"), "{said}");
    assert!(alive(pid), "the server was ended");
    assert_eq!(server_ls(&place)[0]["pid"].as_u64(), Some(u64::from(pid)));
    let _ = client.detach();
    let stopped = server(&place, &["stop", "--yes", "--", &folder]);
    assert!(stopped.status.success(), "{stopped:?}");
    wait_until("the stop left the server running", || !alive(pid));
}

/// `cellix server ls` lists the folder's server with its version, process, windows, agent and
/// memory, and `cellix server restart` starts it again from the installed Cellix (#116): the
/// unsaved edit is there after, the agent is the same process, and the server a new one.
#[test]
fn server_restart_keeps_unsaved_edits_and_the_agent_running() {
    let place = Place::new();
    let folder = dunce::canonicalize(&place.root).unwrap();
    let mut client = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    type_into_notes(&mut client, &place, "kept");
    let helper = start_helper(&mut client, &place, "helper");
    let listed = server_ls(&place);
    assert_eq!(listed.len(), 1, "{listed:?}");
    let first = &listed[0];
    assert_eq!(first["folder"], folder.display().to_string(), "{first}");
    assert_eq!(first["version"], env!("CARGO_PKG_VERSION"), "{first}");
    assert_eq!(first["running"], serde_json::json!(["helper"]), "{first}");
    assert!(first["windows"].as_u64().unwrap() >= 1, "{first}");
    assert!(first["memory_kb"].as_u64().unwrap() > 0, "{first}");
    let before = first["pid"].as_u64().unwrap();
    let table = server(&place, &["ls"]);
    let table = String::from_utf8_lossy(&table.stdout).to_string();
    assert!(
        table.contains("FOLDER") && table.contains("helper"),
        "{table}"
    );

    let restarted = server(&place, &["restart", &folder.display().to_string()]);
    let said = String::from_utf8_lossy(&restarted.stdout).to_string();
    assert!(restarted.status.success(), "{restarted:?}");
    assert!(said.contains("Restarted"), "{said}");
    client.wait_heard(|m| {
        matches!(
            m,
            ServerMsg::Bye {
                reason: cellix_wire::ByeReason::Upgrading
            }
        )
    });
    assert_eq!(client.detach(), 0);
    // A window comes back to the new server, and finds the edit it left.
    let mut again = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    let path = place.root.join("notes.txt").display().to_string();
    again.send(&ClientMsg::Command(WireCommand::OpenFile(path)));
    again.wait_for("keptone");
    let after = server_ls(&place);
    assert_ne!(after[0]["pid"].as_u64().unwrap(), before, "a new server");
    assert_eq!(after[0]["running"], serde_json::json!(["helper"]));
    assert!(alive(helper), "the agent ran on through the restart");
    assert_eq!(again.detach(), 0);
    stop_server(&place, helper);
}

/// A server whose workspace folder is removed ends by itself, though a window is still
/// attached: tests' servers outlived their folders for hours, each looking at git in a folder
/// that wasn't there.
#[test]
fn a_server_ends_when_its_folder_is_gone() {
    let place = Place::new();
    let mut client = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    client.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    let pid = server_pid(&place) as u32;
    std::fs::remove_dir_all(&place.root).unwrap();
    client.wait_heard(|m| {
        matches!(
            m,
            ServerMsg::Bye {
                reason: cellix_wire::ByeReason::Shutdown
            }
        )
    });
    wait_until("the server outlived its folder", || !alive(pid));
    let _ = client.detach();
}

/// Once its folder is moved away, a server ends nothing it holds, an agent idle or at work
/// (batch 5 review), with no window attached. It stays while they run and says so. With the
/// folder back, the person stops it and them.
#[test]
fn a_gone_folder_ends_nothing_and_its_server_stays_while_it_holds_sessions() {
    let place = Place::new();
    let mut client = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    client.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    // Each says how it is as an agent's hooks would (OSC 7501).
    let idle = start_program(
        &mut client,
        &place,
        "idle",
        r#"echo "helper-ready-$$"; printf '\033]7501;state=done\007'; while read -r l; do :; done"#,
    );
    let busy = start_program(
        &mut client,
        &place,
        "busy",
        r#"echo "helper-ready-$$"; printf '\033]7501;state=working\007'; while read -r l; do :; done"#,
    );
    wait_until("the agents never said how they are", || {
        agent_state(&place, "idle") == "done" && agent_state(&place, "busy") == "working"
    });
    let pid = server_pid(&place) as u32;
    let folder = dunce::canonicalize(&place.root).unwrap();
    let _ = client.detach();
    let moved = place.root.with_file_name("moved");
    std::fs::rename(&place.root, &moved).unwrap();
    let log: Vec<_> = std::fs::read_dir(place.cache().join("cellix/sessions"))
        .unwrap()
        .flatten()
        .map(|folder| folder.path().join("server.log"))
        .collect();
    wait_until("it never said what it stays for", || {
        log.iter().any(|path| {
            std::fs::read_to_string(path)
                .is_ok_and(|said| said.contains("the server stays while these run: idle, busy"))
        })
    });
    assert!(alive(idle), "the idle agent was ended");
    assert!(alive(busy), "the working agent was ended");
    assert!(alive(pid), "the server ended while it held agents");
    std::fs::rename(&moved, &place.root).unwrap();
    let stopped = server(&place, &["stop", &folder.display().to_string(), "--yes"]);
    assert!(stopped.status.success(), "{stopped:?}");
    wait_until("the stop left something running", || {
        !alive(idle) && !alive(busy) && !alive(pid)
    });
}

/// A look at the workspace's socket that fails says nothing about whether another took it: one
/// error reading it (here, its folder shut for a moment) once counted as a replacement, and the
/// server stepped down, ending what it ran itself (Codex's noend review, 5).
#[test]
fn a_failed_look_at_its_socket_leaves_the_server_running() {
    let place = Place::new();
    let mut client = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    client.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    let pid = server_pid(&place) as u32;
    // SAFETY: getuid has no preconditions.
    let sockets = place
        .tmp
        .join(format!("cellix-{}", unsafe { libc::getuid() }));
    let mode = |bits: u32| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&sockets, std::fs::Permissions::from_mode(bits)).unwrap();
    };
    mode(0o000);
    // Four of the broker's looks.
    std::thread::sleep(Duration::from_millis(1000));
    mode(0o700);
    std::thread::sleep(Duration::from_millis(1000));
    assert!(
        alive(pid),
        "the server ended on a failed look at its socket"
    );
    let mut again = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    again.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    let _ = again.detach();
    let _ = client.detach();
    let folder = dunce::canonicalize(&place.root).unwrap();
    let stopped = server(&place, &["stop", &folder.display().to_string(), "--yes"]);
    assert!(stopped.status.success(), "{stopped:?}");
    wait_until("the stop left the server running", || !alive(pid));
}

/// What `cellix agent ls` says agent `name` is doing.
fn agent_state(place: &Place, name: &str) -> String {
    let out = place.cellix().args(["agent", "ls"]).output().unwrap();
    let listed: serde_json::Value =
        serde_json::from_slice(&out.stdout).unwrap_or(serde_json::Value::Null);
    fn find(value: &serde_json::Value, name: &str) -> Option<String> {
        match value {
            serde_json::Value::Object(map)
                if map.get("name").and_then(|n| n.as_str()) == Some(name) =>
            {
                map.get("state")
                    .and_then(|s| s.as_str())
                    .map(str::to_string)
            }
            serde_json::Value::Object(map) => map.values().find_map(|v| find(v, name)),
            serde_json::Value::Array(items) => items.iter().find_map(|v| find(v, name)),
            _ => None,
        }
    }
    find(&listed, name).unwrap_or_default()
}

/// The place's folder socket, where its server listens: under the place's own TMPDIR, which
/// isn't this test's.
fn socket_of(place: &Place) -> PathBuf {
    // SAFETY: getuid only reads this process's user.
    let folder = place
        .tmp
        .join(format!("cellix-{}", unsafe { libc::getuid() }));
    let sockets: Vec<PathBuf> = std::fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "sock")
                && p.file_stem().is_some_and(|s| s.len() == 16)
        })
        .collect();
    assert_eq!(sockets.len(), 1, "{sockets:?}");
    sockets[0].clone()
}

/// A server stopped with SIGSTOP, as hung as one can be: it holds its socket, and accepts,
/// reads and answers nothing. Ended when the test ends, even one that fails, as a stopped
/// server never sees its folder go; not once the test has seen it ended, so a number taken by
/// another process since is never signalled. The server isn't the test's child, and stopped
/// it can't be asked through its socket: it's kept with when it started and what it runs,
/// serving the test's own folder, and each signal goes only while it's still that one.
struct Stopped(Option<signal::Kept>);

impl Stopped {
    fn new(pid: u32, folder: &str) -> Self {
        let kept = signal::Kept::new(pid, folder);
        assert!(kept.signal(libc::SIGSTOP), "{kept:?} ended before its stop");
        Self(Some(kept))
    }

    fn ended(&mut self) {
        self.0 = None;
    }
}

impl Drop for Stopped {
    fn drop(&mut self) {
        if let Some(kept) = &self.0 {
            kept.signal(libc::SIGKILL);
        }
    }
}

/// A server that's truly hung, stopped with SIGSTOP while an agent runs in it, isn't asked:
/// its process is found from its socket, as the system says of a connection to it. Ended once
/// confirmed, the agent runs on in its host, and answers from the new server (#116).
#[test]
fn server_restart_ends_a_stopped_server_and_its_agent_answers_from_the_new_one() {
    let place = Place::new();
    let folder = dunce::canonicalize(&place.root).unwrap();
    let folder = folder.display().to_string();
    let mut client = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    let helper = start_helper(&mut client, &place, "helper");
    let pid = server_pid(&place) as u32;
    let mut stopped = Stopped::new(pid, &folder);

    let asked = server(&place, &["restart", &folder]);
    let said = String::from_utf8_lossy(&asked.stderr).to_string();
    assert_eq!(asked.status.code(), Some(5), "{asked:?}");
    assert!(
        said.contains(&format!("(process {pid}) doesn't answer"))
            && said.contains("helper keeps running"),
        "{said}"
    );
    assert!(alive(pid), "not ended unconfirmed");

    let restarted = server(&place, &["restart", "--force", &folder]);
    let said = String::from_utf8_lossy(&restarted.stdout).to_string();
    assert!(restarted.status.success(), "{restarted:?}");
    assert!(said.contains("helper kept running"), "{said}");
    assert!(!alive(pid), "the stopped server was ended");
    stopped.ended();
    assert!(alive(helper), "the agent ran on");

    let mut again = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    again.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    wait_until("the new server never listed the agent", || {
        server_ls(&place).first().is_some_and(|s| {
            s["pid"].as_u64() != Some(u64::from(pid))
                && s["running"] == serde_json::json!(["helper"])
        })
    });
    let sent = place
        .cellix()
        .args(["agent", "send", "helper", "ping"])
        .output()
        .unwrap();
    assert!(sent.status.success(), "{sent:?}");
    let expected = format!("answered-{helper}-ping");
    wait_until("the agent never answered from the new server", || {
        let read = place
            .cellix()
            .args(["agent", "read", "helper"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&read.stdout).contains(&expected)
    });
    assert_eq!(again.detach(), 0);
    drop(client);
    stop_server(&place, helper);
}

/// A hung server whose backlog is full, as when windows kept knocking: no connection can be
/// made to it, refused at once on macOS and waited on for good on Linux. Restart doesn't wait
/// on it: it finds the process holding the socket from outside, and ends it (#116).
#[test]
fn server_restart_ends_a_stopped_server_whose_backlog_is_full() {
    // Room for a backlog of Linux's 4096.
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: getrlimit and setrlimit read and write a local of their own type.
    unsafe {
        libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit);
        limit.rlim_cur = limit.rlim_max.min(16_384);
        libc::setrlimit(libc::RLIMIT_NOFILE, &limit);
    }
    let place = Place::new();
    let canonical = dunce::canonicalize(&place.root).unwrap();
    let folder = canonical.display().to_string();
    let client = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    wait_until("the server never listed", || !server_ls(&place).is_empty());
    let pid = server_pid(&place) as u32;
    let mut stopped = Stopped::new(pid, &folder);
    let socket = socket_of(&place);
    let mut knocks = Vec::new();
    let full = loop {
        match cellix_agent::route::connect_within(&socket, Duration::from_millis(500)) {
            Ok(stream) => knocks.push(stream),
            Err(e) => break e,
        }
        assert!(knocks.len() < 16_000, "the backlog never filled");
    };
    assert!(
        matches!(
            full.kind(),
            std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::TimedOut
        ),
        "{full} after {}",
        knocks.len()
    );

    let began = Instant::now();
    let restarted = server(&place, &["restart", "--force", &folder]);
    assert!(restarted.status.success(), "{restarted:?}");
    assert!(
        began.elapsed() < Duration::from_secs(60),
        "{:?}",
        began.elapsed()
    );
    assert!(!alive(pid), "the stopped server was ended");
    stopped.ended();
    drop(knocks);
    drop(client);
}

/// A server from before 0.39 doesn't say its facts, its process among them; restart finds its
/// process from its socket, asks it to step down, as such a server understands, and a window
/// then starts the new one (#116).
#[test]
fn server_restart_replaces_a_server_that_doesnt_say_its_process() {
    let place = Place::new();
    let canonical = dunce::canonicalize(&place.root).unwrap();
    let folder = canonical.display().to_string();
    let before = [("CELLIX_ROUTE_BEFORE_FACTS_FOR_TEST", "1")];
    let mut client = Client::attach(&place, &[], &before, cellix_wire::MAJOR);
    client.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    let listed = server_ls(&place);
    assert!(
        listed.first().is_none_or(|s| s["pid"].is_null()),
        "{listed:?}"
    );
    let pid = cellix_agent::route::socket_peer(&socket_of(&place), Duration::from_secs(2))
        .unwrap()
        .unwrap();
    let restarted = server(&place, &["restart", &folder]);
    assert!(restarted.status.success(), "{restarted:?}");
    client.wait_heard(|m| {
        matches!(
            m,
            ServerMsg::Bye {
                reason: cellix_wire::ByeReason::Upgrading
            }
        )
    });
    wait_until("the old server never went", || !alive(pid));
    assert_eq!(client.detach(), 0);
    let mut again = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    again.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    wait_until("the new server never said its process", || {
        server_ls(&place)
            .first()
            .and_then(|s| s["pid"].as_u64())
            .is_some_and(|p| p != u64::from(pid))
    });
    assert_eq!(again.detach(), 0);
}

/// `server stop` of a server that can't say what stopping it would end, as one no window has
/// opened yet, or one in a window's own process: never a dead end. Asked without `--yes` where
/// no one can answer, it says to add it; with `--yes`, the person's word, it stops it and what
/// runs in it (claude-1 on batch 13's Linux check).
#[test]
fn server_stop_of_a_server_that_cant_count_takes_the_persons_word() {
    let place = Place::new();
    let folder = dunce::canonicalize(&place.root).unwrap();
    let folder = folder.display().to_string();
    let before = [("CELLIX_ROUTE_BEFORE_FACTS_FOR_TEST", "1")];
    let mut client = Client::attach(&place, &[], &before, cellix_wire::MAJOR);
    client.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    client.send(&ClientMsg::Command(WireCommand::StartAgent("shell".into())));
    client.wait_for("Terminal");
    let asked = server(&place, &["stop", "--", &folder]);
    assert!(!asked.status.success(), "{asked:?}");
    let said = String::from_utf8_lossy(&asked.stderr);
    assert!(
        said.contains("--yes") && !said.contains("Restart it"),
        "{said}"
    );
    let stopped = server(&place, &["stop", "--yes", "--", &folder]);
    assert!(stopped.status.success(), "{stopped:?}");
    // What it ended, as the server counted it once told to.
    let said = String::from_utf8_lossy(&stopped.stdout);
    assert!(said.contains("ending Terminal"), "{said}");
    client.wait_heard(|m| matches!(m, ServerMsg::Bye { .. }));
    assert_eq!(client.detach(), 0);
}

/// A window of an older Cellix starts that Cellix's server again as it reconnects: with nothing
/// kept running, whichever got there first chose the version, and Desktop's offer of its newer
/// Cellix came straight back after its restart (#109 review). With `--start`, this Cellix's
/// server waits in line for the folder and takes it as the old one goes, and the older window,
/// starting its own again and again as a window reconnecting does, finds it taken.
#[test]
fn server_restart_start_takes_the_folder_before_an_older_window_starts_its_own() {
    takes_the_folder_before_an_older_window(None);
}

/// The same with a new server slower to start than the 5 s the restart once gave it, as a
/// debug one beside other work is: the old one was asked to go before it was in line, an
/// older window's server took the folder, and the restart said it was done (#109, verify57).
/// The old one is asked only once the new one is in line, and the restart says it's waiting.
#[test]
fn server_restart_start_waits_for_a_new_server_slow_to_start_and_says_so() {
    takes_the_folder_before_an_older_window(Some("7000"));
}

fn takes_the_folder_before_an_older_window(delay: Option<&str>) {
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let place = Place::new();
    let folder = dunce::canonicalize(&place.root).unwrap();
    let old = [("CELLIX_VERSION_FOR_TEST", "0.1.0")];
    let version =
        |client: &mut Client| match client.wait_heard(|m| matches!(m, ServerMsg::Welcome(_))) {
            ServerMsg::Welcome(welcome) => welcome.version,
            _ => unreachable!(),
        };
    let mut client = Client::attach(&place, &[], &old, cellix_wire::MAJOR);
    assert_eq!(version(&mut client), "0.1.0");
    // The older window: whenever nothing serves the folder, it starts its own Cellix's server.
    let template = place.cellix();
    let envs: Vec<_> = template
        .get_envs()
        .map(|(k, v)| (k.to_owned(), v.map(|v| v.to_owned())))
        .collect();
    let socket = place.socket();
    let done = Arc::new(AtomicBool::new(false));
    let racer = {
        let (done, root, folder) = (done.clone(), place.root.clone(), folder.clone());
        std::thread::spawn(move || {
            let mut started: Vec<Child> = Vec::new();
            while !done.load(Ordering::SeqCst) {
                if UnixStream::connect(&socket).is_err() {
                    let mut serve = Command::new(env!("CARGO_BIN_EXE_cellix"));
                    for (key, value) in &envs {
                        match value {
                            Some(value) => serve.env(key, value),
                            None => serve.env_remove(key),
                        };
                    }
                    serve
                        .current_dir(&root)
                        .envs(old)
                        .arg("serve")
                        .arg(&folder)
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null());
                    started.extend(serve.spawn().ok());
                }
                started.retain_mut(|child| child.try_wait().ok().flatten().is_none());
                std::thread::sleep(Duration::from_millis(10));
            }
            started
        })
    };
    let mut restart = place.cellix();
    restart
        .args(["server", "restart", "--start"])
        .arg(&folder)
        .stdin(Stdio::null());
    if let Some(ms) = delay {
        restart.env("CELLIX_SERVE_DELAY_FOR_TEST", ms);
    }
    let restarted = restart.output().unwrap();
    assert!(restarted.status.success(), "{restarted:?}");
    client.wait_heard(|m| {
        matches!(
            m,
            ServerMsg::Bye {
                reason: cellix_wire::ByeReason::Upgrading
            }
        )
    });
    assert_eq!(client.detach(), 0);
    wait_until("nothing served the folder after the restart", || {
        UnixStream::connect(place.socket()).is_ok()
    });
    let mut again = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    let now = version(&mut again);
    done.store(true, Ordering::SeqCst);
    let left = racer.join().unwrap();
    assert_eq!(now, env!("CARGO_PKG_VERSION"), "{restarted:?}");
    let said = String::from_utf8_lossy(&restarted.stderr);
    assert_eq!(
        said.contains(WAITING),
        delay.is_some(),
        "said it's waiting only for a slow start: {said:?}"
    );
    assert_eq!(again.detach(), 0);
    // With no window left, the server ends, and the older window's tries with it.
    wait_until("the server outlived its last window", || {
        UnixStream::connect(place.socket()).is_err()
    });
    for mut child in left {
        assert_eq!(wait_exit(&mut child), 0);
    }
}

/// What `cellix server restart --start` says while it waits for the new server.
const WAITING: &str = "cellix server: waiting for the new server for ";

/// The server's identity for its lifetime, as its welcome to `client` says it.
fn runtime(client: &mut Client) -> String {
    match client.wait_heard(|m| matches!(m, ServerMsg::Welcome(_))) {
        ServerMsg::Welcome(welcome) => welcome.runtime,
        _ => unreachable!(),
    }
}

/// A new server that ends as it starts never takes the folder: the old one isn't asked to go,
/// its window stays on it, and the restart fails, saying why. The old one was asked to go all
/// the same, and the folder was left to whichever window reconnected first (#109 review).
#[test]
fn a_restart_whose_new_server_ends_as_it_starts_leaves_the_old_one_and_says_why() {
    let place = Place::new();
    let folder = dunce::canonicalize(&place.root).unwrap();
    let mut client = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    let first = runtime(&mut client);
    let restarted = place
        .cellix()
        .args(["server", "restart", "--start"])
        .arg(&folder)
        .env("CELLIX_SERVE_FAIL_FOR_TEST", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&restarted.stderr);
    assert_eq!(restarted.status.code(), Some(1), "{restarted:?}");
    assert!(
        said.trim_end().ends_with(&format!(
            "cellix server: the server for {} was left running: the new one, started to take \
             its place, ended as it started",
            folder.display()
        )),
        "{said:?}"
    );
    // The old one still serves the folder, with its window on it.
    let mut again = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    assert_eq!(runtime(&mut again), first);
    assert!(!place.socket().with_extension("after").exists());
    assert_eq!(again.detach(), 0);
    assert_eq!(client.detach(), 0);
}

/// One that isn't in line for the folder within 30 s doesn't take it later either: it's
/// ended, the old one isn't asked to go, and the restart fails, saying why, as it said it was
/// waiting (#109 review).
#[test]
fn a_restart_whose_new_server_never_gets_in_line_ends_it_and_says_why() {
    let place = Place::new();
    let folder = dunce::canonicalize(&place.root).unwrap();
    let mut client = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    let first = runtime(&mut client);
    let began = Instant::now();
    let restarted = place
        .cellix()
        .args(["server", "restart", "--start"])
        .arg(&folder)
        .env("CELLIX_SERVE_DELAY_FOR_TEST", "45000")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&restarted.stderr);
    assert_eq!(restarted.status.code(), Some(1), "{restarted:?}");
    assert!(began.elapsed() >= Duration::from_secs(30), "{said:?}");
    assert!(said.contains(WAITING), "{said:?}");
    assert!(
        said.trim_end().ends_with(&format!(
            "cellix server: the server for {} was left running: the new one, started to take \
             its place, wasn't ready within 30 s",
            folder.display()
        )),
        "{said:?}"
    );
    let mut again = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    assert_eq!(runtime(&mut again), first);
    assert_eq!(again.detach(), 0);
    // What it started is ended, not left to take the folder once it's ready.
    let after = format!("serve --after {}", folder.display());
    wait_until("the new server was left running", || {
        let listed = Command::new("ps")
            .args(["-A", "-o", "command="])
            .output()
            .unwrap();
        !String::from_utf8_lossy(&listed.stdout)
            .lines()
            .any(|line| line.trim_end().ends_with(&after))
    });
    assert_eq!(client.detach(), 0);
}

/// A server `cellix server restart --start` left in line for the folder, as it is while the
/// old one stays for what can't move, ends when it's asked to, as at a logout or a Stop: one
/// that waited on through SIGTERM held them up for as long as it waited (#109 review).
#[test]
fn a_server_waiting_in_line_for_the_folder_ends_when_asked_to() {
    use std::os::unix::net::UnixStream;
    let place = Place::new();
    let folder = dunce::canonicalize(&place.root).unwrap();
    let mut client = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    client.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    let mut waiting = place
        .cellix()
        .current_dir(&place.root)
        .args(["serve", "--after"])
        .arg(&folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let marker = place.socket().with_extension("after");
    wait_until("the server never got in line", || marker.exists());
    // SAFETY: the test's own child, not yet waited for, so the number is still its.
    assert_eq!(unsafe { libc::kill(waiting.id() as i32, libc::SIGTERM) }, 0);
    let until = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = waiting.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > until {
            let _ = waiting.kill();
            let _ = waiting.wait();
            panic!("the server in line ran on once asked to end");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(status.success(), "{status}");
    // Out of line: a restart after it starts one that waits, not one that finds this one's word.
    assert!(!marker.exists());
    // The folder's own server is left as it was.
    assert!(UnixStream::connect(place.socket()).is_ok());
    assert_eq!(client.detach(), 0);
}

/// Against a real Cellix 0.38.3, the program CELLIX_OLD_FOR_TEST names, as installed on a
/// machine Desktop reaches: its server is replaced by this Cellix's restart, and a window of
/// this Cellix then starts the new one (#116). Run by hand where it's installed:
/// `CELLIX_OLD_FOR_TEST=/opt/homebrew/bin/cellix harness/x test -p cellix --test server --
/// --ignored a_0_38_3`.
#[test]
#[ignore = "needs Cellix 0.38.3 installed, named by CELLIX_OLD_FOR_TEST"]
fn server_restart_replaces_a_0_38_3_server() {
    let old = std::env::var("CELLIX_OLD_FOR_TEST").expect("CELLIX_OLD_FOR_TEST");
    let version = Command::new(&old).arg("--version").output().unwrap();
    assert!(
        String::from_utf8_lossy(&version.stdout).contains("0.38.3"),
        "{version:?}"
    );
    let place = Place::new();
    let canonical = dunce::canonicalize(&place.root).unwrap();
    let folder = canonical.display().to_string();
    // Its client starts its server, as a window of that version does.
    let template = place.cellix();
    let mut old_client = Command::new(&old);
    for (key, value) in template.get_envs() {
        match value {
            Some(value) => old_client.env(key, value),
            None => old_client.env_remove(key),
        };
    }
    let mut old_client = old_client
        .args(["attach", "--stdio"])
        .arg(&canonical)
        .current_dir(&canonical)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = old_client.stdin.take().unwrap();
    cellix_wire::write(&mut input, &hello((100, 30), cellix_wire::MAJOR), false).unwrap();
    input.flush().unwrap();
    wait_until("the 0.38.3 server never answered", || {
        !server_ls(&place).is_empty()
    });
    let pid = cellix_agent::route::socket_peer(&socket_of(&place), Duration::from_secs(2))
        .unwrap()
        .unwrap();
    // Its window is held still, or it would start its own Cellix's server again as this one
    // goes: here that's still installed.
    // SAFETY: a signal to the test's own child.
    unsafe { libc::kill(old_client.id() as i32, libc::SIGSTOP) };
    let restarted = server(&place, &["restart", &folder]);
    let _ = old_client.kill();
    let _ = old_client.wait();
    drop(input);
    assert!(restarted.status.success(), "{restarted:?}");
    wait_until("the 0.38.3 server never went", || !alive(pid));
    let mut again = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    again.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    wait_until("this Cellix's server never answered", || {
        server_ls(&place)
            .first()
            .is_some_and(|s| s["version"] == env!("CARGO_PKG_VERSION"))
    });
    assert_eq!(again.detach(), 0);
}

/// A folder out of reach, as behind an error a network home gives, keeps its server: it ends
/// only once the folder isn't there, as when it's deleted.
#[test]
fn a_server_waits_while_its_folder_is_out_of_reach_and_ends_once_its_deleted() {
    let place = Place::new();
    let volume = place.root.join("volume");
    let folder = volume.join("project");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("notes.txt"), "kept\n").unwrap();
    let folder = dunce::canonicalize(&folder).unwrap();
    let mut client = Client::attach_in(&place, &folder, &[], &[], cellix_wire::MAJOR);
    client.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    let listed = server_ls(&place);
    let pid = listed
        .iter()
        .find(|s| s["folder"] == folder.display().to_string())
        .unwrap_or_else(|| panic!("{listed:?}"))["pid"]
        .as_u64()
        .unwrap() as u32;
    // Out of reach, for four of its looks: its lookup fails, but not as "not there".
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&volume, std::fs::Permissions::from_mode(0o000)).unwrap();
    std::thread::sleep(Duration::from_secs(8));
    std::fs::set_permissions(&volume, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(alive(pid), "it ended while its folder was out of reach");
    // Deleted.
    std::fs::remove_dir_all(&folder).unwrap();
    client.wait_heard(|m| {
        matches!(
            m,
            ServerMsg::Bye {
                reason: cellix_wire::ByeReason::Shutdown
            }
        )
    });
    wait_until("the server outlived its deleted folder", || !alive(pid));
    let _ = client.detach();
}

/// `cellix server stop` asks while an agent runs, and with nobody to ask, refuses with its
/// own exit code and says how; with --yes it ends the server and the agent (#116).
#[test]
fn server_stop_refuses_while_an_agent_runs_and_ends_both_with_yes() {
    let place = Place::new();
    let folder = dunce::canonicalize(&place.root)
        .unwrap()
        .display()
        .to_string();
    let mut client = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    let helper = start_helper(&mut client, &place, "helper");
    let refused = server(&place, &["stop", &folder]);
    let said = String::from_utf8_lossy(&refused.stderr).to_string();
    assert_eq!(refused.status.code(), Some(4), "{said}");
    assert!(said.contains("helper") && said.contains("--yes"), "{said}");
    assert_eq!(server_ls(&place).len(), 1, "still running");
    assert!(alive(helper));

    let stopped = server(&place, &["stop", &folder, "--yes"]);
    assert!(stopped.status.success(), "{stopped:?}");
    client.wait_heard(|m| {
        matches!(
            m,
            ServerMsg::Bye {
                reason: cellix_wire::ByeReason::Shutdown
            }
        )
    });
    wait_until("the agent ran on after stop", || !alive(helper));
    wait_until("the server stayed listed", || server_ls(&place).is_empty());
    let none = server(&place, &["stop", &folder]);
    assert_eq!(none.status.code(), Some(3), "{none:?}");
}

/// What `cellix server ls` says a stop ends is the server's own count, and a stop given the
/// token it listed ends nothing that wasn't listed: once an agent starts, the old token stops
/// nothing, and the new one stops both (Codex on #107, 11 and 12).
#[test]
fn server_stop_ends_only_what_was_listed() {
    let place = Place::new();
    let folder = dunce::canonicalize(&place.root)
        .unwrap()
        .display()
        .to_string();
    let mut client = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    client.wait_for("notes.txt");
    let listed = |want: &dyn Fn(&serde_json::Value) -> bool| {
        let found = std::cell::RefCell::new(None);
        wait_until("ls never said it", || {
            *found.borrow_mut() = server_ls(&place).into_iter().find(|s| want(s));
            found.borrow().is_some()
        });
        found.into_inner().unwrap()
    };
    let before = listed(&|s| s["running_known"] == true);
    assert_eq!(before["running"], serde_json::json!([]), "{before}");
    let helper = start_helper(&mut client, &place, "helper");
    let after = listed(&|s| s["running"] == serde_json::json!(["helper"]));
    assert_ne!(before["token"], after["token"]);

    let expect = |row: &serde_json::Value| format!("--expect={}", row["token"].as_str().unwrap());
    let refused = server(&place, &["stop", &folder, "--yes", &expect(&before)]);
    let said = String::from_utf8_lossy(&refused.stderr).to_string();
    assert_eq!(refused.status.code(), Some(6), "{said}");
    assert!(said.contains("changed since it was listed"), "{said}");
    assert!(alive(helper), "nothing it didn't list was stopped");
    assert_eq!(server_ls(&place).len(), 1);

    // The server checks the token itself, whoever asks: a window asking with the old one is
    // told it stays.
    let mut asker = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    asker.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    asker.send(&ClientMsg::Shutdown {
        keep_sessions: false,
        end_unheld: false,
        expect: before["token"].as_str().map(String::from),
    });
    asker.wait_heard(|m| matches!(m, ServerMsg::NotStopped { changed: true, .. }));
    assert!(alive(helper));
    wait_until("the asker stayed counted", || {
        server_ls(&place)
            .first()
            .is_some_and(|s| s["token"] == after["token"])
    });

    // The helper ended and another of its name started: the same names and counts, but
    // not what was listed (Codex's recheck of #107, 10).
    // Not the test's child but its agent's program, run by the server: kept while surely
    // the test's (listed as its helper, just now), and killed only while still that one.
    let kept = signal::Kept::new(helper, "helper-ready");
    assert!(kept.signal(libc::SIGKILL), "{kept:?} ended before the kill");
    wait_until("the helper didn't end", || !alive(helper));
    wait_until("the ended helper stayed listed", || {
        server_ls(&place)
            .first()
            .is_some_and(|s| s["running"] == serde_json::json!([]))
    });
    // Its name is free once its tab closes: an agent that ends within 5 s of its start keeps
    // its tab, with what it said, until then (`FAILED_START`), and a start under its name is
    // refused meanwhile ("already called helper"). Waited for, not retried, and bounded, so a
    // name kept for good fails here (claude-1, after batch 14's rehearsal).
    let freed = Instant::now();
    loop {
        let state = agent_state(&place, "helper");
        if state.is_empty() {
            break;
        }
        assert!(
            freed.elapsed() < Duration::from_secs(30),
            "the ended helper's name was never freed: it's {state}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    let again = start_helper(&mut client, &place, "helper");
    let now = listed(&|s| s["running"] == serde_json::json!(["helper"]));
    assert_ne!(
        now["token"], after["token"],
        "another helper is another stop"
    );
    let refused = server(&place, &["stop", &folder, "--yes", &expect(&after)]);
    assert_eq!(refused.status.code(), Some(6), "{refused:?}");
    assert!(alive(again), "the new helper wasn't listed, so it runs on");

    let stopped = server(&place, &["stop", &folder, "--yes", &expect(&now)]);
    assert!(stopped.status.success(), "{stopped:?}");
    wait_until("the agent ran on after stop", || !alive(again));
    wait_until("the server stayed listed", || server_ls(&place).is_empty());
    let _ = client.detach();
}

/// `cellix server restart --all` restarts every folder's server on the machine (#116).
#[test]
fn server_restart_all_restarts_each_folders_server() {
    let place = Place::new();
    let other = place.root.parent().unwrap().join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("notes.txt"), "two\n").unwrap();
    let mut first = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    let mut second = Client::attach_in(&place, &other, &[], &[], cellix_wire::MAJOR);
    first.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    second.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    let pids = |listed: &[serde_json::Value]| {
        let mut pids: Vec<u64> = listed.iter().map(|s| s["pid"].as_u64().unwrap()).collect();
        pids.sort_unstable();
        pids
    };
    let before = server_ls(&place);
    assert_eq!(before.len(), 2, "{before:?}");
    let restarted = server(&place, &["restart", "--all"]);
    assert!(restarted.status.success(), "{restarted:?}");
    let said = String::from_utf8_lossy(&restarted.stdout)
        .matches("Restarted")
        .count();
    assert_eq!(said, 2, "{restarted:?}");
    for client in [&mut first, &mut second] {
        client.wait_heard(|m| {
            matches!(
                m,
                ServerMsg::Bye {
                    reason: cellix_wire::ByeReason::Upgrading
                }
            )
        });
    }
    // Each comes back as a window reconnects, once it's welcomed there.
    let mut again = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    let mut again_other = Client::attach_in(&place, &other, &[], &[], cellix_wire::MAJOR);
    for client in [&mut again, &mut again_other] {
        client.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    }
    wait_until("both servers were never listed anew", || {
        let after = server_ls(&place);
        after.len() == 2 && pids(&after).iter().all(|p| !pids(&before).contains(p))
    });
    for client in [first, second, again, again_other] {
        assert_eq!(client.detach(), 0);
    }
}

/// `cellix server restart` on a server that's hung: asked to step down, it answers nothing and
/// doesn't go. Ending it loses what it hadn't saved, so it's said, and done only once
/// confirmed: then it's ended and replaced, and the agent it ran goes on (#116).
#[test]
fn server_restart_ends_a_hung_server_and_the_agent_runs_on() {
    let place = Place::new();
    let folder = dunce::canonicalize(&place.root).unwrap();
    let hang = [("CELLIX_SERVER_HANG_FOR_TEST", "1")];
    let mut client = Client::attach(&place, &[], &hang, cellix_wire::MAJOR);
    let helper = start_helper(&mut client, &place, "helper");
    let before = server_pid(&place);
    let asked = server(&place, &["restart", &folder.display().to_string()]);
    let said = String::from_utf8_lossy(&asked.stderr).to_string();
    assert_eq!(asked.status.code(), Some(5), "{asked:?}");
    assert!(
        said.contains("doesn't answer")
            && said.contains("loses the edits it hadn't saved")
            && said.contains("helper keeps running")
            && said.contains("--force"),
        "{said}"
    );
    assert!(alive(before as u32), "not ended unconfirmed");
    let restarted = server(
        &place,
        &["restart", "--force", &folder.display().to_string()],
    );
    let said = String::from_utf8_lossy(&restarted.stdout).to_string();
    assert!(restarted.status.success(), "{restarted:?}");
    assert!(
        said.contains("didn't answer") && said.contains("helper kept running"),
        "{said}"
    );
    assert!(!alive(before as u32), "the hung server was ended");
    assert!(alive(helper), "the agent ran on");
    let mut again = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    again.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    wait_until("the new server was never listed", || {
        server_ls(&place)
            .first()
            .and_then(|s| s["pid"].as_u64())
            .is_some_and(|p| p != before)
    });
    assert_eq!(again.detach(), 0);
    stop_server(&place, helper);
}

/// A server that doesn't answer is named by exit 5, on standard output, by its process, when
/// that started and its socket; `--force --expect=ID` ends it only while it's still that one,
/// so a program that asked the person ends what they were asked about (batch 5 review, B1).
#[test]
fn a_forced_restart_ends_only_the_server_it_was_asked_about() {
    let place = Place::new();
    let folder = dunce::canonicalize(&place.root).unwrap();
    let at = folder.display().to_string();
    let hang = [("CELLIX_SERVER_HANG_FOR_TEST", "1")];
    let mut client = Client::attach(&place, &[], &hang, cellix_wire::MAJOR);
    client.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    let before = server_pid(&place);
    let asked = server(&place, &["restart", &at]);
    assert_eq!(asked.status.code(), Some(5), "{asked:?}");
    let named: serde_json::Value = serde_json::from_slice(&asked.stdout).unwrap();
    let id = named["hung"]["id"].as_str().unwrap().to_string();
    assert_eq!(named["hung"]["pid"].as_u64(), Some(before), "{named}");
    assert!(id.starts_with(&format!("{before}-")), "{id}");
    // Another server by then, as one started since or a process that took its number is.
    let parts: Vec<&str> = id.split('-').collect();
    for other in [
        format!("{}-{}-{}", parts[0], parts[1], "1"),
        format!("{}-{}-{}", parts[0], "1", parts[2]),
        format!("{}-{}-{}", before + 1, parts[1], parts[2]),
    ] {
        // Refused before anything is asked of it, not after a step-down's wait.
        let began = Instant::now();
        let refused = server(
            &place,
            &["restart", "--force", &format!("--expect={other}"), &at],
        );
        let said = String::from_utf8_lossy(&refused.stderr).to_string();
        assert_eq!(refused.status.code(), Some(1), "{refused:?}");
        assert!(
            said.contains("isn't the one that was asked about"),
            "{said}"
        );
        assert!(
            began.elapsed() < Duration::from_secs(10),
            "{:?}",
            began.elapsed()
        );
        assert!(alive(before as u32), "ended though it was another");
    }
    let ended = server(
        &place,
        &["restart", "--force", &format!("--expect={id}"), &at],
    );
    assert!(ended.status.success(), "{ended:?}");
    assert!(
        String::from_utf8_lossy(&ended.stdout).contains("so it was ended"),
        "{ended:?}"
    );
    // Said for a program as well, of the server as it was named: Desktop reads that, not the
    // words, where a folder's name can say anything (restart review, 5).
    let said: Vec<serde_json::Value> = String::from_utf8_lossy(&ended.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    assert!(
        said.iter()
            .any(|v| v["ended"]["id"].as_str() == Some(id.as_str())),
        "{ended:?}"
    );
    assert!(
        said.iter().any(|v| v["restarted"]["keeps"].is_array()),
        "{ended:?}"
    );
    assert!(!alive(before as u32), "the server asked about was ended");
    drop(client);
}

/// Points at the row of `port`, waits for `label` on it, and presses it.
fn press_port_button(client: &mut Client, port: u16, label: &str) {
    let find = |client: &Client, words: &str| {
        client.text().lines().enumerate().find_map(|(y, row)| {
            if !row.contains(&port.to_string()) {
                return None;
            }
            let (before, _) = row.split_once(words)?;
            Some((before.chars().count() as f32, y as f32 + 0.5))
        })
    };
    let (x, y) = find(client, &port.to_string()).expect("the port's row");
    let point = |client: &mut Client, kind, x: f32| {
        client.send(&ClientMsg::Input(Input::Mouse {
            steps: 1,
            kind,
            x,
            y,
            mods: Mods::default(),
        }));
    };
    point(client, cellix_wire::MouseKind::Move, x + 0.5);
    client.wait_for(label);
    // In the middle of what it says: the address opens the page, the stop square at the row's
    // end stops forwarding.
    let (x, _) = find(client, label).unwrap();
    let middle = label.chars().count() as f32 / 2.0;
    for kind in [cellix_wire::MouseKind::Left, cellix_wire::MouseKind::Up] {
        point(client, kind, x + middle);
    }
}

/// What a Ports row's stop square shows: it stops forwarding the row's port.
const STOP_SQUARE: &str = "\u{25a0}";

/// A window that forwards a port tells the server, and the server's Ports list shows where;
/// its Stop forwarding comes back to that window alone, as a message to cancel it.
#[test]
fn a_window_s_forwards_are_listed_and_stopped_by_that_window() {
    let place = Place::new();
    let mut client = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    client.wait_for("Cellix");
    client.send(&ClientMsg::Forwards(vec![cellix_wire::Forward {
        remote: 5173,
        local: 51001,
    }]));
    client.send(&ClientMsg::Command(WireCommand::Run(
        "View: Show Ports".into(),
    )));
    client.wait_for("51001");
    press_port_button(&mut client, 5173, STOP_SQUARE);
    let stop = client.wait_heard(|m| matches!(m, ServerMsg::StopForward(_)));
    assert!(matches!(stop, ServerMsg::StopForward(5173)), "{stop:?}");
    client.detach();
}

/// A window from before 1.24 forwards no port the server hears of, and is sent no message it
/// doesn't know: its forwards are ignored, and it is never told to stop one.
#[test]
fn a_window_before_1_24_is_neither_listed_nor_told_to_stop_a_forward() {
    let place = Place::new();
    let mut client = Client::attach_as(&place, &place.root, &[], &[], cellix_wire::MAJOR, 23);
    client.wait_for("Cellix");
    client.send(&ClientMsg::Forwards(vec![cellix_wire::Forward {
        remote: 5173,
        local: 51001,
    }]));
    client.send(&ClientMsg::Command(WireCommand::Run(
        "View: Show Ports".into(),
    )));
    client.wait_for("Ports");
    // Let a few frames come: the forward must not turn up.
    let until = Instant::now() + Duration::from_secs(2);
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        if let Ok(msg) = client.said.recv_timeout(left) {
            client.take(msg);
        }
    }
    assert!(!client.text().contains("51001"), "{}", client.text());
    assert!(
        !client
            .heard
            .iter()
            .any(|m| matches!(m, ServerMsg::StopForward(_))),
        "{:?}",
        client.heard
    );
    client.detach();
}

/// The real thing: a Linux Cellix in a Docker sshd, reached over ssh as Desktop reaches a
/// machine. A dev server starts there, shows in the Ports list, opens, and stops forwarding.
/// Needs the fixture: `CELLIX_PORTS_SSH` names a directory holding `id` (a key), `known`
/// and the container's port in `port`; the container's `/opt/cellix/cellix` is the Linux build.
#[test]
#[ignore = "needs the Docker sshd fixture (CELLIX_PORTS_SSH)"]
fn over_ssh_a_remote_dev_server_is_listed_opened_and_stopped() {
    let fixture = PathBuf::from(std::env::var("CELLIX_PORTS_SSH").expect("CELLIX_PORTS_SSH"));
    let port = std::fs::read_to_string(fixture.join("port")).unwrap();
    let ssh = |script: &str| {
        let mut command = Command::new("ssh");
        command
            .arg("-i")
            .arg(fixture.join("id"))
            .args(["-o", "IdentitiesOnly=yes", "-o", "BatchMode=yes"])
            .arg("-o")
            .arg(format!(
                "UserKnownHostsFile={}",
                fixture.join("known").display()
            ))
            .args(["-p", port.trim(), "dev@127.0.0.1"])
            .arg(script);
        command
    };
    let run = ssh("rm -rf ~/work && mkdir ~/work && echo hi > ~/work/index.html; pkill -f 'http.serve[r] 5173'; true")
        .output()
        .unwrap();
    assert!(run.status.success(), "{run:?}");
    let mut client = Client::start(ssh("exec /opt/cellix/cellix attach --stdio ~/work"), &[], {
        // Desktop's own hello: a window with a browser of its own.
        let ClientMsg::Hello(mut hello) = hello((100, 30), cellix_wire::MAJOR) else {
            unreachable!()
        };
        hello.client = ClientKind::Desktop;
        hello.caps.browser = true;
        ClientMsg::Hello(hello)
    });
    client.wait_for("Cellix");
    // A dev server in the workspace's own terminal, as a person starts one.
    client.send(&ClientMsg::Command(WireCommand::Run(
        "Terminal: New Terminal".into(),
    )));
    client.wait_for("$");
    for c in "python3 -m http.server 5173\r".chars() {
        client.key(c);
    }
    wait_until("the dev server never listened", || {
        ssh("ss -ltn | grep -q ':5173 '")
            .status()
            .is_ok_and(|s| s.success())
    });
    client.send(&ClientMsg::Command(WireCommand::Run(
        "View: Show Ports".into(),
    )));
    client.wait_for("python3");
    client.send(&ClientMsg::Forwards(vec![cellix_wire::Forward {
        remote: 5173,
        local: 51173,
    }]));
    client.wait_for("localhost:51173");
    press_port_button(&mut client, 5173, "localhost:51173");
    let opened = client.wait_heard(|m| matches!(m, ServerMsg::Browser { .. }));
    assert!(
        format!("{opened:?}").contains("localhost:5173"),
        "{opened:?}"
    );
    press_port_button(&mut client, 5173, STOP_SQUARE);
    let stop = client.wait_heard(|m| matches!(m, ServerMsg::StopForward(_)));
    assert!(matches!(stop, ServerMsg::StopForward(5173)), "{stop:?}");
    let _ = ssh("pkill -f 'http.serve[r] 5173'; true").output();
    client.detach();
}

/// Presses the mouse `kinds` at the first place the screen says `words`, a little into them.
fn press_words(client: &mut Client, words: &str, kinds: &[cellix_wire::MouseKind]) {
    let (x, y) = client
        .text()
        .lines()
        .enumerate()
        .find_map(|(y, row)| {
            let (before, _) = row.split_once(words)?;
            Some((before.chars().count() as f32 + 1.5, y as f32 + 0.5))
        })
        .unwrap_or_else(|| panic!("no {words:?} on\n{}", client.text()));
    for kind in kinds {
        client.send(&ClientMsg::Input(Input::Mouse {
            steps: 1,
            kind: *kind,
            x,
            y,
            mods: Mods::default(),
        }));
    }
}

/// The real thing, for #106: a Linux Cellix in a Docker sshd, reached over ssh as Desktop
/// reaches a machine. A file in the workspace is offered through the Explorer's menu and comes
/// down byte for byte, a folder with its empty files; and a file goes up in pieces and is
/// there, whole, on the remote machine, never over one that is. Fixture as for Ports.
#[test]
#[ignore = "needs the Docker sshd fixture (CELLIX_PORTS_SSH)"]
fn over_ssh_a_file_comes_down_and_one_goes_up() {
    use cellix_wire::MouseKind;
    use cellix_wire::files::{CHUNK, Open, Reply, Request};
    use sha2::{Digest, Sha256};
    let fixture = PathBuf::from(std::env::var("CELLIX_PORTS_SSH").expect("CELLIX_PORTS_SSH"));
    let port = std::fs::read_to_string(fixture.join("port")).unwrap();
    let ssh = |script: &str| {
        let mut command = Command::new("ssh");
        command
            .arg("-i")
            .arg(fixture.join("id"))
            .args(["-o", "IdentitiesOnly=yes", "-o", "BatchMode=yes"])
            .arg("-o")
            .arg(format!(
                "UserKnownHostsFile={}",
                fixture.join("known").display()
            ))
            .args(["-p", port.trim(), "dev@127.0.0.1"])
            .arg(script);
        command
    };
    let remote = |script: &str| {
        let out = ssh(script).output().unwrap();
        assert!(out.status.success(), "{script}: {out:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    remote(
        "pkill -x cellix; rm -rf ~/work; mkdir -p ~/work/site/sub && head -c 1300000 /dev/urandom > ~/work/data.bin && echo hi > ~/work/site/index.html && : > ~/work/site/sub/empty.txt && echo ok",
    );
    let want = remote("sha256sum ~/work/data.bin | cut -d' ' -f1");
    let mut client = Client::start(ssh("exec /opt/cellix/cellix attach --stdio ~/work"), &[], {
        let ClientMsg::Hello(mut hello) = hello((120, 40), cellix_wire::MAJOR) else {
            unreachable!()
        };
        hello.client = ClientKind::Desktop;
        hello.display.link = cellix_wire::Link::Remote;
        ClientMsg::Hello(hello)
    });
    client.wait_for("data.bin");

    // The Explorer's menu on the file offers what opens on this computer, and Download here.
    press_words(&mut client, "data.bin", &[MouseKind::Right, MouseKind::Up]);
    client.wait_for("Open with Default App");
    assert!(client.text().contains("Download…"), "{}", client.text());
    press_words(&mut client, "Download…", &[MouseKind::Left, MouseKind::Up]);
    let ServerMsg::Files(Reply::Offer { id, action, name }) =
        client.wait_heard(|m| matches!(m, ServerMsg::Files(Reply::Offer { .. })))
    else {
        unreachable!()
    };
    assert_eq!((action, name.as_str()), (Open::Download, "data.bin"));
    let mut bytes = Vec::new();
    loop {
        client.send(&ClientMsg::Files(Request::Next { id }));
        match client.wait_heard(|m| matches!(m, ServerMsg::Files(_))) {
            ServerMsg::Files(Reply::Entry { size, .. }) => assert_eq!(size, Some(1_300_000)),
            ServerMsg::Files(Reply::Data { bytes: more, .. }) => bytes.extend(more),
            ServerMsg::Files(Reply::Done { .. }) => break,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(
        format!("{:x}", Sha256::digest(&bytes)),
        want,
        "the copy is the file"
    );

    // A folder comes with its shape, its empty file included.
    press_words(&mut client, "site", &[MouseKind::Right, MouseKind::Up]);
    client.wait_for("Download…");
    press_words(&mut client, "Download…", &[MouseKind::Left, MouseKind::Up]);
    let ServerMsg::Files(Reply::Offer { id, .. }) =
        client.wait_heard(|m| matches!(m, ServerMsg::Files(Reply::Offer { .. })))
    else {
        unreachable!()
    };
    let mut seen = std::collections::BTreeMap::new();
    loop {
        client.send(&ClientMsg::Files(Request::Next { id }));
        match client.wait_heard(|m| matches!(m, ServerMsg::Files(_))) {
            ServerMsg::Files(Reply::Entry { path, size, .. }) => {
                seen.insert(path, size);
            }
            ServerMsg::Files(Reply::Data { .. }) => {}
            ServerMsg::Files(Reply::Done { .. }) => break,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(seen.get("index.html"), Some(&Some(3)), "{seen:?}");
    assert_eq!(seen.get("sub/empty.txt"), Some(&Some(0)), "{seen:?}");
    assert_eq!(seen.get("sub"), Some(&None), "{seen:?}");

    // A file goes up in pieces, whole, into the workspace: the same bytes, a chunk at a time.
    let up: Vec<u8> = (0..(CHUNK * 2 + 123))
        .map(|n| (n * 7 % 251) as u8)
        .collect();
    let up_sha = format!("{:x}", Sha256::digest(&up));
    client.send(&ClientMsg::Files(Request::Upload {
        id: 3,
        name: "up été.bin".into(),
        size: up.len() as u64,
    }));
    let mut held = 0u64;
    let mut reply = client.wait_heard(|m| matches!(m, ServerMsg::Files(_)));
    for chunk in up.chunks(CHUNK) {
        // The first reply says the folder it lands in.
        let to = if held == 0 { "site" } else { "" };
        assert_eq!(
            reply,
            ServerMsg::Files(Reply::Written {
                id: 3,
                bytes: held,
                to: to.into()
            })
        );
        client.send(&ClientMsg::Files(Request::Write(chunk.to_vec())));
        held += chunk.len() as u64;
        reply = client.wait_heard(|m| matches!(m, ServerMsg::Files(_)));
    }
    assert_eq!(
        reply,
        ServerMsg::Files(Reply::Written {
            id: 3,
            bytes: held,
            to: String::new()
        })
    );
    assert_eq!(
        remote("ls ~/work/site | grep -c 'up' || true"),
        "0",
        "nothing is there before Commit"
    );
    client.send(&ClientMsg::Files(Request::Commit));
    assert_eq!(
        client.wait_heard(|m| matches!(m, ServerMsg::Files(_))),
        ServerMsg::Files(Reply::Uploaded {
            id: 3,
            name: "up été.bin".into()
        })
    );
    assert_eq!(
        remote("sha256sum ~/work/site/up\\ été.bin | cut -d' ' -f1"),
        up_sha
    );
    // It lands in the folder chosen in the Explorer, the one the folder was copied from.
    client.wait_for("Uploaded up été.bin to site");
    // A second one of the name is refused, and the first is left as it is.
    client.send(&ClientMsg::Files(Request::Upload {
        id: 4,
        name: "up été.bin".into(),
        size: 1,
    }));
    let ServerMsg::Files(Reply::UploadFailed { reason, .. }) =
        client.wait_heard(|m| matches!(m, ServerMsg::Files(_)))
    else {
        panic!("not refused")
    };
    assert!(reason.contains("already exists"), "{reason}");
    assert_eq!(
        remote("sha256sum ~/work/site/up\\ été.bin | cut -d' ' -f1"),
        up_sha
    );
    remote("pkill -x cellix; true");
    client.detach();
}

/// A restart keeping sessions never ends what can't move to a new server unasked: an ACP
/// agent's conversation, which the server runs itself (as it does a terminal no host holds,
/// named in the app's own test). The server stays and says what would end, in the person's
/// words, leaving out a terminal its host keeps; a peer from before 1.29, which can't read
/// that, is let go with nothing ended; told to, the restart goes ahead, ending what couldn't
/// move (Codex's restart review, 3).
#[test]
fn a_restart_never_ends_what_cant_move_unasked() {
    let place = Place::new();
    // The stand-in ACP agent at a path of this test's own, to find its process by.
    let fake = place.home.join("fake_acp.py");
    std::fs::copy(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/fake_acp.py"),
        &fake,
    )
    .unwrap();
    let command = format!("python3 -I {}", fake.display());
    let config = place.home.join(".config/cellix");
    std::fs::create_dir_all(&config).unwrap();
    let settings = serde_json::json!({"agents": [{
        "name": "Fake ACP",
        "command": command,
        "like": "acp",
    }]});
    std::fs::write(config.join("settings.json"), settings.to_string()).unwrap();
    let agent = || {
        let found = std::process::Command::new("pgrep")
            .args(["-f", &fake.display().to_string()])
            .output()
            .unwrap();
        String::from_utf8_lossy(&found.stdout)
            .split_whitespace()
            .find_map(|pid| pid.parse::<u32>().ok())
    };

    let mut client = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    client.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    let pid = server_pid(&place) as u32;
    client.send(&ClientMsg::Command(WireCommand::StartAgent("shell".into())));
    client.send(&ClientMsg::Command(WireCommand::StartAgent(
        command.clone(),
    )));
    wait_until("the ACP agent never started", || agent().is_some());
    let acp = agent().unwrap();
    client.wait_for("Terminal");

    let folder = dunce::canonicalize(&place.root).unwrap();
    let folder = folder.display().to_string();
    let asked = server(&place, &["restart", "--", &folder]);
    assert_eq!(asked.status.code(), Some(6), "{asked:?}");
    let said = String::from_utf8_lossy(&asked.stdout);
    let said: serde_json::Value = serde_json::from_str(said.lines().last().unwrap()).unwrap();
    // The shell's host keeps it, so it moves, and only the conversation is named.
    assert_eq!(
        said["ending"],
        serde_json::json!(["Fake ACP's conversation"])
    );
    assert!(alive(pid), "the server went");
    assert!(alive(acp), "the ACP agent was ended");

    // A peer from before 1.29 asks the same: it's let go, nothing ends, and the windows say
    // why.
    let mut older = Client::attach_as(&place, &place.root, &[], &[], cellix_wire::MAJOR, 28);
    older.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    older.send(&ClientMsg::Shutdown {
        keep_sessions: true,
        end_unheld: false,
        expect: None,
    });
    let deadline = Instant::now() + WAIT;
    // Everything it's sent until it's let go: it may close while this waits for a message.
    loop {
        assert!(Instant::now() < deadline, "the older peer was never let go");
        match older.said.recv_timeout(Duration::from_millis(100)) {
            Ok(msg) => older.take(msg),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    assert_eq!(wait_exit(&mut older.child), 0, "it was let go, not dropped");
    assert!(
        !older
            .heard
            .iter()
            .any(|m| matches!(m, ServerMsg::Bye { .. })),
        "{:?}",
        older.heard
    );
    assert!(alive(pid), "the server went for an older peer");
    assert!(alive(acp), "the ACP agent was ended for an older peer");
    client.wait_for("wasn't restarted");

    // Told to, it restarts, and what couldn't move ends with the old server.
    let anyway = server(&place, &["restart", "--anyway", "--", &folder]);
    assert!(anyway.status.success(), "{anyway:?}");
    wait_until("the old server outlived its restart", || !alive(pid));
    wait_until("the ACP agent outlived its server", || !alive(acp));
    // The new server ends with the test, not after it: a guard sees one left running. Its
    // number is the one the wait found: a list leaves out a server that's slow to answer its
    // look, and a second list on a busy machine found none (claude-desk's whole runs).
    let found = std::cell::Cell::new(None);
    wait_until("no new server after the restart", || {
        found.set(
            (server_ls(&place).first())
                .and_then(|s| s["pid"].as_u64())
                .map(|p| p as u32)
                .filter(|p| *p != pid),
        );
        found.get().is_some()
    });
    let new = found.get().unwrap();
    let _ = client.detach();
    let stopped = server(&place, &["stop", "--yes", "--", &folder]);
    assert!(stopped.status.success(), "{stopped:?}");
    wait_until("the stop left the new server running", || !alive(new));
}

/// A server asked to end by a signal, as at a logout, while an ACP agent it runs itself waits
/// on the person's answer and an edit isn't saved: the edit is written first, the agent is
/// ended, and the server is gone within 5 s, before the system would kill it; the next open
/// says which conversation ended, and when. Before, it refused for as long as the agent ran,
/// writing nothing, until SIGKILL lost both (the ACP card's tour left eight such servers).
#[test]
fn a_signal_ends_a_server_running_an_acp_agent_and_keeps_its_edits() {
    let place = Place::new();
    let fake = place.home.join("fake_acp.py");
    std::fs::copy(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/fake_acp.py"),
        &fake,
    )
    .unwrap();
    let command = format!("python3 -I {}", fake.display());
    let config = place.home.join(".config/cellix");
    std::fs::create_dir_all(&config).unwrap();
    let settings = serde_json::json!({"agents": [{
        "name": "Fake ACP",
        "command": command,
        "like": "acp",
    }]});
    std::fs::write(config.join("settings.json"), settings.to_string()).unwrap();
    let agent = || {
        let found = std::process::Command::new("pgrep")
            .args(["-f", &fake.display().to_string()])
            .output()
            .unwrap();
        String::from_utf8_lossy(&found.stdout)
            .split_whitespace()
            .find_map(|pid| pid.parse::<u32>().ok())
    };
    // Whatever becomes of the test, what it started ends with it: none is this test's own
    // child, so each is kept with when it started and what it runs, and signalled only while
    // both are still so, never by a number another program may have by then (codex-106 on
    // 98f324ef).
    struct Ends(std::cell::Cell<Vec<signal::Kept>>);
    impl Drop for Ends {
        fn drop(&mut self) {
            for kept in self.0.take() {
                kept.signal(libc::SIGKILL);
            }
        }
    }
    let ends = Ends(std::cell::Cell::new(Vec::new()));
    // Each names one of this test's own folders.
    let ours = [&place.tmp, &place.home, &place.root].map(|p| p.display().to_string());
    let keep = |pid: u32| {
        let seen = signal::started(pid).expect("a process kept that had gone");
        let folder = (ours.iter())
            .find(|folder| seen.contains(folder.as_str()))
            .unwrap_or_else(|| panic!("kept a process not this test's: {seen}"));
        let kept = signal::Kept::new(pid, folder);
        let mut all = ends.0.take();
        all.push(kept.clone());
        ends.0.set(all);
        kept
    };

    let mut client = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    client.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    let pid = server_pid(&place) as u32;
    let server = keep(pid);
    type_into_notes(&mut client, &place, "zz");
    // A shell in a host of its own, which runs on through the signal.
    client.send(&ClientMsg::Command(WireCommand::StartAgent("shell".into())));
    client.wait_for("Terminal");
    client.send(&ClientMsg::Command(WireCommand::StartAgent(
        command.clone(),
    )));
    wait_until("the ACP agent never started", || agent().is_some());
    let acp = agent().unwrap();
    keep(acp);
    // It asks the person, and the ask waits.
    for c in "please edit the notes".chars() {
        client.key(c);
    }
    client.send(&ClientMsg::Input(Input::Key {
        key: Key::Enter,
        mods: Mods::default(),
        repeat: false,
    }));
    client.wait_for("Allow");
    // The shell's host: what runs under this test's folder that's neither the server nor
    // the agent.
    let hosts: Vec<u32> = {
        let found = std::process::Command::new("pgrep")
            .args(["-f", &place.tmp.display().to_string()])
            .output()
            .unwrap();
        String::from_utf8_lossy(&found.stdout)
            .split_whitespace()
            .filter_map(|pid| pid.parse::<u32>().ok())
            .filter(|p| *p != pid && *p != acp)
            .collect()
    };
    assert!(!hosts.is_empty(), "no host for the shell");
    for host in &hosts {
        keep(*host);
    }
    // An edit made just before the signal, which only the signal's write can keep: not on
    // disk yet (claude-desk's review of 88b97a58, 2).
    let path = place.root.join("notes.txt").display().to_string();
    client.send(&ClientMsg::Command(WireCommand::OpenFile(path)));
    for c in "yy".chars() {
        client.key(c);
    }
    client.wait_for("zzyyone");
    let before = std::fs::read_to_string(place.state()).unwrap_or_default();
    assert!(
        !before.contains("zzyyone"),
        "written before the signal: {before}"
    );

    // The server this test started, while it's still the one kept.
    assert!(
        server.signal(libc::SIGTERM),
        "{server:?} ended before its signal"
    );
    let signalled = Instant::now();
    while alive(pid) && signalled.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let kept = std::fs::read_to_string(place.state()).unwrap_or_default();
    assert!(kept.contains("zzyyone"), "the edit wasn't written: {kept}");
    assert!(
        !alive(pid),
        "the server was still there 5 s after the signal"
    );
    wait_until("the ACP agent outlived its server", || !alive(acp));
    let _ = client.detach();
    assert!(
        hosts.iter().any(|host| alive(*host)),
        "the shell's host ended with the server"
    );

    // The next open has the edit, and says a conversation ended, and when; its row, in
    // the agent's words, is in Notifications (`what_a_signal_ended_is_listed_once`).
    let mut again = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    again.wait_for("1 agent conversation ended at");
    let path = place.root.join("notes.txt").display().to_string();
    again.send(&ClientMsg::Command(WireCommand::OpenFile(path)));
    again.wait_for("zzyyone");
    if let Some(new) = server_ls(&place).first().and_then(|s| s["pid"].as_u64()) {
        keep(new as u32);
    }
    // The shell, kept, is back in its tab; its host ends with the test (`Ends`).
    again.wait_for("Terminal");
    again.send(&ClientMsg::Shutdown {
        keep_sessions: true,
        end_unheld: false,
        expect: None,
    });
    again.wait_heard(|m| matches!(m, ServerMsg::Bye { .. }));
    assert_eq!(again.detach(), 0);
}

/// A comment that can't be saved is on disk in a file of its own before its question is up: a
/// server killed outright then loses no byte of it, and one signal ends one that isn't. The next
/// open says where the comment is.
#[test]
#[cfg(unix)]
fn a_comment_that_cant_be_saved_outlives_its_server() {
    for signal in [libc::SIGKILL, libc::SIGTERM] {
        let place = Place::new();
        let folder = place.root.join(".cellix");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("threads.json"), "{ nope").unwrap();
        let mut client = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
        client.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
        let pid = server_pid(&place) as u32;
        let ours = place.root.display().to_string();
        let server = signal::Kept::new(pid, &ours);
        let path = place.root.join("notes.txt").display().to_string();
        client.send(&ClientMsg::Command(WireCommand::OpenFile(path)));
        client.wait_for("one");
        client.send(&ClientMsg::Input(Input::Key {
            key: Key::Char('c'),
            mods: Mods {
                alt: true,
                ..Mods::default()
            },
            repeat: false,
        }));
        client.wait_for("Enter sends");
        let words = "Ünsaved \u{201c}words\u{201d} of mine";
        for c in words.chars() {
            client.key(c);
        }
        client.send(&ClientMsg::Input(Input::Key {
            key: Key::Enter,
            mods: Mods::default(),
            repeat: false,
        }));
        client.wait_for("Put the comments file aside?");
        assert!(server.signal(signal), "{server:?} ended before its signal");
        let signalled = Instant::now();
        while alive(pid) && signalled.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let gone = !alive(pid);
        if !gone {
            server.signal(libc::SIGKILL);
        }
        assert!(gone, "still there 5 s after signal {signal}");
        drop(client);
        let kept = std::fs::read(folder.join("threads.mine-1.json")).unwrap();
        let kept: serde_json::Value = serde_json::from_slice(&kept).unwrap();
        assert_eq!(kept.as_array().unwrap().len(), 1);
        assert_eq!(kept[0]["text"], words);
        let there = std::fs::read_to_string(folder.join("threads.json")).unwrap();
        assert_eq!(there, "{ nope");

        let mut again = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
        again.wait_for("Open your comments from last time?");
        assert!(folder.join("threads.mine-1.open").exists());
        std::thread::sleep(READ);
        press_button(&mut again, "Don't Ask Again");
        wait_until("the marker outlived its answer", || {
            !folder.join("threads.mine-1.open").exists()
        });
        assert!(folder.join("threads.mine-1.json").exists());
        again.send(&ClientMsg::Shutdown {
            keep_sessions: true,
            end_unheld: false,
            expect: None,
        });
        again.wait_heard(|m| matches!(m, ServerMsg::Bye { .. }));
        assert_eq!(again.detach(), 0);
    }
}

/// How long a test reads a card before it presses one of its buttons, as a person does: a
/// card takes no press in the first 300 ms it stands (`DIALOG_ARM`, 0.39.2).
const READ: Duration = Duration::from_millis(400);

/// Presses the button the screen shows as `[label]`, in the middle of its first letter.
fn press_button(client: &mut Client, label: &str) {
    let button = format!("[{label}]");
    let (x, y) = client
        .text()
        .lines()
        .enumerate()
        .find_map(|(y, row)| {
            let (before, _) = row.split_once(button.as_str())?;
            Some((before.chars().count() as f32 + 1.5, y as f32 + 0.5))
        })
        .unwrap_or_else(|| panic!("no {button}:\n{}", client.text()));
    for kind in [cellix_wire::MouseKind::Left, cellix_wire::MouseKind::Up] {
        client.send(&ClientMsg::Input(Input::Mouse {
            steps: 1,
            kind,
            x,
            y,
            mods: Mods::default(),
        }));
    }
}

/// Two agents of the folder's team ask its broker, a real `cellix serve`, to start the same
/// name, each its own program, each from its own session as an agent does. Each is a card of
/// its own, numbered where the broker queued it, and the card's key crosses from the broker to
/// the window and comes back with the person's answer: Deny on the card in front refuses that
/// caller alone; the second's card then comes to the front, and Allow there starts the second
/// and only the second, with its own task. Neither is answered from a list, even by its key.
/// Under a name alone, the second card was lost behind the first, and an answer could reach the
/// wrong caller (codex-106's review of 0.39.2, 1; claude-5).
#[test]
#[cfg(unix)]
fn two_callers_for_one_name_through_the_broker_each_get_their_own_answer() {
    let place = Place::new();
    for who in ["alpha", "beta"] {
        let path = place.root.join(who);
        let script = format!(
            "#!/bin/sh\necho \"{who}-ready $*\"\nwhile IFS= read -r line; do echo \"{who}-got $line\"; done\n"
        );
        crate::test_program::write_program(&path, script).unwrap();
    }
    let mut client = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    client.wait_for("notes.txt");
    // The two agents that ask, each allowed to start as the person would. Told `ask WHO`, one
    // runs `cellix agent run` from its own session, as an agent does, and writes what it heard
    // beside the program.
    let asker = r#"echo "helper-ready-$$"
while IFS= read -r line; do
  case "$line" in
    ask\ *) who=${line#ask }; cellix agent run --name helper --task "task-$who" "$PWD/$who" > "$PWD/$who.out" 2>&1; echo "exit $?" >> "$PWD/$who.out" ;;
  esac
done"#;
    start_program(&mut client, &place, "one", asker);
    start_program(&mut client, &place, "two", asker);
    let ask = |by: &str, who: &str| {
        let line = format!("ask {who}");
        let sent = (place.cellix())
            .args(["agent", "send", by, &line])
            .output()
            .unwrap();
        assert!(sent.status.success(), "{sent:?}");
    };
    let heard = |who: &str| {
        let out = place.root.join(format!("{who}.out"));
        std::fs::read_to_string(out).unwrap_or_default()
    };
    ask("one", "alpha");
    client.wait_for("wants to start alpha");
    ask("two", "beta");
    // Both are asked: a row each, under keys of their own, and neither offers an answer.
    let queued = |m: &ServerMsg| match m {
        ServerMsg::Summary(s) => {
            (s.inbox.iter())
                .filter(|i| i.key.starts_with("start:helper#"))
                .count()
                == 2
        }
        _ => false,
    };
    let ServerMsg::Summary(summary) = client.wait_heard(queued) else {
        unreachable!()
    };
    let keys: Vec<String> = (summary.inbox.iter())
        .filter(|i| i.key.starts_with("start:helper#"))
        .map(|i| i.key.clone())
        .collect();
    assert_ne!(keys[0], keys[1], "a key each");
    assert!(summary.inbox.iter().all(|i| !i.answerable), "{summary:?}");
    // An Answer from a list, as an older window would send, answers neither.
    for key in &keys {
        let answer = WireCommand::Answer {
            key: key.clone(),
            allow: true,
        };
        client.send(&ClientMsg::Command(answer));
    }
    let read = || {
        let out = (place.cellix())
            .args(["agent", "read", "helper"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
    };
    // The first's card is still in front, and nothing has started.
    std::thread::sleep(READ);
    client.wait_for("wants to start alpha");
    assert!(
        !read().contains("-ready"),
        "started from a list: {}",
        read()
    );
    // Deny on it refuses the first caller alone.
    press_button(&mut client, "Deny");
    wait_until("the first never heard", || heard("alpha").contains("exit "));
    assert!(!heard("alpha").contains("exit 0"), "{}", heard("alpha"));
    // The second's card comes to the front, its own: Allow there starts the second.
    client.wait_for("wants to start beta");
    std::thread::sleep(READ);
    // What the window shows is still the second's.
    client.wait_for("wants to start beta");
    press_button(&mut client, "Allow");
    wait_until("the second never heard", || heard("beta").contains("exit "));
    assert!(heard("beta").contains("exit 0"), "{}", heard("beta"));
    wait_until("the second never started", || read().contains("beta-"));
    wait_until("the second never had its task", || {
        read().contains("task-beta")
    });
    let said = read();
    assert!(!said.contains("alpha"), "the first started: {said}");
    client.wait_gone("wants to start");
    // Stopped as a person stops it, by what it was listed as: a stop that names nothing is
    // refused (#107).
    let folder = place.root.display().to_string();
    let stopped = server(&place, &["stop", &folder, "--yes"]);
    assert!(stopped.status.success(), "{stopped:?}");
    client.wait_heard(|m| matches!(m, ServerMsg::Bye { .. }));
    assert_eq!(client.detach(), 0);
}

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../test_env.rs"]
mod test_env;

/// Presses the first `[Allow]` on the screen, as a person allows an agent's start.
fn press_allow(client: &mut Client) {
    client.wait_for("[Allow]");
    std::thread::sleep(READ);
    let (x, y) = client
        .text()
        .lines()
        .enumerate()
        .find_map(|(y, row)| {
            let (before, _) = row.split_once("[Allow]")?;
            Some((before.chars().count() as f32 + 3.5, y as f32 + 0.5))
        })
        .unwrap();
    press(client, x, y);
}

/// A left press and its release at `(x, y)`, in cells.
fn press(client: &mut Client, x: f32, y: f32) {
    for kind in [cellix_wire::MouseKind::Left, cellix_wire::MouseKind::Up] {
        client.send(&ClientMsg::Input(Input::Mouse {
            steps: 1,
            kind,
            x,
            y,
            mods: Mods::default(),
        }));
    }
}

/// Runs a command of the palette by its words, as a person does with F1.
fn run_command(client: &mut Client, words: &str) {
    client.send(&ClientMsg::Input(Input::Key {
        key: Key::F(1),
        mods: Mods::default(),
        repeat: false,
    }));
    std::thread::sleep(READ);
    for c in words.chars() {
        client.key(c);
    }
    client.wait_for(words);
    client.send(&ClientMsg::Input(Input::Key {
        key: Key::Enter,
        mods: Mods::default(),
        repeat: false,
    }));
    std::thread::sleep(READ);
}

/// What `cellix agent read name` gives.
fn agent_read(place: &Place, name: &str) -> String {
    let out = place
        .cellix()
        .args(["agent", "read", name])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).to_string()
}

/// On a failure, the folder's server stopped and the helper ended, so a failed run leaves no
/// host behind it, as the guard requires.
struct EndsOnFailure<'a>(&'a Place, Option<u32>);

impl Drop for EndsOnFailure<'_> {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            return;
        }
        let folder = dunce::canonicalize(&self.0.root).unwrap_or_else(|_| self.0.root.clone());
        let _ = server(self.0, &["stop", &folder.display().to_string(), "--yes"]);
        if let Some(pid) = self.1 {
            let _ = std::process::Command::new("kill")
                .arg(pid.to_string())
                .status();
        }
    }
}

/// The Agents list as the person had it after a restart (#199): an agent another agent started
/// to outlive it, its starter gone, held through a restart of the server, and the list in front
/// in the maximized side pane as its only other tab. A press on its row opens it where it can
/// be read and typed to: its words show, and what's typed reaches it.
#[test]
fn pty_an_outliving_helpers_row_opens_it_after_its_starter_and_the_server_have_gone() {
    let place = Place::new();
    let folder = dunce::canonicalize(&place.root).unwrap();
    let cellix = env!("CARGO_BIN_EXE_cellix");
    let mut ends = EndsOnFailure(&place, None);
    let mut client = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    // The lead starts the helper, made to outlive it, when told, and ends when told again. The
    // helper says how it is as an agent's hooks would (OSC 7501).
    let kid = r#"echo "kid-ready-$$"; printf '\033]7501;state=working\007'; while IFS= read -r l; do echo "kid-heard-$l"; done"#;
    let lead = format!(
        r#"echo "helper-ready-$$"
read -r line
'{cellix}' agent run --outlive-parent --name kid sh -c '{kid}' > "$PWD/kid.out" 2>&1 &
read -r line
exit 0"#,
        kid = kid.replace('\'', r"'\''"),
    );
    start_program(&mut client, &place, "lead", &lead);
    let tell = |words: &str| {
        let out = place
            .cellix()
            .args(["agent", "send", "lead", words])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    // The lead's own card gone first, so the press is on the kid's.
    client.wait_gone("[Allow]");
    tell("start");
    press_allow(&mut client);
    let deadline = Instant::now() + WAIT;
    while !agent_read(&place, "kid").contains("kid-ready") {
        let said = std::fs::read_to_string(place.root.join("kid.out")).unwrap_or_default();
        assert!(
            Instant::now() < deadline,
            "the kid never started; its start said {said:?}; the lead shows {:?}; the window:\n{}",
            agent_read(&place, "lead"),
            client.text()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let pid: u32 = agent_read(&place, "kid")
        .split_once("kid-ready-")
        .unwrap()
        .1
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .unwrap()
        .parse()
        .unwrap();
    ends.1 = Some(pid);
    // Its starter ends; the helper runs on.
    tell("end");
    wait_until("the lead never ended", || {
        !agent_read(&place, "lead").contains("helper-ready") || !alive_named(&place, "lead")
    });
    assert!(alive(pid), "the helper ran on past its starter");

    // The server restarts, and a window comes back with the list in front, the pane maximized.
    let restarted = server(&place, &["restart", &folder.display().to_string()]);
    assert!(restarted.status.success(), "{restarted:?}");
    client.wait_heard(|m| {
        matches!(
            m,
            ServerMsg::Bye {
                reason: cellix_wire::ByeReason::Upgrading
            }
        )
    });
    assert_eq!(client.detach(), 0);
    let mut again = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    // Its tab, if it has one, shows it; the workspace has no file to reopen.
    again.wait_for("kid kept running");
    run_command(&mut again, "List Agents");
    run_command(&mut again, "Toggle Maximized Side Pane");
    wait_until("the helper never came back", || alive(pid));
    // The list in front, the helper's own screen isn't shown, and the pane maximized: the
    // Explorer, which lists the lead's "kid.out", is gone.
    again.wait_gone("kid-ready");
    again.wait_for("WORKING");
    again.wait_gone("kid.out");
    // The palette closed and the pane over the welcome page, which says "kid is running" and
    // that the person works on a file "together" with it (the list's own foot says "Click a
    // file on the left" too).
    again.wait_gone("Toggle Maximized");
    again.wait_gone("work on it together");
    // Its row, by the words the screen has there: below the tab row, and not the line at
    // the foot that says it ran on.
    let deadline = Instant::now() + WAIT;
    let row = loop {
        let text = again.text();
        let found = text.lines().enumerate().skip(2).find_map(|(y, line)| {
            // The word itself, not "kid.out" or the line that says it ran on.
            let word = line.split_whitespace().any(|w| w == "kid");
            let at = line
                .find(" kid")
                .filter(|_| word && !line.contains("kept running"))?
                + 1;
            Some((line[..at].chars().count() as f32 + 1.5, y as f32 + 0.5))
        });
        if let Some(found) = found {
            break (found, text);
        }
        assert!(Instant::now() < deadline, "no row for the helper:\n{text}");
        if let Err(why) = again.receive(deadline.saturating_duration_since(Instant::now())) {
            panic!("no row for the helper: {why}\n{text}");
        }
    };
    let (row, searched) = row;
    press(&mut again, row.0, row.1);
    // It shows, where it can be read...
    let deadline = Instant::now() + WAIT;
    while !again.text().contains("kid-ready") {
        if Instant::now() >= deadline {
            let listed = place.cellix().args(["agent", "ls"]).output().unwrap();
            panic!(
                "a press on its row at {row:?} opened nothing; agent ls says {}; the window it was \
                 found on:\n{searched}\nthe window now:\n{}",
                String::from_utf8_lossy(&listed.stdout),
                again.text()
            );
        }
        again.receive_quietly(Duration::from_millis(200));
    }
    // ... and typed to.
    for c in "ping".chars() {
        again.key(c);
    }
    again.send(&ClientMsg::Input(Input::Key {
        key: Key::Enter,
        mods: Mods::default(),
        repeat: false,
    }));
    again.wait_for("kid-heard-ping");
    assert_eq!(again.detach(), 0);
    stop_server(&place, pid);
}

/// Whether `cellix agent ls` still lists `name` as running.
fn alive_named(place: &Place, name: &str) -> bool {
    let out = place.cellix().args(["agent", "ls"]).output().unwrap();
    let listed: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    listed.as_array().is_some_and(|all| {
        all.iter()
            .any(|a| a["name"] == name && a["state"] != "exited")
    })
}

/// A folder's or a file's permissions, as `ls` shows them in octal.
fn mode_of(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// Cellix's own folders for `place`: its cache, data and config.
fn cellix_folders(place: &Place) -> [PathBuf; 3] {
    [
        place.cache().join("cellix"),
        place.home.join(".local/share/cellix"),
        place.home.join(".config/cellix"),
    ]
}

/// A server for `place` that has kept an edit: the tabs and edits are on disk.
fn a_server_keeping_an_edit(place: &Place) -> Client {
    let mut client = Client::attach(place, &[], &[], cellix_wire::MAJOR);
    client.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    type_into_notes(&mut client, place, "zz");
    wait_until("the tick never kept the edit", || {
        std::fs::read_to_string(place.state()).is_ok_and(|s| s.contains("zzone"))
    });
    client
}

/// Ends `place`'s server and waits for its process to go: found through its socket, as `server
/// ls` lists none whose cache is reached through a link.
fn end_server(place: &Place, client: Client) {
    let pid = cellix_agent::route::socket_peer(&socket_of(place), Duration::from_secs(5))
        .unwrap()
        .expect("the server's process");
    // SAFETY: a signal to the server this test started, which its socket names.
    unsafe { libc::kill(pid as i32, libc::SIGTERM) };
    wait_until("the server outlived its signal", || !alive(pid));
    drop(client);
}

/// Cellix's cache, data and config folders are the person's alone from a fresh start, under the
/// usual umask of 022, whichever of its writers comes first: on a Mac the home is open to every
/// account in the staff group, and a figure built from their paper, or a command line, was
/// readable by the machine's other accounts (0.40.1).
#[test]
fn a_fresh_start_keeps_cellixs_folders_to_the_person() {
    // SAFETY: umask only sets this process's mask, which its children start with.
    unsafe { libc::umask(0o022) };
    let place = Place::new();
    // As on a person's machine: the folders XDG names are there, Cellix's in them aren't.
    for parent in [".local/share", ".config"] {
        std::fs::create_dir_all(place.home.join(parent)).unwrap();
    }
    let client = a_server_keeping_an_edit(&place);
    for folder in cellix_folders(&place) {
        assert_eq!(mode_of(&folder), 0o700, "{}", folder.display());
    }
    let sessions = place.cache().join("cellix/sessions");
    assert_eq!(mode_of(&sessions), 0o700, "sessions");
    assert_eq!(
        mode_of(place.state().parent().unwrap()),
        0o700,
        "the folder's own"
    );
    assert_eq!(mode_of(&place.state()), 0o600, "the kept edits");
    end_server(&place, client);
}

/// Cellix's folders already there open to others, as earlier versions made them, are closed at
/// the next start, and so is the sessions folder in the cache as the edits are kept in it
/// (0.40.1).
#[test]
fn cellixs_folders_left_open_by_an_earlier_version_are_closed_at_start() {
    use std::os::unix::fs::PermissionsExt;
    // SAFETY: as above.
    unsafe { libc::umask(0o022) };
    let place = Place::new();
    let sessions = place.cache().join("cellix/sessions");
    let open = cellix_folders(&place).into_iter().chain([sessions.clone()]);
    for folder in open {
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let client = a_server_keeping_an_edit(&place);
    for folder in cellix_folders(&place) {
        assert_eq!(mode_of(&folder), 0o700, "{}", folder.display());
    }
    assert_eq!(mode_of(&sessions), 0o700, "sessions");
    end_server(&place, client);
}

/// A cache folder the person made a link to another place is theirs to have: Cellix changes
/// nothing through it, and keeps the edits there as before (0.40.1).
#[test]
fn a_linked_cache_folder_is_left_as_it_is() {
    use std::os::unix::fs::PermissionsExt;
    // SAFETY: as above.
    unsafe { libc::umask(0o022) };
    let place = Place::new();
    let elsewhere = place.home.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::create_dir_all(place.cache()).unwrap();
    std::os::unix::fs::symlink(&elsewhere, place.cache().join("cellix")).unwrap();
    let client = a_server_keeping_an_edit(&place);
    assert_eq!(mode_of(&elsewhere), 0o755, "changed through the link");
    let link = std::fs::symlink_metadata(place.cache().join("cellix")).unwrap();
    assert!(link.file_type().is_symlink(), "the link was replaced");
    end_server(&place, client);
}

/// A server that runs while its sockets' folder came open to others is still reached where they
/// can only look in, as no other account can have put a socket there. Where they can write to
/// it, it isn't asked, and what's wrong and what to do is said, never that no server runs; a
/// window closes the folder and goes on (0.40.1, claude-1's question on upgrading).
#[test]
fn a_server_whose_sockets_folder_came_open_is_reached_or_what_to_do_is_said() {
    use std::os::unix::fs::PermissionsExt;
    let place = Place::new();
    let mut client = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    client.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    let pid = server_ls(&place)[0]["pid"].clone();
    let socket = place.socket();
    let sockets = socket.parent().unwrap();
    let open = |mode| {
        std::fs::set_permissions(sockets, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    let folder = dunce::canonicalize(&place.root).unwrap();
    let folder = folder.display().to_string();

    open(0o755);
    assert_eq!(server_ls(&place)[0]["pid"], pid, "one others can look into");

    open(0o777);
    let close = format!("chmod 700 {}", sockets.display());
    let ls = server(&place, &["ls"]);
    let said = String::from_utf8_lossy(&ls.stdout).into_owned();
    assert!(said.contains(&close), "{said}");
    let stop = server(&place, &["stop", &folder, "--yes"]);
    let said = String::from_utf8_lossy(&stop.stderr).into_owned();
    assert_eq!(stop.status.code(), Some(1), "{said}");
    assert!(said.contains(&close), "{said}");
    assert!(!said.contains("no workspace server"), "{said}");

    // Nor is it taken for one that hangs, by who holds its socket, which here could be anyone.
    let restart = server(&place, &["restart", &folder]);
    let said = String::from_utf8_lossy(&restart.stderr).into_owned();
    assert_eq!(restart.status.code(), Some(1), "{said}");
    assert!(said.contains(&close), "{said}");

    // A window closes the folder, this user's own, and reaches the same server.
    let mut second = Client::attach(&place, &[], &[], cellix_wire::MAJOR);
    second.wait_heard(|m| matches!(m, ServerMsg::Welcome(_)));
    let mode = std::fs::metadata(sockets).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    assert_eq!(server_ls(&place)[0]["pid"], pid);
    drop(second);
    end_server(&place, client);
}

/// Where something that isn't this user's folder stands where the sockets go, a window says so
/// at once, with what to do, rather than start a server that could never answer (0.40.1).
#[test]
fn a_window_whose_sockets_folder_is_not_the_persons_says_what_to_do() {
    let place = Place::new();
    let elsewhere = place.tmp.join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    let socket = place.socket();
    std::os::unix::fs::symlink(&elsewhere, socket.parent().unwrap()).unwrap();
    let mut bridge = place
        .cellix()
        .args(["attach", "--stdio"])
        .arg(&place.root)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = bridge.stdin.take().unwrap();
    let hello = hello_minor((100, 30), cellix_wire::MAJOR, cellix_wire::MINOR);
    cellix_wire::write(&mut input, &hello, false).unwrap();
    input.flush().unwrap();
    let output = bridge.wait_with_output().unwrap();
    drop(input);
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(!output.status.success(), "{said}");
    // The word Desktop reads, then the person's.
    assert!(said.contains("cellix;1;permission"), "{said}");
    assert!(said.contains("TMPDIR"), "{said}");
    assert!(std::fs::read_dir(&elsewhere).unwrap().next().is_none());
}
