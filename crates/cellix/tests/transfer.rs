//! Kitty's file transfer, driven through the real binary on a PTY: a simulated terminal on the
//! other end answers OSC 5113 as kitty does, and writes the file it receives to a folder of its
//! own, built only from the packets that crossed the tty. The remote file and that local folder
//! are separate: a copy here would prove nothing, so the bytes are taken from the packets.

#[cfg(unix)]
#[path = "support/signal.rs"]
mod signal;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use portable_pty::{CommandBuilder, PtySize, native_pty_system};

const WAIT: Duration = Duration::from_secs(60);
const ID: &str = "cellix";
/// Where the simulated terminal's machine has its home, as a Mac names it: a path there isn't
/// one on the machine Cellix runs on, as over SSH, and the terminal reads it from `local`.
const THEIR_HOME: &str = "/Users/nobody-here/";

type Input = Arc<Mutex<Box<dyn Write + Send>>>;
type Screen = Arc<Mutex<vt100::Parser>>;

/// What the simulated terminal does with a transfer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Accept,
    Deny,
    Cancel,
    /// Answer a receive: list the asked-for file and stream its bytes.
    Receive,
    /// Answer a receive, then fail the read with EIO before any byte.
    ReceiveFail,
}

/// What crossed the tty, for the test to check.
#[derive(Default)]
struct Seen {
    packets: Vec<String>,
    /// The name and bytes rebuilt from the packets, never read from the remote file.
    name: Option<String>,
    bytes: Vec<u8>,
    written: Option<PathBuf>,
    cancelled: bool,
    /// Everything Cellix wrote, for what never shows on screen, such as a clipboard read.
    raw: Vec<u8>,
}

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn text(raw: &str) -> String {
    base64::engine::general_purpose::STANDARD
        .decode(raw)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_else(|| raw.to_string())
}

