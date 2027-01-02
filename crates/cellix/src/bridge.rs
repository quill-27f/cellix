//! `cellix attach --stdio [--armor] [--runtime TOKEN] [--theme dark|light|auto] FOLDER`: the
//! bridge Desktop talks to a workspace's server through, run as a child here, over SSH or on a
//! Vitrine console. It finds the folder's server as a terminal client does, starting one if
//! none runs (never with `--runtime`, which reaches that server or none), and copies frames
//! both ways. Nothing but frames goes to stdout.
//!
//! It exits 0 once detached, 78 where the folder or the identity asked for is gone, and 75
//! where the server refused it for its version, saying the server's version on stderr as
//! `cellix: server 0.37.0 major 1`. With `--armor` each frame is a line of base64 both ways,
//! and a terminal it's on is put in raw mode, so a console passes it untouched.

use std::io::{self, Write};
use std::path::PathBuf;

/// Exit codes, as Desktop reads them.
pub const DETACHED: u8 = 0;
pub const GONE: u8 = 78;
pub const REFUSED: u8 = 75;
pub const FAILED: u8 = 1;

/// Only an attempt to rejoin a specific server can lose that server.
/// Keep diagnostics on the wire to fixed words: never pass through guest
/// paths, terminal contents or other untrusted text.
pub fn startup_failure(kind: io::ErrorKind, attaching: bool) -> &'static str {
    use io::ErrorKind::*;
    match kind {
        InvalidData if attaching => "mismatch",
        NotFound | ConnectionRefused if attaching => "missing",
        PermissionDenied => "permission",
        AddrInUse => "older-broker",
        NotFound | NotADirectory | ConnectionRefused | ConnectionReset | TimedOut
        | AddrNotAvailable => "server-socket",
        BrokenPipe | NotConnected => "disconnected",
        _ => "startup",
    }
}

/// Says why on stderr as Desktop reads it and gives the exit code.
fn gone(word: &str) -> u8 {
    eprint!("\x1b]777;cellix;1;{word}\x1b\\");
    GONE
}

/// What the command line asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub armor: bool,
    pub runtime: Option<String>,
    pub theme: Option<String>,
    pub folder: PathBuf,
}

/// The words after `attach --stdio`, or None where they don't make a command.
pub fn parse(words: &[&str]) -> Option<Args> {
    let mut args = Args::default();
    let mut folder = None;
    let mut words = words.iter();
    while let Some(word) = words.next() {
        match *word {
            "--armor" => args.armor = true,
            "--runtime" => {
                let id = words.next()?;
                if id.len() != 32 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
                    return None;
                }
                args.runtime = Some((*id).to_string());
            }
            "--theme" => {
                let theme = words.next()?;
                if !matches!(*theme, "dark" | "light" | "auto") {
                    return None;
                }
                args.theme = Some((*theme).to_string());
            }
            path if folder.is_none() && !path.starts_with("--") => folder = Some(path),
            _ => return None,
        }
    }
    args.folder = PathBuf::from(folder?);
    Some(args)
}

/// What the stream's end means for the exit code, from the server's first answer.
fn ending(said: &cellix_wire::ServerMsg) -> Option<u8> {
    use cellix_wire::{RefuseReason, ServerMsg};
    match said {
        ServerMsg::Refused(refused) => match refused.reason {
            RefuseReason::WrongRuntime => Some(gone("mismatch")),
            RefuseReason::TooOld | RefuseReason::TooNew => {
                eprintln!("cellix: server {} major {}", refused.version, refused.major);
                Some(REFUSED)
            }
            _ => Some(FAILED),
        },
        _ => None,
    }
}

/// The command line and the greeting must identify the same workspace. Either
/// can pin a runtime, in which case a missing server must never be replaced.
fn greeting(frame: Vec<u8>, args: &Args) -> Result<(Vec<u8>, Option<String>), u8> {
    use cellix_wire::{ClientMsg, Incoming};
    let Ok(Incoming::Msg(payload)) = cellix_wire::read(&mut &frame[..]) else {
        return Err(FAILED);
    };
    let Ok(ClientMsg::Hello(mut hello)) = cellix_wire::decode::<ClientMsg>(&payload) else {
        return Err(FAILED);
    };
    if let (Some(a), Some(b)) = (&args.runtime, &hello.runtime)
        && a != b
    {
        return Err(gone("mismatch"));
    }
    let runtime = hello.runtime.clone().or_else(|| args.runtime.clone());
    if runtime == hello.runtime && (args.theme.is_none() || hello.display.theme.is_some()) {
        return Ok((frame, runtime));
    }
    hello.runtime.clone_from(&runtime);
    if hello.display.theme.is_none() {
        hello.display.theme.clone_from(&args.theme);
    }
    let mut out = Vec::new();
    cellix_wire::write(&mut out, &ClientMsg::Hello(hello), false).map_err(|_| FAILED)?;
    Ok((out, runtime))
}

