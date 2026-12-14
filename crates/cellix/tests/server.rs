//! A workspace server in its own process, driven through the public protocol.

#![cfg(unix)]

use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use std::time::{Duration, Instant};

use cellix_wire::{Caps, ClientKind, ClientMsg, Display, Hello, ServerMsg};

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

    fn cellix(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cellix"));
        command
            .current_dir(&self.root)
            .env("HOME", &self.home)
            .env("TMPDIR", &self.tmp)
            .env("XDG_CONFIG_HOME", self.home.join(".config"))
            .env("XDG_CACHE_HOME", self.home.join(".cache"))
            .env("XDG_DATA_HOME", self.home.join(".local/share"))
            .env("SHELL", "/bin/sh")
            // Never launchd's: a test's server is its own session's.
            .env("CELLIX_APART", "session")
            .env_remove("CELLIX_WIRE_MAJOR_FOR_TEST")
            .env_remove("CELLIX_AGENT")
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
}

fn hello(size: (u16, u16), major: u16) -> ClientMsg {
    ClientMsg::Hello(Hello {
        major,
        minor: cellix_wire::MINOR,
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
        let start = Instant::now();
        let mut child = place
            .cellix()
            .arg(name)
            .arg(&place.root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let spawned = start.elapsed();
        let open = || {
            let stream = UnixStream::connect(place.socket()).unwrap();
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