fn fields(body: &str) -> std::collections::HashMap<String, String> {
    body.split(';')
        .filter_map(|part| part.split_once('='))
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

/// Answers a status as the terminal does.
fn status(input: &Input, state: &str) {
    let packet = format!(
        "\x1b]5113;ac=status;id={ID};st={}\x1b\\",
        b64(state.as_bytes())
    );
    let mut input = input.lock().unwrap();
    let _ = input
        .write_all(packet.as_bytes())
        .and_then(|()| input.flush());
}

type Child = Box<dyn portable_pty::Child + Send + Sync>;
type Shared<T> = Arc<Mutex<T>>;
type Started = (Child, Shared<Seen>, Screen, Input, portable_pty::PtyPair);

/// Starts Cellix over SSH, as the environment says, in a kitty that has paste events (the
/// Kitty clipboard protocol, mode 5522), on the files `args` name.
fn start_pasting(remote: &Path, local: &Path, mode: Mode, args: &[&str], state: bool) -> Started {
    start_drawn(remote, local, mode, args, true, state)
}

/// Starts Cellix in a PTY whose other end is a kitty-like terminal, with `local` where the
/// terminal puts what it receives; with `state`, in a window drawn from data.
fn start_drawn(
    remote: &Path,
    local: &Path,
    mode: Mode,
    args: &[&str],
    ssh: bool,
    state: bool,
) -> Started {
    let pty = native_pty_system()
        .openpty(PtySize {
            rows: 30,
            cols: 100,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_cellix"));
    command.cwd(remote);
    command.args(args);
    command.env("TERM", "xterm-kitty");
    command.env("CELLIX_STATE", if state { "on" } else { "off" });
    if ssh {
        command.env("SSH_CONNECTION", "10.0.0.1 50000 10.0.0.2 22");
    } else {
        command.env_remove("SSH_CONNECTION");
        command.env_remove("SSH_TTY");
    }
    command.env("SHELL", "/bin/sh");
    // Personal Compass notifications alter the space available for transfer status.
    command.env("HOME", local);
    command.env("XDG_CONFIG_HOME", local.join("config"));
    command.env("XDG_CACHE_HOME", local.join("cache"));
    let child = pty.slave.spawn_command(command).unwrap();
    let mut reader = pty.master.try_clone_reader().unwrap();
    let input: Input = Arc::new(Mutex::new(pty.master.take_writer().unwrap()));
    let parser = Arc::new(Mutex::new(vt100::Parser::new(30, 100, 0)));
    let seen = Arc::new(Mutex::new(Seen::default()));
    let input_w = Arc::clone(&input);
    let parser_w = Arc::clone(&parser);
    let seen_w = Arc::clone(&seen);
    let local = local.to_path_buf();
    std::thread::spawn(move || {
        let mut buffer: Vec<u8> = Vec::new();
        let mut asking: Option<(String, Vec<u8>)> = None;
        let mut buf = [0u8; 8192];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            let read = &buf[..n];
            seen_w.lock().unwrap().raw.extend_from_slice(read);
            // The terminal's start-up answers: its colour and attributes, and a cursor place.
            // Over SSH it's one with paste events, and says so before its attributes.
            if read.windows(5).any(|w| w == b"]11;?") {
                let paste_events: &[u8] = if ssh { b"\x1b[?5522;2$y" } else { b"" };
                let mut input = input_w.lock().unwrap();
                let _ = input
                    .write_all(b"\x1b]11;rgb:0000/0000/0000\x1b\\")
                    .and_then(|()| input.write_all(paste_events))
                    .and_then(|()| input.write_all(b"\x1b[?62c"))
                    .and_then(|()| input.flush());
            }
            if read.windows(4).any(|w| w == b"\x1b[6n") {
                let mut input = input_w.lock().unwrap();
                let _ = input.write_all(b"\x1b[1;1R").and_then(|()| input.flush());
            }
            parser_w.lock().unwrap().process(read);
            buffer.extend_from_slice(read);
            while let Some(start) = find(&buffer, b"\x1b]5113;") {
                let Some(end) = find(&buffer[start + 7..], b"\x1b\\") else {
                    break;
                };
                let end = start + 7 + end;
                let body = String::from_utf8_lossy(&buffer[start + 7..end]).into_owned();
                buffer.drain(..end + 2);
                let packets = fields(&body);
                let action = packets.get("ac").map(String::as_str).unwrap_or_default();
                seen_w.lock().unwrap().packets.push(body.clone());
                match action {
                    "send" => match mode {
                        Mode::Deny => status(&input_w, "EPERM"),
                        _ => status(&input_w, "OK"),
                    },
                    "receive" => match mode {
                        Mode::Deny => status(&input_w, "EPERM"),
                        _ => status(&input_w, "OK"),
                    },
                    "file" if packets.contains_key("tt") => {
                        // A receive's data request, by the file's id there.
                        if mode == Mode::ReceiveFail {
                            status(&input_w, "EIO");
                            continue;
                        }
                        let (name, bytes) = asking.clone().unwrap_or_default();
                        let mut at = 0;
                        while at < bytes.len() {
                            let end = (at + 4096).min(bytes.len());
                            let packet = format!(
                                "\x1b]5113;ac=data;id={ID};fid=f1;d={}\x1b\\",
                                b64(&bytes[at..end])
                            );
                            split_after_esc(&input_w, &packet);
                            at = end;
                        }
                        let packet = format!("\x1b]5113;ac=end_data;id={ID};fid=f1\x1b\\");
                        split_after_esc(&input_w, &packet);
                        seen_w.lock().unwrap().name = Some(name);
                    }
                    "file" if packets.get("fid").is_some_and(|fid| fid == "0") => {
                        if let Some(name) = packets.get("n") {
                            let path = text(name);
                            if matches!(mode, Mode::Receive | Mode::ReceiveFail) {
                                // The terminal's own machine: its home is `local` here.
                                let at = match path.strip_prefix(THEIR_HOME) {
                                    Some(rest) => local.join(rest),
                                    None => PathBuf::from(&path),
                                };
                                let bytes = std::fs::read(&at).unwrap_or_default();
                                let named = Path::new(&path)
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_default();
                                asking = Some((named.clone(), bytes.clone()));
                                let listing = format!(
                                    "\x1b]5113;ac=file;id={ID};fid=0;st=f1;n={};sz={};ft=regular\x1b\\",
                                    b64(named.as_bytes()),
                                    bytes.len()
                                );
                                let done = format!(
                                    "\x1b]5113;ac=status;id={ID};st={};n={}\x1b\\",
                                    b64(b"OK"),
                                    b64(b"/home")
                                );
                                let mut input = input_w.lock().unwrap();
                                let _ = input
                                    .write_all(listing.as_bytes())
                                    .and_then(|()| input.write_all(done.as_bytes()))
                                    .and_then(|()| input.flush());
                                continue;
                            }
                            seen_w.lock().unwrap().name = Some(path);
                        }
                        if mode == Mode::Cancel {
                            // The person cancels before the bytes go: the terminal takes the
                            // file's name, then sends Esc and holds the transfer there.
                            let mut input = input_w.lock().unwrap();
                            let _ = input.write_all(b"\x1b").and_then(|()| input.flush());
                        } else {
                            status(&input_w, "STARTED");
                        }
                    }
                    "data" => {
                        if let Some(raw) = packets.get("d")
                            && let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(raw)
                        {
                            seen_w.lock().unwrap().bytes.extend_from_slice(&bytes);
                        }
                        status(&input_w, "PROGRESS");
                    }
                    "end_data" => status(&input_w, "OK"),
                    "finish" => {
                        let mut seen = seen_w.lock().unwrap();
                        let name = seen.name.clone().unwrap_or_else(|| "unnamed".to_string());
                        let folder = local.join("received");
                        let _ = std::fs::create_dir_all(&folder);
                        let path = folder.join(&name);
                        if std::fs::write(&path, &seen.bytes).is_ok() {
                            seen.written = Some(path);
                        }
                    }
                    "cancel" => {
                        seen_w.lock().unwrap().cancelled = true;
                        status(&input_w, "CANCELED");
                    }
                    _ => {}
                }
            }
        }
    });
    (child, seen, parser, input, pty)
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn contents(screen: &Screen) -> String {
    screen.lock().unwrap().screen().contents()
}

fn wait_for(screen: &Screen, text: &str) {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        if contents(screen).contains(text) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("{text:?} never showed:\n{}", contents(screen));
}

fn click(input: &Input, screen: &Screen, text: &str) {
    wait_for(screen, text);
    let shown = contents(screen);
    let row = shown
        .lines()
        .position(|line| line.contains(text))
        .unwrap_or_else(|| panic!("{text:?} is on no row:\n{shown}"));
    let packet = format!("\x1b[<0;6;{}M\x1b[<0;6;{}m", row + 1, row + 1);
    let mut input = input.lock().unwrap();
    let _ = input
        .write_all(packet.as_bytes())
        .and_then(|()| input.flush());
}

fn palette(input: &Input, screen: &Screen, words: &str, label: &str) {
    {
        let mut input = input.lock().unwrap();
        let _ = input.write_all(b"\x1bOP").and_then(|()| input.flush());
    }
    std::thread::sleep(Duration::from_millis(300));
    {
        let mut input = input.lock().unwrap();
        let _ = input
            .write_all(words.as_bytes())
            .and_then(|()| input.flush());
    }
    wait_for(screen, label);
    let mut input = input.lock().unwrap();
    let _ = input.write_all(b"\r").and_then(|()| input.flush());
}

/// A file made of NULs and every byte there is, longer than one 4,096-byte packet.
fn binary() -> Vec<u8> {
    let mut bytes = b"%PDF-1.7\n".to_vec();
    bytes.extend((0..12_345u32).map(|i| (i.wrapping_mul(7) % 256) as u8));
    bytes.extend([0u8; 64]);
    bytes
}

fn digest(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Save to Local through the real binary: the Explorer's file chosen, the palette's command,
/// the terminal consenting, the file's packets reconstructed at the terminal end into a folder
/// of its own. The name is exact and the digest matches; nothing came from a shared disk.
#[test]
#[cfg(unix)]
fn the_real_binary_saves_a_file_to_its_terminal_in_packets() {
    the_real_binary_saves_a_file_to_its_terminal_in_packets_drawn(false);
}

/// The same in a window drawn from data (#548).
#[test]
#[cfg(unix)]
fn a_state_window_saves_a_file_to_its_terminal() {
    the_real_binary_saves_a_file_to_its_terminal_in_packets_drawn(true);
}

#[cfg(unix)]
fn the_real_binary_saves_a_file_to_its_terminal_in_packets_drawn(state: bool) {
    let remote = tempfile::tempdir().unwrap();
    let local = tempfile::tempdir().unwrap();
    let bytes = binary();
    let name = "paper final 北京.pdf";
    std::fs::write(remote.path().join(name), &bytes).unwrap();
    let (mut child, seen, screen, input, _pty) =
        start_drawn(remote.path(), local.path(), Mode::Accept, &[], false, state);
    click(&input, &screen, "paper final");
    palette(&input, &screen, "save to local", "Explorer: Save to Local");
    wait_for(&screen, "saves it where it asks");
    let seen = seen.lock().unwrap();
    let written = seen.written.clone().expect("the terminal wrote the file");
    assert_eq!(
        written.file_name().unwrap().to_string_lossy(),
        name,
        "the exact name"
    );
    let got = std::fs::read(&written).unwrap();
    assert_eq!(got.len(), bytes.len());
    assert_eq!(digest(&got), digest(&bytes), "the same bytes");
    assert_eq!(got, bytes);
    assert!(
        seen.packets
            .iter()
            .filter(|packet| fields(packet)["ac"] == "data")
            .count()
            >= 3,
        "more than one packet: {:?}",
        seen.name
    );
    signal::end_child(&mut *child);
}

/// The terminal's person can refuse: nothing is sent and the app says so.
#[test]
#[cfg(unix)]
fn a_denied_save_sends_no_file_and_says_so() {
    a_denied_save_sends_no_file_and_says_so_drawn(false);
}

/// The same in a window drawn from data (#548).
#[test]
#[cfg(unix)]
fn a_state_window_says_a_save_was_declined() {
    a_denied_save_sends_no_file_and_says_so_drawn(true);
}

#[cfg(unix)]
fn a_denied_save_sends_no_file_and_says_so_drawn(state: bool) {
    let remote = tempfile::tempdir().unwrap();
    let local = tempfile::tempdir().unwrap();
    std::fs::write(remote.path().join("big.bin"), binary()).unwrap();
    let (mut child, seen, screen, input, _pty) =
        start_drawn(remote.path(), local.path(), Mode::Deny, &[], false, state);
    click(&input, &screen, "big.bin");
    palette(&input, &screen, "save to local", "Explorer: Save to Local");
    wait_for(&screen, "declined the file transfer");
    assert!(
        seen.lock().unwrap().written.is_none(),
        "nothing was written"
    );
    assert!(
        !seen
            .lock()
            .unwrap()
            .packets
            .iter()
            .any(|packet| fields(packet)["ac"] == "data"),
        "no data went"
    );
    signal::end_child(&mut *child);
}

/// Esc stops a transfer: the terminal is told to cancel, and it writes nothing.
#[test]
#[cfg(unix)]
fn a_cancelled_save_writes_nothing() {
    a_cancelled_save_writes_nothing_drawn(false);
}

/// The same in a window drawn from data (#548).
#[test]
#[cfg(unix)]
fn esc_stops_a_state_windows_save() {
    a_cancelled_save_writes_nothing_drawn(true);
}

#[cfg(unix)]
fn a_cancelled_save_writes_nothing_drawn(state: bool) {
    let remote = tempfile::tempdir().unwrap();
    let local = tempfile::tempdir().unwrap();
    std::fs::write(remote.path().join("big.bin"), binary()).unwrap();
    let (mut child, seen, screen, input, _pty) =
        start_drawn(remote.path(), local.path(), Mode::Cancel, &[], false, state);
    click(&input, &screen, "big.bin");
    palette(&input, &screen, "save to local", "Explorer: Save to Local");
    wait_for(&screen, "transfer was cancelled");
    assert!(seen.lock().unwrap().cancelled, "a cancel was sent");
    assert!(
        seen.lock().unwrap().written.is_none(),
        "nothing was written"
    );
    signal::end_child(&mut *child);
}

/// Receive Files through the real binary: the terminal's own file is listed, its packets are
/// streamed, and the Explorer's folder gets the exact name and bytes. The terminal read its
/// local file; the remote folder never did.
#[test]
#[cfg(unix)]
fn the_real_binary_receives_a_file_from_its_terminal() {
    the_real_binary_receives_a_file_from_its_terminal_drawn(false);
}

/// The same in a window drawn from data (#548).
#[test]
#[cfg(unix)]
fn a_state_window_receives_a_file_from_its_terminal() {
    the_real_binary_receives_a_file_from_its_terminal_drawn(true);
}

#[cfg(unix)]
fn the_real_binary_receives_a_file_from_its_terminal_drawn(state: bool) {
    let remote = tempfile::tempdir().unwrap();
    let local = tempfile::tempdir().unwrap();
    std::fs::create_dir(remote.path().join("inbox")).unwrap();
    let bytes = binary();
    let name = "take this 北京.bin";
    let source = local.path().join(name);
    std::fs::write(&source, &bytes).unwrap();
    let (_child, seen, screen, input, _pty) = start_drawn(
        remote.path(),
        local.path(),
        Mode::Receive,
        &[],
        false,
        state,
    );
    click(&input, &screen, "inbox");
    palette(&input, &screen, "receive files", "Explorer: Receive Files");
    wait_for(&screen, "Local file to receive");
    {
        let mut input = input.lock().unwrap();
        let _ = input
            .write_all(source.display().to_string().as_bytes())
            .and_then(|()| input.flush());
    }
    std::thread::sleep(Duration::from_millis(200));
    {
        let mut input = input.lock().unwrap();
        let _ = input.write_all(b"\r").and_then(|()| input.flush());
    }
    wait_for(&screen, "Received the file into");
    let target = remote.path().join("inbox").join(name);
    let got = std::fs::read(&target).expect("the received file");
    assert_eq!(
        target.file_name().unwrap().to_string_lossy(),
        name,
        "the exact name"
    );
    assert_eq!(got.len(), bytes.len());
    assert_eq!(digest(&got), digest(&bytes), "the same bytes");
    assert_eq!(
        seen.lock().unwrap().name.as_deref(),
        Some(name),
        "the file the terminal sent"
    );
}

/// A name already in the folder asks first; Keep Both keeps the old file and numbers the new
/// one, and its bytes are the terminal's, not the old file's.
#[test]
#[cfg(unix)]
fn a_received_file_already_there_is_kept_both() {
    a_received_file_already_there_is_kept_both_drawn(false);
}

/// The same in a window drawn from data (#548).
#[test]
#[cfg(unix)]
fn a_state_window_keeps_both_of_a_received_name() {
    a_received_file_already_there_is_kept_both_drawn(true);
}

#[cfg(unix)]
fn a_received_file_already_there_is_kept_both_drawn(state: bool) {
    let remote = tempfile::tempdir().unwrap();
    let local = tempfile::tempdir().unwrap();
    std::fs::create_dir(remote.path().join("inbox")).unwrap();
    std::fs::write(remote.path().join("inbox/take.bin"), b"old").unwrap();
    let bytes = binary();
    let source = local.path().join("take.bin");
    std::fs::write(&source, &bytes).unwrap();
    let (_child, _seen, screen, input, _pty) = start_drawn(
        remote.path(),
        local.path(),
        Mode::Receive,
        &[],
        false,
        state,
    );
    click(&input, &screen, "inbox");
    palette(&input, &screen, "receive files", "Explorer: Receive Files");
    wait_for(&screen, "Local file to receive");
    {
        let mut input = input.lock().unwrap();
        let _ = input
            .write_all(source.display().to_string().as_bytes())
            .and_then(|()| input.flush());
    }
    std::thread::sleep(Duration::from_millis(200));
    {
        let mut input = input.lock().unwrap();
        let _ = input.write_all(b"\r").and_then(|()| input.flush());
    }
    wait_for(&screen, "is already there");
    {
        let mut input = input.lock().unwrap();
        let _ = input.write_all(b"\r").and_then(|()| input.flush());
    }
    wait_for(&screen, "Received the file into");
    assert_eq!(
        std::fs::read(remote.path().join("inbox/take.bin")).unwrap(),
        b"old",
        "the old file stays"
    );
    let kept = std::fs::read(remote.path().join("inbox/take 2.bin")).expect("the kept copy");
    assert_eq!(kept, bytes);
}

/// A read that fails leaves no destination and no temporary behind.
#[test]
#[cfg(unix)]
fn a_failed_receive_writes_nothing() {
    a_failed_receive_writes_nothing_drawn(false);
}

/// The same in a window drawn from data (#548).
#[test]
#[cfg(unix)]
fn a_state_windows_failed_receive_writes_nothing() {
    a_failed_receive_writes_nothing_drawn(true);
}

#[cfg(unix)]
fn a_failed_receive_writes_nothing_drawn(state: bool) {
    let remote = tempfile::tempdir().unwrap();
    let local = tempfile::tempdir().unwrap();
    std::fs::create_dir(remote.path().join("inbox")).unwrap();
    let source = local.path().join("broken.bin");
    std::fs::write(&source, binary()).unwrap();
    let (_child, _seen, screen, input, _pty) = start_drawn(
        remote.path(),
        local.path(),
        Mode::ReceiveFail,
        &[],
        false,
        state,
    );
    click(&input, &screen, "inbox");
    palette(&input, &screen, "receive files", "Explorer: Receive Files");
    wait_for(&screen, "Local file to receive");
    {
        let mut input = input.lock().unwrap();
        let _ = input
            .write_all(source.display().to_string().as_bytes())
            .and_then(|()| input.flush());
    }
    std::thread::sleep(Duration::from_millis(200));
    {
        let mut input = input.lock().unwrap();
        let _ = input.write_all(b"\r").and_then(|()| input.flush());
    }
    wait_for(&screen, "file transfer failed");
    assert!(!remote.path().join("inbox/broken.bin").exists(), "no file");
    let leftovers: Vec<String> = std::fs::read_dir(remote.path().join("inbox"))
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(leftovers.is_empty(), "no temporary: {leftovers:?}");
}

/// Writes a packet as a terminal's write split under load: its ESC alone, the rest a moment
/// later. Cellix reads the ESC by itself, and must wait for the rest: it once gave the ESC back
/// as a key after a tenth of a millisecond, and the packet's rest came as typing. The moment
/// is spun, not slept: at background priority (`taskpolicy -b`) a 5 ms sleep took 100 to
/// 180 ms, longer than any terminal leaves inside one packet's write.
fn split_after_esc(input: &Input, packet: &str) {
    send(input, &packet.as_bytes()[..1]);
    let until = Instant::now() + Duration::from_millis(5);
    while Instant::now() < until {
        std::hint::spin_loop();
    }
    send(input, &packet.as_bytes()[1..]);
}

/// Writes to Cellix as the terminal.
fn send(input: &Input, bytes: &[u8]) {
    let mut input = input.lock().unwrap();
    let _ = input.write_all(bytes).and_then(|()| input.flush());
}

/// Waits for Cellix to have written `what` to the terminal.
fn wait_written(seen: &Shared<Seen>, what: &[u8]) {
    let deadline = Instant::now() + WAIT;
    while !seen
        .lock()
        .unwrap()
        .raw
        .windows(what.len())
        .any(|w| w == what)
    {
        assert!(
            Instant::now() < deadline,
            "never wrote {:?}",
            String::from_utf8_lossy(what)
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A file copied in Finder and pasted into Cellix over SSH in kitty. kitty on a Mac lists
/// what its clipboard has for it (its Cocoa clipboard code): the path as text, a
/// `text/local-path-list`, and the file's icon as TIFF. Cellix reads the path, never the icon,
/// and fetches the file by it with kitty's file transfer, as Receive Files does, into the
/// project's pasted folder; then pastes its path here, which an agent can open. The bytes come
/// from the transfer's packets, read by the terminal at its end.
#[test]
#[cfg(unix)]
fn a_file_copied_on_the_terminals_machine_is_fetched_and_pasted_in_kitty() {
    a_copied_file_is_fetched_and_pasted_drawn(false);
}

/// The same in a window drawn from data, which pastes it itself once the server has it.
#[test]
#[cfg(unix)]
fn a_state_window_fetches_and_pastes_a_file_copied_on_the_terminals_machine() {
    a_copied_file_is_fetched_and_pasted_drawn(true);
}

#[cfg(unix)]
fn a_copied_file_is_fetched_and_pasted_drawn(state: bool) {
    let remote = tempfile::tempdir().unwrap();
    let local = tempfile::tempdir().unwrap();
    std::fs::write(remote.path().join("notes.txt"), "hello from a file\n").unwrap();
    let mut picture = b"\x89PNG\r\n\x1a\n".to_vec();
    picture.extend(binary());
    std::fs::write(local.path().join("my shot.png"), &picture).unwrap();
    // Its path on the person's Mac, which isn't a path here.
    let source = format!("{THEIR_HOME}my shot.png");
    assert!(!Path::new(&source).exists());
    let (_child, seen, screen, input, _pty) = start_pasting(
        remote.path(),
        local.path(),
        Mode::Receive,
        &["notes.txt"],
        state,
    );
    wait_for(&screen, "hello from a file");
    wait_written(&seen, b"\x1b[?5522h");

    // The person pastes: kitty lists the kinds, with a one-time password.
    let pw = b64(b"copied");
    let offer = format!(
        "\x1b]5522;type=read:status=OK:pw={pw}\x1b\\\x1b]5522;type=read:status=DATA:mime=Lg==:pw={pw};{}\x1b\\\x1b]5522;type=read:status=DONE:pw={pw}\x1b\\",
        b64(b"text/plain text/local-path-list image/tiff\n")
    );
    send(&input, offer.as_bytes());
    // Its text, which kitty serves as the paths, is asked for with the password.
    let read_text = format!(
        "\x1b]5522;type=read:pw={pw}:name={};{}\x1b\\",
        b64(b"Paste event"),
        b64(b"text/plain")
    );
    wait_written(&seen, read_text.as_bytes());
    let data = format!(
        "\x1b]5522;type=read:status=OK\x1b\\\x1b]5522;type=read:status=DATA:mime={};{}\x1b\\\x1b]5522;type=read:status=DONE\x1b\\",
        b64(b"text/plain"),
        b64(source.as_bytes())
    );
    send(&input, data.as_bytes());

    // The terminal sends the file; it lands in the pasted folder under its name, spaces closed.
    let deadline = Instant::now() + WAIT;
    while !contents(&screen).contains("fetched from your computer") {
        if Instant::now() > deadline {
            let seen = seen.lock().unwrap();
            let tail = &seen.raw[seen.raw.len().saturating_sub(3000)..];
            panic!(
                "never fetched:\n{}\npackets: {:?}\nwrote last: {}",
                contents(&screen),
                seen.packets,
                String::from_utf8_lossy(tail)
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let kept = remote.path().join(".cellix/pasted/my-shot.png");
    let got = std::fs::read(&kept).expect("the fetched file");
    assert_eq!(digest(&got), digest(&picture), "the same bytes");
    assert_eq!(
        std::fs::read_to_string(remote.path().join(".cellix/pasted/.gitignore")).unwrap(),
        "*\n"
    );
    let tiff_read = b64(b"image/tiff");
    let raw = seen.lock().unwrap().raw.clone();
    assert!(
        !raw.windows(tiff_read.len())
            .any(|w| w == tiff_read.as_bytes()),
        "the icon was asked for"
    );

    // Its path here was pasted where the caret was.
    send(&input, b"\x13"); // Ctrl+S
    let file = remote.path().join("notes.txt");
    let deadline = Instant::now() + WAIT;
    let text = loop {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        if text.contains("my-shot.png") || Instant::now() > deadline {
            break text;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let (path, rest) = text
        .split_once("my-shot.png")
        .unwrap_or_else(|| panic!("no path pasted: {text:?}"));
    assert_eq!(rest, "hello from a file\n");
    assert!(path.ends_with("/.cellix/pasted/"), "{text}");
    assert!(Path::new(&format!("{path}my-shot.png")).is_file(), "{text}");
}

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../test_env.rs"]
mod test_env;