/// Puts the terminal on stdin in raw mode while it lives, if stdin is one.
#[cfg(unix)]
struct Raw(Option<libc::termios>);

#[cfg(unix)]
impl Raw {
    fn start() -> Self {
        use std::io::IsTerminal;
        if !io::stdin().is_terminal() {
            return Self(None);
        }
        // SAFETY: termios is plain data; tcgetattr fills it for a descriptor that's a
        // terminal, and cfmakeraw only changes its flags.
        unsafe {
            let mut was: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(libc::STDIN_FILENO, &mut was) != 0 {
                return Self(None);
            }
            let mut raw = was;
            libc::cfmakeraw(&mut raw);
            if libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &raw) != 0 {
                return Self(None);
            }
            Self(Some(was))
        }
    }
}

#[cfg(unix)]
impl Drop for Raw {
    fn drop(&mut self) {
        if let Some(was) = &self.0 {
            // SAFETY: puts back what tcgetattr read from the same descriptor.
            unsafe {
                libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, was);
            }
        }
    }
}

/// Runs the bridge, and gives its exit code.
pub fn run(args: &Args) -> u8 {
    use std::io::{BufReader, Read};

    use cellix_wire::armor;

    let root = match dunce::canonicalize(&args.folder) {
        Ok(root) => root,
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => return gone("permission"),
        Err(_) => return gone("folder-missing"),
    };
    if !root.is_dir() {
        return gone("folder-missing");
    }
    #[cfg(unix)]
    let _raw = Raw::start();
    let mut input: Box<dyn Read + Send> = if args.armor {
        Box::new(armor::Reader::new(BufReader::new(io::stdin())))
    } else {
        Box::new(io::stdin())
    };
    let output: Box<dyn Write + Send> = if args.armor {
        Box::new(armor::Writer::new(io::stdout()))
    } else {
        Box::new(io::stdout())
    };
    // The client speaks first: its hello says who it is and which server it wants.
    let hello = match crate::server::read_raw(&mut input) {
        Ok(Some(frame)) => frame,
        Ok(None) => return DETACHED,
        Err(_) => return FAILED,
    };
    let (hello, runtime) = match greeting(hello, args) {
        Ok(pair) => pair,
        Err(code) => return code,
    };
    #[cfg(unix)]
    {
        relay(&root, input, output, hello, runtime.as_deref(), args.armor)
    }
    #[cfg(not(unix))]
    {
        in_process(&root, input, output, hello, runtime.as_deref())
    }
}

/// Whether the progress marker may be printed beside this stream: not where it is armored.
#[cfg(unix)]
fn starting_marker(armor: bool) -> bool {
    !armor
}

#[cfg(unix)]
fn relay(
    root: &std::path::Path,
    mut input: Box<dyn io::Read + Send>,
    mut output: Box<dyn Write + Send>,
    hello: Vec<u8>,
    runtime: Option<&str>,
    armor: bool,
) -> u8 {
    use std::io::BufReader;
    // Desktop shows that the workspace's server is starting when it takes a moment.
    // Not into a stream of armored lines: a console's PTY carries this and the Welcome, which
    // would follow it on one line and not be read as armor.
    let starting = || {
        if starting_marker(armor) {
            eprint!("\x1b]777;cellix;1;starting\x1b\\");
        }
    };
    let reached = match crate::server::reach_saying(root, &hello, runtime, starting) {
        Ok(reached) => reached,
        Err(e) if runtime.is_some() && e.kind() == io::ErrorKind::NotFound => {
            return gone("mismatch");
        }
        Err(e) => {
            let reason = startup_failure(e.kind(), runtime.is_some());
            eprintln!("\x1b]777;cellix;1;{reason}\x1b\\cellix: {e}");
            return FAILED;
        }
    };
    let code = ending(&reached.said).unwrap_or(DETACHED);
    std::thread::spawn(crate::cargo_copy::bring_up);
    if output
        .write_all(&reached.answer)
        .and_then(|()| output.flush())
        .is_err()
    {
        return code;
    }
    // A version refusal still accepts a request to restart the server. An
    // identity mismatch must never forward input to a different workspace.
    if code == GONE || code == FAILED {
        return code;
    }
    let socket = reached.socket;
    let Ok(mut up) = socket.try_clone() else {
        return FAILED;
    };
    // Up: the client's frames to the server, till the client goes; then the server hears
    // it went.
    std::thread::spawn(move || {
        while let Ok(Some(frame)) = crate::server::read_raw(&mut input) {
            if up.write_all(&frame).and_then(|()| up.flush()).is_err() {
                break;
            }
        }
        let _ = up.shutdown(std::net::Shutdown::Write);
    });
    // Down: the server's frames to the client, one write each, till the server closes.
    let mut down = BufReader::new(socket);
    while let Ok(Some(frame)) = crate::server::read_raw(&mut down) {
        if output
            .write_all(&frame)
            .and_then(|()| output.flush())
            .is_err()
        {
            break;
        }
    }
    code
}

/// On Windows there's no server apart from its clients yet: the bridge runs the workspace
/// itself and speaks the protocol on stdio, and the workspace ends with it.
#[cfg(not(unix))]
fn in_process(
    root: &std::path::Path,
    input: Box<dyn io::Read + Send>,
    mut output: Box<dyn Write + Send>,
    hello: Vec<u8>,
    runtime: Option<&str>,
) -> u8 {
    use cellix_wire::{ClientMsg, Incoming, ServerMsg, Stream, StreamOptions};
    use std::io::Read;
    use std::time::{Duration, Instant};

    if runtime.is_some() {
        return gone("mismatch");
    }
    let Ok(Incoming::Msg(payload)) = cellix_wire::read(&mut &hello[..]) else {
        return FAILED;
    };
    let Ok(ClientMsg::Hello(asked)) = cellix_wire::decode::<ClientMsg>(&payload) else {
        return FAILED;
    };
    if let Err(refusal) = crate::server::answer(&asked, "") {
        let reply = ServerMsg::Refused(refusal);
        let _ = cellix_wire::write(&mut output, &reply, false);
        let _ = output.flush();
        return ending(&reply).unwrap_or(FAILED);
    }
    let mut app = crate::App::new(root.to_path_buf(), (80, 24));
    app.restore_state();
    let server = cellix_agent::start(root, app.comments.clone()).ok();
    if server.is_some() {
        app.restore_unsent();
    }
    app.rejoin_sessions();
    let mut core = crate::server::Core::new(app, server);
    let conn = Stream::<ServerMsg, ClientMsg>::new(
        io::Cursor::new(hello).chain(input),
        output,
        StreamOptions::default(),
    );
    if core.connect(Box::new(conn)).is_err() {
        return FAILED;
    }
    let mut tried = None;
    loop {
        if core.step(Instant::now()).ended {
            return DETACHED;
        }
        // It ends only once what it holds is on disk, as every server does (Codex's third look
        // at #107, 1); until then it tries again, at most once a second.
        if core.clients() == 0 && !core.greeting_pending() {
            let due = tried.is_none_or(|at: Instant| at.elapsed() >= Duration::from_secs(1));
            if due {
                tried = Some(Instant::now());
                if core.leave(true, cellix_wire::ByeReason::Shutdown).is_ok() {
                    return DETACHED;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(8));
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    #[test]
    fn an_armored_stream_never_gets_the_progress_marker() {
        // The console's PTY carries it and the Welcome together, which the armor reader
        // would pass over as a line that does not begin with its prefix.
        assert!(!starting_marker(true));
        assert!(starting_marker(false));
    }

    use super::*;

    #[test]
    fn the_bridge_merges_the_target_and_theme_into_the_clients_hello() {
        use cellix_wire::{ClientKind, ClientMsg, Hello, Incoming};
        let id = "b".repeat(32);
        let args = parse(&["--runtime", &id, "--theme", "light", "/x"]).unwrap();
        let encode = |runtime| {
            let msg = ClientMsg::Hello(Hello {
                major: cellix_wire::MAJOR,
                minor: cellix_wire::MINOR,
                version: "client".into(),
                client: ClientKind::Desktop,
                runtime,
                display: Default::default(),
                caps: Default::default(),
            });
            let mut out = Vec::new();
            cellix_wire::write(&mut out, &msg, false).unwrap();
            out
        };
        let (frame, target) = greeting(encode(None), &args).unwrap();
        assert_eq!(target, Some(id));
        let Incoming::Msg(bytes) = cellix_wire::read(&mut &frame[..]).unwrap() else {
            panic!("hello frame")
        };
        let ClientMsg::Hello(hello) = cellix_wire::decode(&bytes).unwrap() else {
            panic!("hello")
        };
        assert_eq!(hello.runtime, target);
        assert_eq!(hello.display.theme.as_deref(), Some("light"));
        assert_eq!(hello.client, ClientKind::Desktop);
        assert_eq!(greeting(encode(Some("c".repeat(32))), &args), Err(GONE));
        assert_eq!(greeting(vec![0; 5], &args), Err(FAILED));
    }

    #[test]
    fn the_command_line_takes_its_flags_in_any_order() {
        let id = "a".repeat(32);
        let args = parse(&["--armor", "--runtime", &id, "--theme", "dark", "/x"]).unwrap();
        assert_eq!(
            args,
            Args {
                armor: true,
                runtime: Some(id.clone()),
                theme: Some("dark".into()),
                folder: PathBuf::from("/x"),
            }
        );
        assert_eq!(parse(&["/x"]).unwrap().folder, PathBuf::from("/x"));
        assert_eq!(parse(&["--runtime", "short", "/x"]), None);
        assert_eq!(parse(&["--theme", "blue", "/x"]), None);
        assert_eq!(parse(&["/x", "/y"]), None);
        assert_eq!(parse(&[]), None);
    }
}
