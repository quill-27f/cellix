//! Runs the real binary in a PTY, types and clicks like a terminal would, and reads
//! the screen back through a terminal emulator.

#[cfg(unix)]
#[path = "support/signal.rs"]
mod signal;
#[path = "../src/test_program.rs"]
mod test_program;

use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use portable_pty::{CommandBuilder, PtySize, native_pty_system};

type Input = Arc<Mutex<Box<dyn Write + Send>>>;
/// Held, the "terminal" reads no more, so what Cellix writes past the system's own room for it
/// waits.
type Gate = Arc<Mutex<()>>;
/// The start of what Cellix wrote, to show when a test fails.
type Raw = Arc<Mutex<Vec<u8>>>;
/// The background colour the "terminal" says it has when asked, as `rrrr/gggg/bbbb`.
type Colour = Arc<Mutex<Option<String>>>;
/// What else the "terminal" answers: when Cellix writes the first, it's sent the second.
type Answers = Arc<Mutex<Vec<(Vec<u8>, Vec<u8>)>>>;

/// How long a test waits for something to show before calling it lost. A test goes on the
/// moment it shows, so this is only the patience: a minute, since on a machine at a load of 50
/// the real binary took longer than ten seconds to answer, and Windows twice that, where a
/// debug build can take many seconds to start while it's scanned, with several starting at once.
const WAIT: Duration = Duration::from_secs(if cfg!(windows) { 120 } else { 60 });

/// Keep a synchronized update out of the readable screen until its final
/// byte. A PTY read can stop halfway through either marker or a dialog.
#[derive(Default)]
struct Updates {
    bytes: Vec<u8>,
    scanned: usize,
    inside: bool,
}

impl Updates {
    fn feed(&mut self, parser: &mut vt100::Parser, part: &[u8]) {
        const START: &[u8] = b"\x1b[?2026h";
        const END: &[u8] = b"\x1b[?2026l";
        self.bytes.extend_from_slice(part);
        let mut ready = 0;
        while self.scanned < self.bytes.len() {
            let marker = if self.inside { END } else { START };
            let rest = &self.bytes[self.scanned..];
            if rest.starts_with(marker) {
                self.inside = !self.inside;
                self.scanned += marker.len();
            } else if marker.starts_with(rest) {
                break;
            } else {
                self.scanned += 1;
            }
            if !self.inside {
                ready = self.scanned;
            }
        }
        if ready > 0 {
            parser.process(&self.bytes[..ready]);
            self.bytes.drain(..ready);
            self.scanned -= ready;
        }
    }
}

#[test]
fn the_pty_exposes_the_quit_button_and_its_explanation_together() {
    let mut updates = Updates::default();
    let mut parser = vt100::Parser::new(4, 80, 0);
    for byte in b"old\x1b[?2026h\rStop and Quit stops them now\r\n[Stop and Quit]\x1b[?2026" {
        updates.feed(&mut parser, std::slice::from_ref(byte));
    }
    assert_eq!(parser.screen().contents(), "old");
    updates.feed(&mut parser, b"l");
    assert_eq!(
        parser.screen().contents(),
        "Stop and Quit stops them now\n[Stop and Quit]"
    );
}

/// What Cellix wrote, read by read, to find a question in: one can come split over two reads, and
/// one that's never found is never answered.
#[derive(Default)]
struct Questions {
    /// The end of what came before, and what came last.
    read: Vec<u8>,
    /// Where what came last begins.
    new: usize,
}

impl Questions {
    /// Longer than any question.
    const KEPT: usize = 256;

    fn feed(&mut self, bytes: &[u8]) {
        let old = self.read.len().saturating_sub(Self::KEPT);
        self.read.drain(..old);
        self.new = self.read.len();
        self.read.extend_from_slice(bytes);
    }

    /// Whether what came last ends `question` or has it whole: each is found once.
    fn asks(&self, question: &[u8]) -> bool {
        assert!(question.len() <= Self::KEPT);
        let from = (self.new + 1).saturating_sub(question.len());
        let mut parts = self.read[from..].windows(question.len());
        parts.any(|part| part == question)
    }
}

/// A question is found once wherever a read ends in it.
#[test]
fn a_question_split_over_reads_is_found_once() {
    let wrote = b"\x1b]11;?\x1b\\\x1b[16t\x1b[c\x1b[?1016h, and a frame";
    for size in 1..=wrote.len() {
        for question in [&b"\x1b[c"[..], b"]11;?", b"\x1b[16t"] {
            let mut questions = Questions::default();
            let found = wrote.chunks(size).filter(|read| {
                questions.feed(read);
                questions.asks(question)
            });
            assert_eq!(found.count(), 1, "{question:?} in reads of {size}");
        }
    }
}

/// Feeds what Cellix draws to `parser`, answering a cursor position query as a terminal would.
/// Windows' ConPTY asks one before it passes anything on, and waits for the answer. An answer
/// that comes too soon can be lost, so it's given again until something else arrives.
fn pump(
    mut reader: Box<dyn Read + Send>,
    parser: Arc<Mutex<vt100::Parser>>,
    (input, raw): (Input, Raw),
    (colour, answers): (Colour, Answers),
    all: Raw,
    gate: Gate,
) {
    let started = Instant::now();
    let seen = Arc::new(Mutex::new(0usize));
    std::thread::spawn(move || {
        let mut buf = [0; 8192];
        let mut updates = Updates::default();
        let mut questions = Questions::default();
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            questions.feed(&buf[..n]);
            let asked = questions.asks(b"\x1b[6n");
            {
                let mut seen = seen.lock().unwrap();
                let mut raw = raw.lock().unwrap();
                if !asked && *seen == 0 {
                    let note = format!("<output at {} ms>", started.elapsed().as_millis());
                    raw.extend_from_slice(note.as_bytes());
                }
                *seen += usize::from(!asked);
                let room = 2000usize.saturating_sub(raw.len()).min(n);
                raw.extend_from_slice(&buf[..room]);
            }
            if asked {
                let (row, column) = parser.lock().unwrap().screen().cursor_position();
                let answer = format!("\x1b[{};{}R", row + 1, column + 1);
                let (input, raw, seen) = (input.clone(), raw.clone(), seen.clone());
                let before = *seen.lock().unwrap();
                std::thread::spawn(move || {
                    for attempt in 0..5 {
                        if *seen.lock().unwrap() > before {
                            return;
                        }
                        let mut input = input.lock().unwrap();
                        let sent = input
                            .write_all(answer.as_bytes())
                            .and_then(|()| input.flush());
                        let note = format!("<answer {attempt}: {}>", sent.is_ok());
                        raw.lock().unwrap().extend_from_slice(note.as_bytes());
                        drop(input);
                        std::thread::sleep(Duration::from_secs(2));
                    }
                });
            }
            // Asked its colour, it answers as a terminal does, and then device attributes.
            let said = colour.lock().unwrap().clone();
            if let Some(said) = said.filter(|_| questions.asks(b"]11;?")) {
                let answer = format!("\x1b]11;rgb:{said}\x1b\\\x1b[?62c");
                let mut input = input.lock().unwrap();
                let _ = input
                    .write_all(answer.as_bytes())
                    .and_then(|()| input.flush());
            }
            for (when, with) in answers.lock().unwrap().iter() {
                if questions.asks(when) {
                    let mut input = input.lock().unwrap();
                    let sent = input.write_all(with).and_then(|()| input.flush());
                    let note = format!("<told {} bytes: {}>", with.len(), sent.is_ok());
                    raw.lock().unwrap().extend_from_slice(note.as_bytes());
                }
            }
            all.lock().unwrap().extend_from_slice(&buf[..n]);
            updates.feed(&mut parser.lock().unwrap(), &buf[..n]);
            drop(gate.lock().unwrap());
        }
    });
}

struct Screen {
    parser: Arc<Mutex<vt100::Parser>>,
    input: Input,
    raw: Raw,
    /// Everything Cellix wrote, for what never shows on screen, such as a notification.
    #[cfg_attr(not(unix), allow(dead_code))]
    all: Raw,
    #[cfg_attr(not(unix), allow(dead_code))]
    gate: Gate,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    /// Kept for as long as the screen: on Windows, dropping the master closes the console.
    pty: Option<portable_pty::PtyPair>,
}

/// A terminal of `size`. macOS says ENXIO now and then where many are opened at once, so for
/// that error alone, opening one is tried again for a second; nothing after it is.
fn open_pty(size: PtySize) -> portable_pty::PtyPair {
    let limit = Instant::now() + Duration::from_secs(1);
    loop {
        let error = match native_pty_system().openpty(size) {
            Ok(pty) => return pty,
            Err(error) => format!("{error:?}"),
        };
        // Told in words only, and the Mac's comes with its sign turned.
        let passing = error.contains("code: 6,") || error.contains("code: -6,");
        assert!(passing && Instant::now() < limit, "no terminal: {error}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

impl Screen {
    fn start(dir: &Path, args: &[&str]) -> Self {
        Self::start_with(dir, args, &[])
    }

    /// Starts Cellix with environment variables of its own, as `(name, value)`.
    fn start_with(dir: &Path, args: &[&str], env: &[(&str, &Path)]) -> Self {
        Self::start_answering(dir, args, env, Colour::default())
    }

    /// Starts Cellix in a terminal that answers what colour it is with `colour`.
    fn start_answering(dir: &Path, args: &[&str], env: &[(&str, &Path)], colour: Colour) -> Self {
        Self::start_full(dir, args, env, (colour, Answers::default()))
    }

    /// Starts Cellix in a terminal that answers what it's asked as `answers` say.
    #[cfg(unix)]
    fn start_with_answers(dir: &Path, args: &[&str], answers: Vec<(Vec<u8>, Vec<u8>)>) -> Self {
        let answers = Arc::new(Mutex::new(answers));
        Self::start_full(dir, args, &[], (Colour::default(), answers))
    }

    fn start_full(
        dir: &Path,
        args: &[&str],
        env: &[(&str, &Path)],
        (colour, answers): (Colour, Answers),
    ) -> Self {
        Self::start_at(dir, args, env, (colour, answers), (100, 30))
    }

    fn start_at(
        dir: &Path,
        args: &[&str],
        env: &[(&str, &Path)],
        said: (Colour, Answers),
        size: (u16, u16),
    ) -> Self {
        let command = CommandBuilder::new(env!("CARGO_BIN_EXE_cellix"));
        Self::start_command(command, dir, args, env, said, size)
    }

    /// Starts Cellix by `command`, itself or a shell that runs it.
    fn start_command(
        mut command: CommandBuilder,
        dir: &Path,
        args: &[&str],
        env: &[(&str, &Path)],
        (colour, answers): (Colour, Answers),
        (cols, rows): (u16, u16),
    ) -> Self {
        let pty = open_pty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        });
        command.cwd(dir);
        command.args(args);
        for (name, value) in env {
            // An empty value takes the variable away, as tmux's must be for a test inside it.
            if value.as_os_str().is_empty() {
                command.env_remove(name);
            } else {
                command.env(name, value);
            }
        }
        // Never the person's own shell: a Terminal tab runs `SHELL`, and theirs reads their
        // startup files, one of which hung a gate. A test that names one keeps it.
        if !env.iter().any(|(name, _)| *name == "SHELL") {
            command.env("SHELL", "/bin/sh");
        }
        if !env.iter().any(|(name, _)| *name == "XDG_CACHE_HOME") {
            command.env("XDG_CACHE_HOME", test_cache(dir));
        }
        // Never the person's own home either: their settings hold what Compass tracks, and a
        // decision waiting there put "3 need you" on the bar and cut a test's message short
        // once Compass loaded before the test looked. Git keeps their identity, for the tests
        // that commit. A test that names a home keeps its own.
        if !env.iter().any(|(name, _)| *name == "HOME") {
            test_home(&mut command, dir);
        }
        let child = pty.slave.spawn_command(command).unwrap();
        let reader = pty.master.try_clone_reader().unwrap();
        let input: Input = Arc::new(Mutex::new(pty.master.take_writer().unwrap()));
        let parser = Arc::new(Mutex::new(vt100::Parser::new(rows, cols, 0)));
        let raw = Raw::default();
        let all = Raw::default();
        let gate = Gate::default();
        pump(
            reader,
            parser.clone(),
            (input.clone(), raw.clone()),
            (colour, answers),
            all.clone(),
            gate.clone(),
        );
        Self {
            parser,
            input,
            raw,
            all,
            gate,
            child,
            pty: Some(pty),
        }
    }

    /// Closes the terminal under Cellix, as closing its window does. On Windows that closes
    /// the pseudoconsole. On Unix the reader and writer still hold the master open, so the
    /// hang-up a closing terminal sends is sent here.
    fn close(&mut self) {
        #[cfg(unix)]
        self.signal(libc::SIGHUP);
        self.pty.take();
    }

    /// Sends Cellix a signal while it's still the test's own: running and not reaped, as
    /// `signal::to_child` asks just before. One that has already ended fails the test, as the
    /// signal it was to get is what the test is about.
    #[cfg(unix)]
    fn signal(&mut self, signal: i32) {
        if !signal::to_child(&mut *self.child, signal) {
            let story = self.story();
            panic!(
                "Cellix ended before its signal {signal}:\n{}\n{story}",
                self.contents()
            );
        }
    }

    /// What Cellix wrote first and last, and whether it's still running, for a failure to
    /// show. A panic's message and backtrace are the last it writes, after it has left its
    /// screen, so they're shown whole from where they start.
    fn story(&mut self) -> String {
        let raw = self.raw.lock().unwrap();
        let status = self.child.try_wait();
        let last = last_written(&self.all.lock().unwrap());
        format!(
            "exited: {status:?}, wrote: {:?}\nwrote last: {last}",
            String::from_utf8_lossy(&raw)
        )
    }

    fn contents(&self) -> String {
        self.parser.lock().unwrap().screen().contents()
    }

    #[track_caller]
    fn wait_for(&mut self, text: &str) {
        let mut deadline = Instant::now() + WAIT;
        let mut ended = false;
        while Instant::now() < deadline {
            if self.contents().contains(text) {
                return;
            }
            // Ended, it shows nothing more once what it wrote last is read: a little longer
            // for that, and no more, so its story is told at once.
            if !ended && self.child.try_wait().is_ok_and(|status| status.is_some()) {
                ended = true;
                deadline = deadline.min(Instant::now() + Duration::from_secs(2));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let story = self.story();
        panic!("{text:?} never appeared:\n{}\n{story}", self.contents());
    }

    /// Waits for `text` to leave the screen.
    #[track_caller]
    fn wait_gone(&mut self, text: &str) {
        let deadline = Instant::now() + WAIT;
        while self.contents().contains(text) {
            assert!(
                Instant::now() < deadline,
                "{text:?} stayed:\n{}",
                self.contents()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn send(&mut self, bytes: &[u8]) {
        let mut input = self.input.lock().unwrap();
        input.write_all(bytes).unwrap();
        input.flush().unwrap();
    }

    /// Makes the terminal `cols` by `rows`, as a person dragging its window does.
    fn resize(&mut self, (cols, rows): (u16, u16)) {
        let pty = self.pty.as_ref().unwrap();
        pty.master
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        self.parser
            .lock()
            .unwrap()
            .screen_mut()
            .set_size(rows, cols);
    }

    /// Sends more than a terminal's input buffer holds, so the write waits on Cellix reading
    /// it: a Cellix that stops reading fails the test, where `send` would wait for ever.
    #[cfg(unix)]
    fn send_much(&mut self, bytes: Vec<u8>) {
        let input = Arc::clone(&self.input);
        let (done, sent) = std::sync::mpsc::channel();
        let written = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let progress = Arc::clone(&written);
        let total = bytes.len();
        std::thread::spawn(move || {
            let mut input = input.lock().unwrap();
            let mut ok = true;
            for chunk in bytes.chunks(1024) {
                ok = input.write_all(chunk).and_then(|()| input.flush()).is_ok();
                if !ok {
                    break;
                }
                progress.fetch_add(chunk.len(), std::sync::atomic::Ordering::SeqCst);
            }
            let _ = done.send(ok);
        });
        match sent.recv_timeout(WAIT * 3) {
            Ok(true) => {}
            Ok(false) => panic!("the write failed: {}", self.story()),
            Err(_) => {
                let at = written.load(std::sync::atomic::Ordering::SeqCst);
                let pid = self.child.process_id().unwrap_or(0);
                let mut state = String::new();
                for task in std::fs::read_dir(format!("/proc/{pid}/task"))
                    .into_iter()
                    .flatten()
                    .flatten()
                {
                    let at = task.path();
                    let read = |f: &str| std::fs::read_to_string(at.join(f)).unwrap_or_default();
                    state += &format!(
                        "\n[{}] {} syscall {} stack {}",
                        read("comm").trim(),
                        read("stat").split(' ').nth(2).unwrap_or(""),
                        read("syscall").trim(),
                        read("stack").replace('\n', " | ")
                    );
                }
                let wchan = "";
                panic!(
                    "Cellix stopped reading after {at} of {total} bytes; stat {state} wchan {wchan}\n{}\n{}",
                    self.contents(),
                    self.story()
                )
            }
        }
    }

    /// Waits for Cellix to end, however it does, and gives how. A test that ends it some way
    /// other than a quit says which way it expects; `wait_exit` expects a quit's 0.
    fn wait_end(&mut self) -> portable_pty::ExitStatus {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            if Instant::now() > deadline {
                let story = self.story();
                panic!("cellix did not exit:\n{}\n{story}", self.contents());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Waits for Cellix to end, and requires it to end well, with 0. A panic ends it with
    /// 101, and every quit once did, unseen: the message went to the screen it was leaving.
    fn wait_exit(&mut self) {
        let status = self.wait_end();
        if !status.success() {
            let story = self.story();
            panic!(
                "cellix ended with {status:?}:\n{}\n{story}",
                self.contents()
            );
        }
    }
}

/// What Cellix wrote last, for a failure to show: from a panic's message on where there is
/// one, its backtrace with it, or else the end of what it wrote, its escapes made visible.
fn last_written(all: &[u8]) -> String {
    match all.windows(11).position(|w| w == b"panicked at") {
        Some(at) => String::from_utf8_lossy(&all[at.saturating_sub(200)..]).into_owned(),
        None => format!(
            "{:?}",
            String::from_utf8_lossy(&all[all.len().saturating_sub(1500)..])
        ),
    }
}

/// Waits up to `patience` for a Cellix started outside a `Screen` to end, and requires it to
/// end with 0, as `Screen::wait_exit` does, saying what it wrote last where it doesn't.
#[cfg_attr(not(unix), allow(dead_code))]
fn exits_well(
    child: &mut Box<dyn portable_pty::Child + Send + Sync>,
    wrote: &Mutex<Vec<u8>>,
    patience: Duration,
) {
    let deadline = Instant::now() + patience;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        let late = Instant::now() > deadline;
        assert!(
            !late,
            "cellix did not exit: {}",
            last_written(&wrote.lock().unwrap())
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    let last = last_written(&wrote.lock().unwrap());
    assert!(status.success(), "cellix ended with {status:?}: {last}");
}

impl Drop for Screen {
    fn drop(&mut self) {
        #[cfg(unix)]
        signal::end_child(&mut *self.child);
        #[cfg(not(unix))]
        let _ = self.child.kill();
    }
}

/// What a terminal with paste events (Kitty's clipboard protocol, as Ghostty 1.4 has it)
/// sends when the person pastes: the kinds the clipboard holds, with a one-time password.
#[cfg(unix)]
fn paste_offer(types: &str, password: &str) -> Vec<u8> {
    use base64::Engine;
    let b64 = |s: &[u8]| base64::engine::general_purpose::STANDARD.encode(s);
    let pw = b64(password.as_bytes());
    format!(
        "\x1b]5522;type=read:status=OK:pw={pw}\x1b\\\x1b]5522;type=read:status=DATA:mime=Lg==:pw={pw};{}\x1b\\\x1b]5522;type=read:status=DONE:pw={pw}\x1b\\",
        b64(format!("{types}\n").as_bytes())
    )
    .into_bytes()
}

/// What the terminal answers to a read: the data, in chunks of 4096 bytes before encoding.
#[cfg(unix)]
fn paste_data(mime: &str, data: &[u8]) -> Vec<u8> {
    use base64::Engine;
    let b64 = |s: &[u8]| base64::engine::general_purpose::STANDARD.encode(s);
    let mut out = b"\x1b]5522;type=read:status=OK\x1b\\".to_vec();
    for chunk in data.chunks(4096) {
        out.extend(
            format!(
                "\x1b]5522;type=read:status=DATA:mime={};{}\x1b\\",
                b64(mime.as_bytes()),
                b64(chunk)
            )
            .bytes(),
        );
    }
    out.extend(b"\x1b]5522;type=read:status=DONE\x1b\\");
    out
}

/// Waits for Cellix to have written `what` to the terminal.
#[cfg(unix)]
fn wait_written(screen: &mut Screen, what: &[u8]) {
    let deadline = Instant::now() + WAIT;
    while !screen
        .all
        .lock()
        .unwrap()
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

/// Unix only: Windows asks the terminal nothing, so it has no paste events.
#[test]
#[cfg(unix)]
fn a_picture_pasted_from_the_terminals_clipboard_lands_in_the_project() {
    let dir = project();
    // A terminal with paste events, as Ghostty 1.4 and kitty are.
    let has_them = (b"\x1b[?5522$p".to_vec(), b"\x1b[?5522;2$y".to_vec());
    let mut screen = Screen::start_with_answers(dir.path(), &["hello.txt"], vec![has_them]);
    screen.wait_for("hello from a file");
    wait_written(&mut screen, b"\x1b[?5522h");

    // Text: the terminal lists what the clipboard holds, Cellix asks for the text with the
    // paste's password, and the text lands as any paste does.
    screen.send(&paste_offer("text/plain text/html", "first"));
    wait_written(
        &mut screen,
        b"\x1b]5522;type=read:pw=Zmlyc3Q=:name=UGFzdGUgZXZlbnQ=;dGV4dC9wbGFpbg==\x1b\\",
    );
    screen.send(&paste_data("text/plain", b"PASTED WORDS "));
    screen.wait_for("PASTED WORDS hello from a file");

    // A picture, as a Mac screenshot is: PNG asked for, kept in the project, its path pasted.
    // Any bytes do, since PNG is kept as it comes: enough for the terminal's write to be split
    // mid-message, which once lost a chunk.
    let mut picture = b"\x89PNG\r\n\x1a\n".to_vec();
    picture.extend((0..200_000u32).map(|i| (i * 7 % 251) as u8));
    screen.send(&paste_offer("image/tiff image/png", "second"));
    wait_written(
        &mut screen,
        b"\x1b]5522;type=read:pw=c2Vjb25k:name=UGFzdGUgZXZlbnQ=;aW1hZ2UvcG5n\x1b\\",
    );
    screen.send_much(paste_data("image/png", &picture));
    screen.wait_for("Pasted a picture, kept as .cellix/pasted/pasted-");
    let folder = dir.path().join(".cellix/pasted");
    let kept: Vec<_> = std::fs::read_dir(&folder)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "png"))
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    let got = std::fs::read(&kept[0]).unwrap();
    let first = got.iter().zip(&picture).position(|(a, b)| a != b);
    assert!(
        got == picture,
        "kept {} bytes of {}, first differing at {first:?}",
        got.len(),
        picture.len()
    );
}

/// Waits for `path` to hold what `done` accepts, and gives it.
#[cfg(unix)]
fn wait_file(path: &Path, done: impl Fn(&str) -> bool) -> String {
    let deadline = Instant::now() + WAIT;
    loop {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        if done(&text) {
            return text;
        }
        assert!(
            Instant::now() < deadline,
            "{} holds {text:?}",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A picture's file copied in Finder and pasted into Cellix over SSH in Ghostty. Ghostty lists
/// what the Mac's clipboard has for it (its NSPasteboard mapping): the path as text, the file
/// as a `text/uri-list`, and the file's icon as TIFF. Not what's in the file: so the icon is
/// never taken for it, the path is pasted as Ghostty would have, and since that path is on the
/// person's Mac and not here, the bar says so and what does cross. A copied file that is here
/// pastes as its path, said nothing of.
#[test]
#[cfg(unix)]
fn a_file_copied_on_the_terminals_machine_pastes_its_path_and_says_it_isnt_here() {
    let dir = project();
    let has_them = (b"\x1b[?5522$p".to_vec(), b"\x1b[?5522;2$y".to_vec());
    let env = [
        ("TERM", Path::new("xterm-ghostty")),
        ("SSH_CONNECTION", Path::new("10.0.0.1 50000 10.0.0.2 22")),
    ];
    let answers = Arc::new(Mutex::new(vec![has_them]));
    let mut screen = Screen::start_full(
        dir.path(),
        &["hello.txt"],
        &env,
        (Colour::default(), answers),
    );
    screen.wait_for("hello from a file");
    wait_written(&mut screen, b"\x1b[?5522h");

    // Over SSH the file list is read, never the icon.
    screen.send(&paste_offer(
        "text/plain text/uri-list image/tiff",
        "copied",
    ));
    wait_written(
        &mut screen,
        b"\x1b]5522;type=read:pw=Y29waWVk:name=UGFzdGUgZXZlbnQ=;dGV4dC91cmktbGlzdA==\x1b\\",
    );
    let tiff_read = b"aW1hZ2UvdGlmZg==";
    let asked = |screen: &Screen| {
        let all = screen.all.lock().unwrap();
        all.windows(tiff_read.len()).any(|w| w == tiff_read)
    };
    assert!(!asked(&screen), "the icon was asked for");
    screen.send(&paste_data(
        "text/uri-list",
        b"file:///Users/nobody-here/Desktop/my%20shot.png\r\n",
    ));
    screen.wait_for("That's a path on your computer: open the picture and copy it");
    screen.send(b"\x13"); // Ctrl+S
    let file = dir.path().join("hello.txt");
    let text = wait_file(&file, |text| text.contains("my\\ shot.png"));
    assert_eq!(
        text,
        "/Users/nobody-here/Desktop/my\\ shot.pnghello from a file\n"
    );

    // One that's here too, such as on a shared disk, is pasted as its path and nothing said.
    let here = dir.path().join("here shot.png");
    std::fs::write(&here, b"\x89PNG\r\n\x1a\n").unwrap();
    screen.send(&paste_offer("text/plain text/uri-list image/tiff", "again"));
    wait_written(
        &mut screen,
        b"\x1b]5522;type=read:pw=YWdhaW4=:name=UGFzdGUgZXZlbnQ=;dGV4dC91cmktbGlzdA==\x1b\\",
    );
    let address = format!(
        "file://{}\r\n",
        here.display().to_string().replace(' ', "%20")
    );
    screen.send(&paste_data("text/uri-list", address.as_bytes()));
    screen.send(b"\x13"); // Ctrl+S
    let escaped = here.display().to_string().replace(' ', "\\ ");
    let text = wait_file(&file, |text| text.contains(&escaped));
    assert!(text.starts_with("/Users/nobody-here"), "{text}");
    assert!(!asked(&screen), "the icon was asked for");
}

/// Where `text` starts on screen, as the column and row, counting from one, that a terminal
/// reports a press at: on the last row that says it, a wide letter taking two columns.
#[cfg(unix)]
fn cell_of(screen: &Screen, text: &str) -> Option<(u16, u16)> {
    let parser = screen.parser.lock().unwrap();
    let shown = parser.screen();
    let (rows, columns) = shown.size();
    (0..rows).rev().find_map(|row| {
        let mut line = String::new();
        let mut starts = Vec::new();
        for column in 0..columns {
            let cell = shown.cell(row, column)?;
            if cell.is_wide_continuation() {
                continue;
            }
            let letters = if cell.has_contents() {
                cell.contents()
            } else {
                " "
            };
            starts.extend(letters.chars().map(|_| column));
            line.push_str(letters);
        }
        let at = line.find(text)?;
        Some((starts[line[..at].chars().count()] + 1, row + 1))
    })
}

/// A right click on a URL that a terminal in the side pane printed has Copy Link, which goes
/// to the terminal Cellix runs in as OSC 52, as every copy does, so the address lands on the
/// person's own clipboard, over SSH too. The real binary, driven by keys and the mouse.
#[test]
#[cfg(unix)]
fn a_links_copy_reaches_the_terminals_clipboard() {
    use base64::Engine;
    let dir = project();
    let shell = Path::new("/bin/sh");
    let mut screen = Screen::start_with(dir.path(), &["hello.txt"], &[("SHELL", shell)]);
    screen.wait_for("hello from a file");
    screen.send(b"\x0a"); // Ctrl+J, a terminal in the side pane
    // Worked out by the shell, so the line typed doesn't hold the address it prints.
    let address = "https://example.com/pty/42";
    screen.send(b"echo \"https://example.com/pty/$((6*7)).\"\r");
    screen.wait_for(address);
    let (column, row) = cell_of(&screen, address).unwrap();
    let column = column + 3;
    // SGR: a press and a release of the right button.
    screen.send(format!("\x1b[<2;{column};{row}M\x1b[<2;{column};{row}m").as_bytes());
    screen.wait_for("Copy Link");
    let (column, row) = cell_of(&screen, "Copy Link").unwrap();
    let column = column + 1;
    screen.send(format!("\x1b[<0;{column};{row}M\x1b[<0;{column};{row}m").as_bytes());
    let encoded = base64::engine::general_purpose::STANDARD.encode(address);
    wait_written(&mut screen, format!("\x1b]52;c;{encoded}\x07").as_bytes());
    screen.wait_for("Copied the link");
    // Quitting asks first while the shell counts as busy, which it may still do just after
    // the echo: the host looks whether it's back at its prompt every half second. Asked, it's
    // stopped with Cellix; at its prompt, Cellix quits at once. Either way it ends, and well.
    screen.send(b"\x11"); // Ctrl+Q
    let deadline = Instant::now() + WAIT;
    // Pressed again until it quits: a press in the dialog's first 300 ms only dims the button.
    let mut pressed: Option<Instant> = None;
    while screen.child.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            let story = screen.story();
            panic!("still running:\n{}\n{story}", screen.contents());
        }
        if pressed.is_none_or(|at| at.elapsed() > READ)
            && let Some((column, row)) = cell_of(&screen, "Stop and Quit")
        {
            let column = column + 1;
            screen.send(format!("\x1b[<0;{column};{row}M\x1b[<0;{column};{row}m").as_bytes());
            pressed = Some(Instant::now());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    screen.wait_exit();
}

/// Copy File on a file's row in the Explorer sends the file's text to the terminal Cellix runs
/// in as OSC 52, so a paste on the person's computer gives the file they chose. It used to
/// fill only the Explorer's own clipboard, and a paste outside gave whatever was copied last.
/// The real binary, driven by the mouse.
#[test]
#[cfg(unix)]
fn copy_file_reaches_the_terminals_clipboard() {
    use base64::Engine;
    let dir = project();
    let mut screen = Screen::start(dir.path(), &[]);
    screen.wait_for("other.txt");
    let (column, row) = cell_of(&screen, "other.txt").unwrap();
    screen.send(format!("\x1b[<2;{column};{row}M\x1b[<2;{column};{row}m").as_bytes());
    screen.wait_for("Copy File");
    let (column, row) = cell_of(&screen, "Copy File").unwrap();
    let column = column + 1;
    screen.send(format!("\x1b[<0;{column};{row}M\x1b[<0;{column};{row}m").as_bytes());
    let encoded = base64::engine::general_purpose::STANDARD.encode("other contents\n");
    wait_written(&mut screen, format!("\x1b]52;c;{encoded}\x07").as_bytes());
    screen.wait_for("Copied other.txt");
    screen.send(b"\x11"); // Ctrl+Q
    screen.wait_exit();
}

/// Stops a folder's server and what it runs once dropped, the test done or failed, as the person
/// does with `cellix server stop`, and then each session still held in the test's cache, by its
/// own socket, as stopping it in its tab does: Cellix ends no session by itself, so a test stops
/// what its Cellix left running. Given the environment the test gave Cellix, so it reaches the
/// same server and cache. Made after the folders it names, so it's dropped before them.
#[cfg(unix)]
struct StopServer {
    folder: std::path::PathBuf,
    env: Vec<(String, std::path::PathBuf)>,
    /// What the test began with, seen as the guard was made: nothing is stopped unless it's
    /// all as it was (`Began`).
    began: Option<Began>,
}

/// What a test began with: its cache, a folder itself of this user's, by the file it is; its
/// project folder, as it was found; and the hosts already in the cache, by their tokens, which
/// are another's. Its teardown ends only what came after, in that very cache: one replaced
/// since by another folder of this user's, or reached through a parent redirected since, had
/// its genuine hosts told to stop (972979ce review, 6).
#[cfg(unix)]
struct Began {
    cache: (u64, u64),
    folder: std::path::PathBuf,
    /// None where a host's notes couldn't be read: another's host then can't be told from one
    /// the test started, and none is ended by its token (9502151b review, partial inventory).
    before: Option<Vec<String>>,
}

#[cfg(unix)]
impl Began {
    /// What `cache` and `folder` are now, if the cache is a folder itself of this user's.
    fn now(cache: &Path, folder: &Path) -> Option<Self> {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: geteuid only reads this process's user.
        let me = unsafe { libc::geteuid() };
        let seen = std::fs::symlink_metadata(cache).ok()?;
        if !seen.file_type().is_dir() || seen.uid() != me {
            return None;
        }
        Some(Self {
            cache: (seen.dev(), seen.ino()),
            folder: dunce::canonicalize(folder).ok()?,
            before: tokens_in(cache),
        })
    }

    /// Whether `cache` and `folder` are still what the test began with.
    fn still(&self, cache: &Path, folder: &Path) -> bool {
        Self::now(cache, folder)
            .is_some_and(|now| now.cache == self.cache && now.folder == self.folder)
    }
}

/// The tokens of the hosts in `cache`, by the notes beside them, read without waiting and never
/// through a link: none at all where the list isn't whole, as where notes couldn't be read, a
/// folder or its entries couldn't be listed, a socket has no notes beside it, or a token isn't
/// one (Codex's 68ef337a review, 7). No store at all holds nothing.
#[cfg(unix)]
fn tokens_in(cache: &Path) -> Option<Vec<String>> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let mut tokens = Vec::new();
    let sessions = cache.join("cellix/sessions");
    let folders = match std::fs::read_dir(&sessions) {
        Ok(folders) => folders,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(tokens),
        Err(_) => return None,
    };
    for folder in folders {
        let folder = folder.ok()?;
        if !folder.file_type().ok()?.is_dir() {
            continue;
        }
        for file in std::fs::read_dir(folder.path()).ok()? {
            let path = file.ok()?.path();
            match path.extension().and_then(|e| e.to_str()) {
                Some("json") => {}
                Some("sock") => {
                    std::fs::symlink_metadata(path.with_extension("json")).ok()?;
                    continue;
                }
                _ => continue,
            }
            let mut text = String::new();
            let read = std::fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
                .open(&path)
                .and_then(|f| f.take(1 << 20).read_to_string(&mut text));
            read.ok()?;
            let notes: serde_json::Value = serde_json::from_str(&text).ok()?;
            if let Some(id) = notes.get("id") {
                tokens.push(id.as_str()?.to_string());
            }
        }
    }
    Some(tokens)
}

/// What a test began with is whole, or nothing: a folder it couldn't list, a host whose notes
/// aren't there, or a token that isn't one leaves it unknown, and then nothing is stopped by its
/// token. Counted as empty, the hosts it hid were taken as the test's own, and stopped (Codex's
/// 68ef337a review, 7).
#[test]
#[cfg(unix)]
fn a_tests_inventory_of_hosts_is_whole_or_unknown() {
    use std::os::unix::fs::PermissionsExt;
    let cache = tempfile::tempdir().unwrap();
    let cache = cache.path();
    // No store yet is nothing held: whole, and empty.
    assert_eq!(tokens_in(cache), Some(Vec::new()));
    let sessions = cache.join("cellix/sessions");
    let project = sessions.join("p");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("1-1.json"), r#"{"id":"before"}"#).unwrap();
    assert_eq!(tokens_in(cache), Some(vec!["before".to_string()]));
    // A folder that can't be listed hides what's in it.
    let shut = sessions.join("q");
    std::fs::create_dir(&shut).unwrap();
    std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o000)).unwrap();
    let listed = tokens_in(cache);
    std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(listed, None, "a folder it couldn't list counted as empty");
    // A host whose notes aren't there says nothing of its token.
    let _bound = std::os::unix::net::UnixListener::bind(shut.join("2-2.sock")).unwrap();
    assert_eq!(
        tokens_in(cache),
        None,
        "a host with no notes counted as none"
    );
    std::fs::write(shut.join("2-2.json"), r#"{"id":"also before"}"#).unwrap();
    assert_eq!(tokens_in(cache).map(|t| t.len()), Some(2));
    // Nor do notes whose token isn't one.
    std::fs::write(shut.join("2-2.json"), r#"{"id":7}"#).unwrap();
    assert_eq!(
        tokens_in(cache),
        None,
        "a token that isn't one counted as none"
    );
}

#[cfg(unix)]
impl StopServer {
    fn new(folder: &Path, env: &[(&str, &Path)]) -> Self {
        let mut stop = Self {
            folder: folder.to_path_buf(),
            env: env
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_path_buf()))
                .collect(),
            began: None,
        };
        // Made now if the test hasn't yet, so that what it is is known from the start.
        let cache = stop.cache();
        let _ = std::fs::create_dir_all(&cache);
        stop.began = Began::now(&cache, folder);
        stop
    }

    /// The test's cache: the one it named, or its own beside its folder.
    fn cache(&self) -> std::path::PathBuf {
        self.env
            .iter()
            .find(|(name, _)| name == "XDG_CACHE_HOME")
            .map_or_else(
                || std::path::PathBuf::from(test_cache(&self.folder)),
                |(_, cache)| cache.clone(),
            )
    }
}

/// Takes what a host sends, and keeps none of it.
#[cfg(unix)]
struct Unread;

#[cfg(unix)]
impl cellix::hold::Sink for Unread {
    fn put(&self, _bytes: Vec<u8>) -> bool {
        true
    }
}

#[cfg(unix)]
impl Drop for StopServer {
    fn drop(&mut self) {
        let Ok(folder) = dunce::canonicalize(&self.folder) else {
            return;
        };
        let mut stop = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"));
        stop.args(["server", "stop"])
            .arg(&folder)
            .arg("--yes")
            .current_dir(&folder)
            .stdin(std::process::Stdio::null());
        let has = |wanted: &str| self.env.iter().any(|(name, _)| name == wanted);
        let cache = self.cache();
        // Only the cache and folder the test began with, the cache a folder itself of this
        // user's: one that's a link, or another put in its place since, leads to another's,
        // whose server and hosts are genuine, and they got the word to stop (noend d7a28be9
        // review, 6; 972979ce review, 6). Nothing is stopped then.
        let Some(began) = self
            .began
            .as_ref()
            .filter(|b| b.still(&cache, &self.folder))
        else {
            return;
        };
        if !has("XDG_CACHE_HOME") {
            stop.env("XDG_CACHE_HOME", &cache);
        }
        if !has("HOME") {
            stop.env("HOME", format!("{}/home", test_cache(&self.folder)));
        }
        for (name, value) in &self.env {
            if value.as_os_str().is_empty() {
                stop.env_remove(name);
            } else {
                stop.env(name, value);
            }
        }
        // A stop that hangs is ended by its own handle, and said, once the cleanup's time is up.
        let deadline = Instant::now() + WAIT;
        let stopped = stop
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .and_then(|mut child| {
                while child.try_wait()?.is_none() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(20));
                }
                let hung = child.try_wait()?.is_none();
                if hung {
                    let _ = child.kill();
                }
                let out = child.wait_with_output()?;
                Ok((out, hung))
            });
        // Held by Cellix itself, as with no server, or left by a server that went. Found
        // without waiting on any (a look at what runs never waits on a full queue, nor on its
        // notes), and only in the test's own cache: never through a link, there or above it,
        // which leads elsewhere (noend final review, 7). Each is reached only where it
        // says the token its notes name, within a bound, so another at its path never gets the
        // word to stop; and each is seen to end by that connection closing, never by what's at
        // its path (noend 259c30a9 review, 3 and 4).
        let a_folder =
            |path: &Path| std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_dir());
        let sessions = cache.join("cellix/sessions");
        let mut held = Vec::new();
        let answered_by = Instant::now() + Duration::from_secs(5);
        let folders =
            if began.before.is_some() && a_folder(&cache.join("cellix")) && a_folder(&sessions) {
                std::fs::read_dir(&sessions)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .collect()
            } else {
                Vec::new()
            };
        for folder in folders {
            if !folder.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            for (_, socket) in cellix::hold::left_running(&folder.path()) {
                // Five seconds for every host to say who it is, all of them together.
                if Instant::now() >= answered_by {
                    break;
                }
                let Ok(host) = cellix::hold::Held::connect(&socket) else {
                    continue;
                };
                // Only a host that said who it is, and came after the test began.
                if host
                    .id()
                    .is_none_or(|id| began.before.iter().flatten().any(|b| b == id))
                    || host.watch().is_err()
                {
                    continue;
                }
                let (gone, over) = std::sync::mpsc::channel();
                if host
                    .listen(Unread, move || {
                        let _ = gone.send(());
                    })
                    .is_ok()
                {
                    host.kill();
                    held.push((socket, host, over));
                }
            }
        }
        let deadline = Instant::now() + WAIT;
        let mut left = Vec::new();
        for (socket, _host, over) in held {
            if over
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .is_err()
            {
                left.push(socket);
            }
        }
        // Not asserted while the test is failing already: its own failure says more.
        if !std::thread::panicking() {
            let (stopped, hung) = stopped.unwrap();
            assert!(!hung, "server stop never ended: {stopped:?}");
            let none =
                String::from_utf8_lossy(&stopped.stderr).contains("no workspace server runs");
            assert!(stopped.status.success() || none, "{stopped:?}");
            assert!(left.is_empty(), "never stopped: {left:?}");
        }
    }
}

/// A test's teardown reaches only a host that says it's the one its notes name, and only in the
/// test's own cache: another listening at a session's path, or one a link in the cache leads
/// to, was told to stop (noend final review, 7).
#[cfg(unix)]
#[test]
fn a_tests_teardown_reaches_only_its_own_hosts() {
    use std::os::unix::net::UnixListener;
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("project");
    std::fs::create_dir(&folder).unwrap();
    let notes = format!(
        r#"{{"name":"Terminal","argv":["sh"],"env":[],"folder":"{}","size":[80,24],"pixels":[0,0],"member":null,"id":"0123456789abcdef0123456789abcdef"}}"#,
        folder.display()
    );
    let private = |path: &Path| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(path).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
    };
    let cache = dir.path().join("cache");
    let sessions = cache.join("cellix/sessions/0123456789abcdef");
    private(&sessions);
    std::fs::write(sessions.join("1-2.json"), &notes).unwrap();
    let another = UnixListener::bind(sessions.join("1-2.sock")).unwrap();
    let elsewhere = dir.path().join("elsewhere/0123456789abcdef");
    private(&elsewhere);
    std::fs::write(elsewhere.join("3-4.json"), &notes).unwrap();
    let linked = UnixListener::bind(elsewhere.join("3-4.sock")).unwrap();
    let linking = dir.path().join("linked");
    std::fs::create_dir_all(linking.join("cellix")).unwrap();
    std::os::unix::fs::symlink(
        dir.path().join("elsewhere"),
        linking.join("cellix/sessions"),
    )
    .unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir(&home).unwrap();
    for cache in [&cache, &linking] {
        drop(StopServer::new(
            &folder,
            &[
                ("XDG_CACHE_HOME", cache.as_path()),
                ("HOME", home.as_path()),
            ],
        ));
    }
    for (listener, what) in [
        (another, "another at a session's path"),
        (linked, "a host through a link"),
    ] {
        listener.set_nonblocking(true).unwrap();
        while let Ok((mut stream, _)) = listener.accept() {
            // Refused on macOS once the other end has gone, which reading then says.
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
            let mut said = Vec::new();
            let _ = stream.read_to_end(&mut said);
            assert!(
                !said.windows(5).any(|frame| frame == b"k\0\0\0\0"),
                "{what} was told to stop"
            );
        }
    }
}

/// A stand-in for a genuine host at `socket`: each connection is told `token` first, as a host
/// says it, and what's sent back is kept in what's returned.
#[cfg(unix)]
fn genuine_stand_in(socket: &Path, token: &str) -> Arc<Mutex<Vec<u8>>> {
    let listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
    let mut said = vec![b'n'];
    said.extend((token.len() as u32).to_be_bytes());
    said.extend(token.as_bytes());
    let heard = Arc::new(Mutex::new(Vec::new()));
    let keeping = heard.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.write_all(&said);
            let keeping = keeping.clone();
            std::thread::spawn(move || {
                let mut buffer = [0; 256];
                while let Ok(read) = stream.read(&mut buffer) {
                    if read == 0 {
                        break;
                    }
                    keeping.lock().unwrap().extend(&buffer[..read]);
                }
            });
        }
    });
    heard
}

/// A test's teardown ends only what came after the test began, in the very cache it began
/// with: a host already in the cache as the test began, and one in a cache another folder of
/// this user's replaced since, both genuine and saying their tokens, were told to stop
/// (972979ce review, 6).
#[cfg(unix)]
#[test]
fn a_tests_teardown_ends_only_what_came_after_it_began_in_its_own_cache() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("project");
    std::fs::create_dir(&folder).unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir(&home).unwrap();
    let notes = |token: &str| {
        format!(
            r#"{{"name":"Terminal","argv":["sh"],"env":[],"folder":"{}","size":[80,24],"pixels":[0,0],"member":null,"id":"{token}"}}"#,
            folder.display()
        )
    };
    let private = |path: &Path| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(path).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
    };
    // There as the test begins: another's.
    let cache = dir.path().join("cache");
    let sessions = cache.join("cellix/sessions/0123456789abcdef");
    private(&sessions);
    let token = "0123456789abcdef0123456789abcdef";
    std::fs::write(sessions.join("1-1.json"), notes(token)).unwrap();
    let before = genuine_stand_in(&sessions.join("1-1.sock"), token);
    drop(StopServer::new(
        &folder,
        &[
            ("XDG_CACHE_HOME", cache.as_path()),
            ("HOME", home.as_path()),
        ],
    ));
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        before.lock().unwrap().is_empty(),
        "a host there before the test began was told to stop"
    );
    // Another folder of this user's in the cache's place, once the test has begun.
    let second = dir.path().join("second");
    std::fs::create_dir(&second).unwrap();
    let stop = StopServer::new(
        &folder,
        &[
            ("XDG_CACHE_HOME", second.as_path()),
            ("HOME", home.as_path()),
        ],
    );
    std::fs::rename(&second, dir.path().join("second-before")).unwrap();
    let sessions = second.join("cellix/sessions/0123456789abcdef");
    private(&sessions);
    let token = "fedcba9876543210fedcba9876543210";
    std::fs::write(sessions.join("2-2.json"), notes(token)).unwrap();
    let replaced = genuine_stand_in(&sessions.join("2-2.sock"), token);
    drop(stop);
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        replaced.lock().unwrap().is_empty(),
        "a host in a cache put in the test's own's place was told to stop"
    );
}

/// A test's teardown whose inventory couldn't read every host's notes as the test began can't
/// tell another's host from one the test started: it ends none by its token. A host whose
/// notes couldn't be read then, and could by the end, was taken for the test's, and told to
/// stop (9502151b review, partial inventory).
#[cfg(unix)]
#[test]
fn a_tests_teardown_that_couldnt_read_every_hosts_notes_ends_none() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("project");
    std::fs::create_dir(&folder).unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir(&home).unwrap();
    let cache = dir.path().join("cache");
    let sessions = cache.join("cellix/sessions/0123456789abcdef");
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::set_permissions(&sessions, std::fs::Permissions::from_mode(0o700)).unwrap();
    let token = "0123456789abcdef0123456789abcdef";
    let notes = sessions.join("1-1.json");
    std::fs::write(
        &notes,
        format!(
            r#"{{"name":"Terminal","argv":["sh"],"env":[],"folder":"{}","size":[80,24],"pixels":[0,0],"member":null,"id":"{token}"}}"#,
            folder.display()
        ),
    )
    .unwrap();
    // Unreadable as the test begins, readable by its end.
    std::fs::set_permissions(&notes, std::fs::Permissions::from_mode(0o000)).unwrap();
    let stop = StopServer::new(
        &folder,
        &[
            ("XDG_CACHE_HOME", cache.as_path()),
            ("HOME", home.as_path()),
        ],
    );
    std::fs::set_permissions(&notes, std::fs::Permissions::from_mode(0o600)).unwrap();
    let host = genuine_stand_in(&sessions.join("1-1.sock"), token);
    drop(stop);
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        host.lock().unwrap().is_empty(),
        "a host whose notes couldn't be read as the test began was told to stop"
    );
}

/// A test's teardown never goes through a cache that's a link, however genuine what's in it:
/// its host says the token its notes name, and got the word to stop (noend d7a28be9 review, 6).
#[cfg(unix)]
#[test]
fn a_tests_teardown_never_goes_through_a_linked_cache() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("project");
    std::fs::create_dir(&folder).unwrap();
    let token = "0123456789abcdef0123456789abcdef";
    let notes = format!(
        r#"{{"name":"Terminal","argv":["sh"],"env":[],"folder":"{}","size":[80,24],"pixels":[0,0],"member":null,"id":"{token}"}}"#,
        folder.display()
    );
    let sessions = dir
        .path()
        .join("elsewhere/cellix/sessions/0123456789abcdef");
    std::fs::create_dir_all(&sessions).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&sessions, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    std::fs::write(sessions.join("1-2.json"), &notes).unwrap();
    let heard = genuine_stand_in(&sessions.join("1-2.sock"), token);
    let cache = dir.path().join("cache");
    std::os::unix::fs::symlink(dir.path().join("elsewhere"), &cache).unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir(&home).unwrap();
    drop(StopServer::new(
        &folder,
        &[
            ("XDG_CACHE_HOME", cache.as_path()),
            ("HOME", home.as_path()),
        ],
    ));
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        !heard.lock().unwrap().windows(5).any(|f| f == b"k\0\0\0\0"),
        "a host through a linked cache was told to stop"
    );
}

/// A test's Cellix keeps its sessions here, never in the real cache: what one leaves there, such
/// as the workspaces it had open, would reach every other test's Cellix and the person's own.
/// Three tests that built their command by hand took the person's, and every run left their
/// projects marked open in it. One cache per project, so a Cellix started again in it finds what
/// the last one left. Short, since a socket's path has to fit in about a hundred bytes.
fn test_cache(dir: &Path) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    dir.hash(&mut hasher);
    // Under the run's own cache when harness/x gave it one, so what's left there goes when the
    // run ends.
    let base = std::env::var("XDG_CACHE_HOME").unwrap_or_else(|_| "/tmp".to_string());
    format!("{base}/cxt-{:x}", hasher.finish())
}

fn test_home(command: &mut CommandBuilder, dir: &Path) {
    let home = format!("{}/home", test_cache(dir));
    let _ = std::fs::create_dir_all(&home);
    if let Some(real) = std::env::var_os("HOME") {
        let config = Path::new(&real).join(".gitconfig");
        if config.is_file() {
            command.env("GIT_CONFIG_GLOBAL", config);
        }
    }
    command.env("HOME", home);
}

/// How long a test reads a dialog before an answer that loses work, as a person does:
/// Cellix takes none in the first 300 ms its buttons stand (`DIALOG_ARM`).
const READ: Duration = Duration::from_millis(400);

/// The binary waits 300 ms before an answer that loses work: an n sent with the Ctrl+W that
/// asks Save changes?, so before the question can have stood 300 ms however late this test
/// sees it, leaves the question up and the file as it was; n after the wait closes the tab
/// without saving. The unit tests run at no wait unless they ask for it, so this is the
/// binary's own (claude-2's rule for Codex's recheck of ad643bff). An n sent once the test
/// saw the question came 300 ms late on a loaded machine, and rightly answered.
#[test]
#[cfg(unix)]
fn an_answer_that_loses_work_waits_300_ms_in_the_binary() {
    let dir = project();
    let mut screen = Screen::start(dir.path(), &["hello.txt"]);
    screen.wait_for("hello from a file");
    screen.send(b"x");
    screen.wait_for("xhello from a file");
    let file = || std::fs::read_to_string(dir.path().join("hello.txt")).unwrap();
    screen.send(b"\x17n"); // Ctrl+W, and n in the same write
    screen.wait_for("Don't Save");
    std::thread::sleep(READ);
    assert!(
        screen.contents().contains("Don't Save"),
        "n at once answered:\n{}",
        screen.contents()
    );
    assert_eq!(file(), "hello from a file\n");
    screen.send(b"n");
    screen.wait_gone("Don't Save");
    assert_eq!(file(), "hello from a file\n");
    screen.send(b"\x11");
    screen.wait_exit();
}

/// A resize makes what a dialog showed void: Enter with Don't Save picked and long since
/// armed, read with the resize, answers nothing and the edit stays; Enter once the dialog has
/// stood again at the new size answers (Codex's review of bde23a36, 3; #138). Cellix is held
/// still while both are put in, so it finds them waiting together: the new size is presented
/// with the Enter still unread, and no look can find the input quiet before it's read, however
/// slow the machine. That can't race; the narrower order, a press read before a resize the
/// terminal hasn't said, is `moved_under`'s unit test.
#[test]
#[cfg(unix)]
fn a_resize_and_its_enter_together_answer_nothing_that_loses_work() {
    let dir = project();
    let mut screen = Screen::start(dir.path(), &["hello.txt"]);
    screen.wait_for("hello from a file");
    screen.send(b"x");
    screen.wait_for("xhello from a file");
    screen.send(b"\x17"); // Ctrl+W
    screen.wait_for("Don't Save");
    screen.send(b"\t"); // the pick on Don't Save
    std::thread::sleep(READ);
    let before = cell_of(&screen, "Don't Save");
    screen.signal(libc::SIGSTOP);
    screen.resize((110, 32));
    screen.send(b"\r");
    screen.signal(libc::SIGCONT);
    // Drawn again at the new size, the Enter read with it or about to be.
    let deadline = Instant::now() + WAIT;
    while cell_of(&screen, "Don't Save") == before {
        assert!(
            Instant::now() < deadline,
            "never drawn at the new size:\n{}",
            screen.contents()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(150));
    assert!(
        screen.contents().contains("Don't Save"),
        "Enter answered across the resize"
    );
    std::thread::sleep(READ);
    assert!(
        screen.contents().contains("Don't Save"),
        "Enter answered across the resize, late"
    );
    screen.send(b"\r");
    screen.wait_gone("Don't Save");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("hello.txt")).unwrap(),
        "hello from a file\n"
    );
    screen.send(b"\x11");
}

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("hello.txt"), "hello from a file\n").unwrap();
    std::fs::write(dir.path().join("other.txt"), "other contents\n").unwrap();
    dir
}

#[test]
fn pty_shows_file_contents() {
    let dir = project();
    let mut screen = Screen::start(dir.path(), &["hello.txt"]);
    screen.wait_for("hello from a file");
    screen.wait_for("other.txt");
    screen.send(b"\x11"); // Ctrl+Q
    screen.wait_exit();
}

/// Ignored on Windows by default: the runner's built-in console passes no clicks on, though
/// keys arrive. CI's "PTY tests through Windows Terminal's ConPTY" step runs it through the
/// ConPTY Windows Terminal ships, where the click arrives.
#[test]
#[cfg_attr(
    windows,
    ignore = "the built-in console passes no clicks on; CI runs it through Windows Terminal's ConPTY"
)]
fn pty_mouse_click_opens_file_and_typing_saves() {
    let dir = project();
    let mut screen = Screen::start(dir.path(), &[]);
    screen.wait_for("other.txt");
    let row = screen
        .contents()
        .lines()
        .position(|l| l.contains("other.txt"))
        .unwrap();
    // SGR mouse press and release, which is what terminals send with mouse capture on.
    screen.send(format!("\x1b[<0;6;{}M\x1b[<0;6;{}m", row + 1, row + 1).as_bytes());
    screen.wait_for("other contents");
    screen.send(b"new ");
    screen.wait_for("new other contents");
    screen.send(b"\x13"); // Ctrl+S
    screen.wait_for("Saved other.txt");
    screen.send(b"\x11");
    screen.wait_exit();
    let saved = std::fs::read_to_string(dir.path().join("other.txt")).unwrap();
    assert_eq!(saved, "new other contents\n");
}

#[test]
fn pty_bracketed_paste_inserts_verbatim() {
    let dir = project();
    let mut screen = Screen::start(dir.path(), &["hello.txt"]);
    screen.wait_for("hello from a file");
    // Typed, the bracket would close itself and the new lines indent. Windows Terminal sends a
    // pasted line break as a carriage return.
    let newline = if cfg!(windows) { "\r" } else { "\n" };
    let pasted = format!("pasted({newline}\ttext{newline}more{newline}");
    screen.send(format!("\x1b[200~{pasted}\x1b[201~").as_bytes());
    screen.wait_for("more");
    screen.send(b"\x13"); // Ctrl+S
    screen.wait_for("Saved hello.txt");
    screen.send(b"\x11");
    screen.wait_exit();
    let saved = std::fs::read_to_string(dir.path().join("hello.txt")).unwrap();
    assert_eq!(saved, "pasted(\n\ttext\nmore\nhello from a file\n");
}

/// Windows has no Kitty keyboard protocol: keys arrive as console events.
#[test]
#[cfg(unix)]
fn pty_ctrl_shift_p_and_cmd_p_work_as_in_vs_code() {
    let dir = project();
    let mut screen = Screen::start(dir.path(), &[]);
    screen.wait_for("other.txt");
    screen.send(b"\x1b[112;6u"); // Ctrl+Shift+P, Kitty keyboard protocol
    // The palette's own hint, and a command under its category.
    screen.wait_for("Type to search");
    screen.wait_for("Agent: List Agents");
    screen.send(b"\x1b");
    std::thread::sleep(Duration::from_millis(200));
    screen.send(b"\x1b[112;9u"); // Cmd+P
    screen.wait_for("Search files");
    screen.send(b"\x1b");
    std::thread::sleep(Duration::from_millis(200));
    screen.send(b"\x11");
    screen.wait_exit();
}

/// Ctrl and a digit, as a terminal with the Kitty keyboard protocol or CSI u reports it, shows
/// that tab (Ctrl+1 to 8) or the last (Ctrl+9), as in VS Code on a Mac.
#[test]
#[cfg(unix)]
fn pty_ctrl_digits_reported_by_the_terminal_show_the_tabs() {
    let dir = project();
    let mut screen = Screen::start(dir.path(), &["hello.txt", "other.txt"]);
    screen.wait_for("other contents");
    screen.send(b"\x1b[49;5u"); // Ctrl+1
    screen.wait_for("hello from a file");
    screen.wait_gone("other contents");
    screen.send(b"\x1b[50;5u"); // Ctrl+2
    screen.wait_for("other contents");
    screen.wait_gone("hello from a file");
    screen.send(b"\x1b[49;5u");
    screen.wait_for("hello from a file");
    screen.send(b"\x1b[57;5u"); // Ctrl+9: the last
    screen.wait_for("other contents");
    screen.send(b"\x1b[49;5u");
    screen.wait_for("hello from a file");
    // A number past the last tab does nothing.
    screen.send(b"\x1b[56;5u"); // Ctrl+8
    std::thread::sleep(Duration::from_millis(300));
    assert!(screen.contents().contains("hello from a file"));
    assert!(!screen.contents().contains("other contents"));
    screen.send(b"\x11");
    screen.wait_exit();
}

/// A legacy terminal's bytes for Ctrl+digit are other keys, which keep their meaning: Ctrl+3 is
/// Esc and Ctrl+2 is NUL, which show no tab; Ctrl+4 (0x1c) still splits the pane.
#[test]
#[cfg(unix)]
fn pty_legacy_control_bytes_keep_their_meaning_and_show_no_tab() {
    let dir = project();
    let mut screen = Screen::start(dir.path(), &["hello.txt", "other.txt"]);
    screen.wait_for("other contents");
    screen.send(b"\x1b"); // Ctrl+3, and Esc
    screen.send(b"\x00"); // Ctrl+2
    std::thread::sleep(Duration::from_millis(300));
    assert!(screen.contents().contains("other contents"));
    assert!(!screen.contents().contains("hello from a file"));
    screen.send(b"\x1c"); // Ctrl+4: split the pane
    let deadline = Instant::now() + WAIT;
    while screen.contents().matches("other contents").count() < 2 {
        assert!(
            Instant::now() < deadline,
            "the split never showed:\n{}",
            screen.contents()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!screen.contents().contains("hello from a file"));
    screen.send(b"\x11");
    screen.wait_exit();
}

#[test]
#[cfg(unix)]
fn pty_harness_setup_from_the_palette_saves_in_the_open_workspace() {
    let dir = project();
    let home = tempfile::tempdir().unwrap();
    let root = dir.path().join("study $one");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("hello.txt"), "hello from the workspace").unwrap();
    let mut screen = Screen::start_with(&root, &["hello.txt"], &[("HOME", home.path())]);
    screen.wait_for("hello from the workspace");
    screen.send(b"\x1b[112;6u");
    screen.wait_for("Type to search");
    screen.send(b"Set up project");
    screen.wait_for("Harness: Set up project");
    screen.send(b"\r");
    // The Project setup page, in place of a terminal: its questions, then the Review.
    screen.wait_for("What should this project deliver?");
    screen.send(b"Track calibration drift");
    click_on(&mut screen, "+ Add a criterion");
    screen.wait_for("A result you can check");
    screen.send(b"Three passing checks\r");
    screen.wait_for("1 Three passing checks");
    click_on(&mut screen, "[Next]");
    screen.wait_for("Who leads the work?");
    click_on(&mut screen, "[Next]");
    screen.wait_for("Draft, not saved");
    let file = root.join(cellix::harness::FILE_NAME);
    assert!(!file.exists());
    click_on(&mut screen, "[Save draft]");
    screen.wait_for("Saved .cellix/harness.json");
    screen.wait_for("Draft saved, not approved");
    let proposal = cellix::harness::read_file(&file).unwrap();
    assert_eq!(proposal.contract.objective, "Track calibration drift");
    assert_eq!(
        proposal.contract.acceptance_criteria,
        ["Three passing checks"]
    );
    assert!(!dir.path().join(cellix::harness::FILE_NAME).exists());
    screen.close();
    screen.wait_exit();
}

/// Windows has no Cmd key, nor the Kitty keyboard protocol that carries it.
#[test]
#[cfg(unix)]
fn pty_cmd_w_closes_the_tab_and_cmd_q_quits() {
    let dir = project();
    let mut screen = Screen::start(dir.path(), &["hello.txt"]);
    screen.wait_for("hello from a file");
    screen.send(b"\x1b[119;9u"); // Cmd+W, Kitty keyboard protocol
    let deadline = Instant::now() + WAIT;
    while screen.contents().contains("hello from a file") {
        assert!(Instant::now() < deadline, "the tab stayed open");
        std::thread::sleep(Duration::from_millis(20));
    }
    screen.send(b"\x1b[113;9u"); // Cmd+Q
    screen.wait_exit();
}

#[test]
fn pty_restores_the_terminal_on_exit() {
    let dir = project();
    let mut screen = Screen::start(dir.path(), &["hello.txt"]);
    screen.wait_for("hello from a file");
    assert!(screen.parser.lock().unwrap().screen().alternate_screen());
    screen.send(b"\x11");
    screen.wait_exit();
    let deadline = Instant::now() + WAIT;
    while screen.parser.lock().unwrap().screen().alternate_screen() {
        assert!(Instant::now() < deadline, "still on the alternate screen");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The pid of the server `look` lists (`cellix server ls --json`). A busy one that doesn't
/// answer in `ls`'s 2 s is listed without its facts, or not at all: asked again, as a person
/// would, for as long as a test waits.
#[cfg(unix)]
fn answered_pid(look: &dyn Fn() -> serde_json::Value) -> u64 {
    let deadline = Instant::now() + WAIT;
    loop {
        let said = look();
        if let Some(pid) = said["pid"].as_u64() {
            return pid;
        }
        assert!(
            Instant::now() < deadline,
            "the server never answered: {said}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Clicks a column into `words`, where the screen shows them, counting letters, not bytes.
#[cfg(unix)]
fn click_on(screen: &mut Screen, words: &str) {
    screen.wait_for(words);
    let contents = screen.contents();
    let (x, y) = contents
        .lines()
        .enumerate()
        .find_map(|(row, line)| Some((line[..line.find(words)?].chars().count(), row)))
        .unwrap_or_else(|| panic!("{words:?} isn't on screen:\n{contents}"));
    let (x, y) = (x + 2, y + 1);
    screen.send(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
}

/// Where `words` are on the screen, as the terminal's column and row.
#[cfg(unix)]
fn place_of(screen: &Screen, words: &str) -> (usize, usize) {
    let contents = screen.contents();
    contents
        .lines()
        .enumerate()
        .find_map(|(row, line)| Some((line.find(words)?, row)))
        .unwrap_or_else(|| panic!("{words:?} isn't on screen:\n{contents}"))
}

/// Cellix as an agent's `/ide` finds it, by the note it leaves in `home`.
#[cfg(unix)]
fn ide_of(
    home: &Path,
) -> tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<std::net::TcpStream>> {
    use tungstenite::client::IntoClientRequest;
    let folder = home.join(".claude/ide");
    let deadline = Instant::now() + WAIT;
    let (port, token) = loop {
        let note = std::fs::read_dir(&folder).ok().and_then(|notes| {
            notes.flatten().find_map(|note| {
                let path = note.path();
                let port: u16 = path.file_stem()?.to_str()?.parse().ok()?;
                let said = std::fs::read_to_string(&path).ok()?;
                let said: serde_json::Value = serde_json::from_str(&said).ok()?;
                Some((port, said["authToken"].as_str()?.to_string()))
            })
        });
        if let Some(note) = note {
            break note;
        }
        assert!(Instant::now() < deadline, "no note in {folder:?}");
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut request = format!("ws://127.0.0.1:{port}")
        .into_client_request()
        .unwrap();
    let headers = request.headers_mut();
    headers.insert("x-claude-code-ide-authorization", token.parse().unwrap());
    headers.insert("sec-websocket-protocol", "mcp".parse().unwrap());
    tungstenite::connect(request).unwrap().0
}

/// A press on a change's Accept that comes while the next one is being written takes neither:
/// it's found by the look at the input after that write, so the new one isn't acknowledged
/// before it. On Linux that look was given no time, read nothing, and the press accepted a
/// change nobody had seen (codex-review on ada17e45f, 6).
#[test]
#[cfg(unix)]
fn a_press_that_comes_as_a_change_is_written_accepts_nothing() {
    press_as_a_change_is_written(None);
}

/// Nor does one cut inside its own sequence, its start come during that write and its end only
/// once the new change is on the screen: the look at the input finds no press yet, and the
/// parser says one has begun (codex-review on 33769ec8a, 2).
#[test]
#[cfg(unix)]
fn a_press_cut_in_two_as_a_change_is_written_accepts_nothing() {
    press_as_a_change_is_written(Some(Cut::AfterAMove));
    press_as_a_change_is_written(Some(Cut::BeforeItsEnd));
    press_as_a_change_is_written(Some(Cut::AfterEsc));
}

/// The rest of a press that comes more than a second late is dropped, the window having gone on
/// by itself meanwhile; a resize between doesn't take its place, and a fresh press answers.
#[test]
#[cfg(unix)]
fn the_rest_of_a_press_that_comes_too_late_is_dropped() {
    press_as_a_change_is_written(Some(Cut::Late));
}

/// Only what's cut inside a sequence waits, and only for a second: a paste that comes in pieces
/// is taken whole however slow, as is a letter of two bytes, Esc acts at once, and what's typed after Alt+[ or Alt+] comes as
/// it did.
#[test]
#[cfg(unix)]
fn a_slow_paste_and_keys_that_look_unfinished_come_as_before() {
    let dir = project();
    let path = dir.path().join("typed.txt");
    std::fs::write(&path, "").unwrap();
    let mut screen = Screen::start(dir.path(), &["typed.txt"]);
    screen.wait_for("typed.txt");
    screen.wait_for("Ln 1");
    let late = || std::thread::sleep(Duration::from_millis(1500));
    screen.send(b"\x1b[200~one ");
    late();
    screen.send(b"two\x1b[201~");
    screen.wait_for("one two");
    screen.send(b"\x1b]");
    late();
    screen.send(b" three");
    screen.wait_for("one two three");
    // The first letter after Alt+[ ends a sequence, as it always has.
    screen.send(b"\x1b[");
    late();
    screen.send(b"x four");
    screen.wait_for("one two three four");
    // A letter's own bytes, cut in two behind whole ones, are no sequence: it's typed text.
    screen.send(b" caf\xc3");
    late();
    screen.send(b"\xa9!");
    screen.wait_for("four caf\u{e9}!");
    screen.send(b"\x13"); // Ctrl+S
    let deadline = Instant::now() + WAIT;
    while !std::fs::read_to_string(&path).is_ok_and(|text| text.contains("four caf\u{e9}!")) {
        assert!(Instant::now() < deadline, "not saved whole");
        std::thread::sleep(Duration::from_millis(20));
    }
    // Given up on, its end is dropped, and what's typed right after it isn't.
    screen.send(b"\x1b[<35;40;15M\x1b[");
    late();
    screen.send(b"A five");
    screen.wait_for("caf\u{e9}! five");
    screen.send(b"\x06"); // Ctrl+F
    screen.wait_for("Find");
    let asked = Instant::now();
    screen.send(b"\x1b");
    screen.wait_gone("Find");
    assert!(asked.elapsed() < Duration::from_secs(1), "Esc waited");
}

/// What's cut in two and ends more than a second late is dropped only where it could answer
/// something: a key pressed or repeated, and a button going down. All else comes as it ends, by
/// what it turns out to be: macOS and Linux each read with a source of their own, and this is
/// both.
#[test]
#[cfg(unix)]
fn only_a_late_press_is_dropped_of_all_that_comes_late() {
    let dir = project();
    let trace = dir.path().join("trace.txt");
    let env = [("CELLIX_INPUT_TRACE", trace.as_path())];
    let mut screen = Screen::start_with(dir.path(), &["hello.txt"], &env);
    screen.wait_for("hello from a file");
    let traced = || std::fs::read_to_string(&trace).unwrap_or_default();
    let after = |from: usize, words: &str| {
        let deadline = Instant::now() + WAIT;
        while !traced()[from..].contains(words) {
            let since = traced()[from..].to_string();
            assert!(Instant::now() < deadline, "no {words:?}:\n{since}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let (dropped, given) = (false, true);
    for (start, end, read, comes) in [
        ("[1;2", "A", "Up Press", dropped),
        ("[1;1:2", "A", "Up Repeat", dropped),
        ("[1;1:3", "A", "Up Release", given),
        ("[97;1", "u", "char Press", dropped),
        ("[<0;50;15", "M", "mouse Down(Left)", dropped),
        ("[<2;50;15", "M", "mouse Down(Right)", dropped),
        ("[<0;50;15", "m", "mouse Up(Left)", given),
        ("[<32;50;15", "M", "mouse Drag(Left)", given),
        ("[<35;50;15", "M", "mouse Moved", given),
        ("[<65;50;15", "M", "mouse ScrollDown", given),
        ("[", "O", "focus lost", given),
        ("[20", "0~x\x1b[201~", "paste of 1 chars", given),
        // Last: back in front, Cellix asks the terminal its colour, and what comes while it
        // waits for that is lost, which is another matter.
        ("[", "I", "focus gained", given),
    ] {
        let from = traced().len();
        // Behind something whole, so the read that takes it returns.
        screen.send(format!("\x1b[<35;40;15M\x1b{start}").as_bytes());
        after(from, "gives up on");
        let from = traced().len();
        // And a key after it, which comes whatever became of it.
        screen.send(format!("{end}\x1b[6~").as_bytes());
        after(from, "PageDown Press");
        let came = traced()[from..].contains(read);
        assert_eq!(came, comes, "{read}:\n{}", &traced()[from..]);
    }
    screen.close();
    let _ = screen.wait_end();
}

/// The first bytes of a paste, or of a press, leave the window going until the rest comes: it
/// takes a resize meanwhile, and gives up on a press by itself (to-do #313).
#[test]
#[cfg(unix)]
fn part_of_a_paste_or_a_press_leaves_the_window_going() {
    let dir = project();
    std::fs::write(dir.path().join("typed.txt"), "").unwrap();
    let mut screen = Screen::start(dir.path(), &["typed.txt"]);
    screen.wait_for("Ln 1");
    screen.send(b"\x1b[200~one ");
    std::thread::sleep(Duration::from_millis(300));
    // Its last row, which says this, goes with the rows cut off, until it's drawn again.
    screen.resize((100, 24));
    screen.wait_for("Ln 1");
    screen.send(b"two\x1b[201~");
    screen.wait_for("one two");
    press_as_a_change_is_written(Some(Cut::LateAlone));
}

/// A stop with part of a paste read: the window isn't held in a read, sees the stop, and keeps
/// what it has to, here a waiting file's comment. Held there, it was ended by the stop's watch
/// two seconds on, and the comment was lost (to-do #313).
#[test]
#[cfg(unix)]
fn a_stop_in_the_midst_of_a_paste_keeps_a_waited_files_comment() {
    let dir = project();
    let cache = tempfile::tempdir().unwrap();
    let plan = dir.path().join("plan.md");
    std::fs::write(&plan, "# Plan\nstep\n").unwrap();
    let env = [("XDG_CACHE_HOME", cache.path())];
    let mut screen = Screen::start_with(dir.path(), &["--wait", "plan.md"], &env);
    screen.wait_for("step");
    screen.send(b"\x1bc"); // Alt+C on line 1
    screen.wait_for("Comment on line 1");
    screen.send(b"nice\r");
    screen.wait_for("\u{25c6}");
    screen.send(b"\x1b[200~one ");
    std::thread::sleep(READ);
    // Still this test's child, not waited for, so the number is still its own.
    assert!(screen.child.try_wait().unwrap().is_none());
    screen.signal(libc::SIGTERM);
    screen.wait_exit();
    let text = std::fs::read_to_string(&plan).unwrap();
    assert!(text.ends_with("- Line 1: nice\n"), "lost: {text:?}");
}

/// Within the time an Esc is held for what follows it, with some to spare.
#[cfg(unix)]
const ESC_SOON: Duration = Duration::from_millis(40);

/// A page to type on, whose input's cuts are proven by its trace.
#[cfg(unix)]
struct CutInput {
    dir: tempfile::TempDir,
    home: tempfile::TempDir,
    screen: Screen,
}

#[cfg(unix)]
impl CutInput {
    fn start() -> Self {
        let dir = project();
        std::fs::write(dir.path().join("typed.txt"), "").unwrap();
        let home = tempfile::tempdir().unwrap();
        let trace = home.path().join("trace.txt");
        let env = [("CELLIX_INPUT_TRACE", trace.as_path())];
        let mut screen = Screen::start_with(dir.path(), &["typed.txt"], &env);
        screen.wait_for("Ln 1");
        Self { dir, home, screen }
    }

    /// How often the window took Esc for a press from `from` on.
    fn escs_taken(&self, from: usize) -> usize {
        self.since(from).matches("window takes key Esc").count()
    }

    /// The trace from `from` on.
    fn since(&self, from: usize) -> String {
        let all = std::fs::read_to_string(self.home.path().join("trace.txt"));
        all.unwrap_or_default()[from..].to_owned()
    }

    /// What the window read from `from` on, in order.
    fn read(&self, from: usize) -> Vec<String> {
        (self.since(from).lines())
            .filter_map(|line| line.split_once(" window read "))
            .filter(|(_, what)| !what.starts_with("gives "))
            .map(|(_, what)| what.to_owned())
            .collect()
    }

    /// Saves the page, whose text has to be `text`, but for the last line's end.
    fn has(&mut self, text: &str, what: &str) {
        self.screen.send(b"\x13"); // Ctrl+S
        let path = self.dir.path().join("typed.txt");
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let saved = std::fs::read_to_string(&path).unwrap();
            if saved.trim_end_matches('\n') == text {
                return;
            }
            let shown = self.screen.contents();
            let late = Instant::now() >= deadline;
            assert!(!late, "{what}: {saved:?}, not {text:?}\n{shown}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// An empty page again, and all that was sent read.
    fn clear(&mut self) {
        let from = self.since(0).len();
        self.screen.send(b"\x01\x7f"); // Ctrl+A, Backspace
        let deadline = Instant::now() + WAIT;
        while !(self.read(from).iter()).any(|what| what.starts_with("key Backspace")) {
            assert!(
                Instant::now() < deadline,
                "never cleared: {}",
                self.since(from)
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        self.has("", "cleared");
        std::thread::sleep(Duration::from_millis(100));
    }

    /// Sends `parts`, each so many milliseconds after the one before, on an empty page. The window
    /// has to read `read` and nothing else, and the page to hold `text`. A try shows that only
    /// where a read ended at each cut, with so many bytes begun, by the trace, and where those that
    /// should come within an Esc's time did; another is made where it doesn't.
    fn gives(&mut self, parts: &[(&[u8], u64, usize)], read: &[&str], text: &str) {
        self.gives_asked(parts, read, text, false);
    }

    /// The same, sent as the terminal has just been asked its colour, if it's to be `asked`.
    fn gives_asked(
        &mut self,
        parts: &[(&[u8], u64, usize)],
        read: &[&str],
        text: &str,
        asked: bool,
    ) {
        let what = format!("{parts:?}, asked {asked}");
        for _ in 0..20 {
            self.clear();
            if asked {
                come_back_asked(&mut self.screen, b"\x1b[I");
            }
            let from = self.since(0).len();
            let mut in_time = true;
            for (part, after, _) in parts {
                let waited = Instant::now();
                let after = Duration::from_millis(*after);
                // The guard's jobs run where a sleep this short may be three times as long, and
                // the Esc's time is up: so it's waited out awake.
                while after < ESC_SOON && waited.elapsed() < after {
                    std::hint::spin_loop();
                }
                std::thread::sleep(after.saturating_sub(waited.elapsed()));
                self.screen.send(part);
                in_time &= after >= ESC_SOON || waited.elapsed() < ESC_SOON;
            }
            let escs = read.iter().filter(|key| key.starts_with("key Esc")).count();
            let deadline = Instant::now() + Duration::from_secs(10);
            // One that may start an answer is taken once the question has had its time.
            while (self.read(from).len() < read.len() || self.escs_taken(from) < escs)
                && Instant::now() < deadline
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            // Anything more would come by now, an Esc that was held too.
            std::thread::sleep(Duration::from_millis(200));
            let trace = self.since(from);
            let mut rest = trace.as_str();
            let cut = parts.iter().filter(|(_, _, begun)| *begun > 0).all(|part| {
                let mark = format!("window waits {} bytes into an input", part.2);
                let found = rest.split_once(&mark);
                rest = found.map_or("", |(_, after)| after);
                found.is_some()
            });
            if !in_time || !cut {
                continue;
            }
            assert_eq!(self.read(from), read, "{what}:\n{trace}");
            // What was read is what was pressed: an Esc that came as two is one.
            assert_eq!(self.escs_taken(from), escs, "{what}:\n{trace}");
            self.has(text, &what);
            return;
        }
        panic!("never cut there: {what}\n{}", self.since(0));
    }

    fn end(mut self) {
        self.screen.close();
        let _ = self.screen.wait_end();
    }
}

/// A read that ends right after a sequence's Esc, or a person's Esc and that one, takes nothing
/// from it: the window's going behind another is heard, and a paste is one paste, with no letter
/// typed of either. An Esc that's a key stays one, whatever comes right after it (to-do #313,
/// codex-review on 3f6bc3482, 3, and 045f2a8fd, 1). Each cut byte by byte is the fork's own test,
/// `a_sequence_cut_anywhere_is_whole`; here the window's loop is what holds them.
#[test]
#[cfg(unix)]
fn a_sequence_cut_after_its_esc_is_whole() {
    let mut input = CutInput::start();
    let (esc, char) = ("key Esc Press", "key char Press");
    let paste = b"[200~one\rtwo\x1b[201~";
    let (one, two): (&[u8], &[u8]) = (b"\x1b", b"\x1b\x1b");
    input.gives(&[(one, 0, 1), (b"[O", 15, 0)], &["focus lost"], "");
    input.gives(
        &[(one, 0, 1), (paste, 15, 0)],
        &["paste of 7 chars"],
        "one\ntwo",
    );
    input.gives(&[(two, 0, 1), (b"[O", 15, 0)], &[esc, "focus lost"], "");
    input.gives(
        &[(two, 0, 1), (paste, 15, 0)],
        &[esc, "paste of 7 chars"],
        "one\ntwo",
    );
    // Keys, in their order: a letter, a `[`, which the page closes as one typed, and nothing.
    input.gives(&[(one, 0, 1), (b"j", 15, 0)], &[esc, char], "j");
    input.gives(&[(two, 0, 1), (b"j", 15, 0)], &[esc, char], "j");
    let e = "\u{e9}".as_bytes();
    let three = [(one, 0, 1), (&b"["[..], 15, 2), (e, 15, 0)];
    input.gives(&three, &[esc, char, char], "[\u{e9}]");
    input.gives(&[(one, 0, 1), (b"[", 15, 2)], &[esc, char], "[]");
    input.gives(&[(one, 0, 1)], &[esc], "");
    input.gives(&[(two, 0, 1)], &[esc], "");
    input.end();
}

/// The same of an Esc and what comes behind it while the terminal is asked its colour, and has
/// what may start its answer held for that: an Esc that came as two bytes is taken once.
#[test]
#[cfg(unix)]
fn an_esc_that_comes_as_two_is_one_press_while_the_colour_is_asked() {
    let mut input = CutInput::start();
    let (esc, char) = ("key Esc Press", "key char Press");
    let (one, two): (&[u8], &[u8]) = (b"\x1b", b"\x1b\x1b");
    for press in [one, two] {
        input.gives_asked(&[(press, 0, 1), (b"j", 15, 0)], &[esc, char], "j", true);
        input.gives_asked(&[(press, 0, 1)], &[esc], "", true);
    }
    let lost = [esc, "focus lost"];
    input.gives_asked(&[(two, 0, 1), (b"[O", 15, 0)], &lost, "", true);
    input.end();
}

/// Cut after its Esc and once more, longer than an Esc is held: from where it can only be a paste
/// or the mouse's, and from a paste's first digit, it's what it would be had the Esc come with it.
/// Given back as keys, a paste was typed with its Enters, which sends a prompt. A release comes
/// however late, so no drag is left hanging (to-do #313, codex-review on 562894922, 2).
#[test]
#[cfg(unix)]
fn a_sequence_cut_twice_is_no_typing() {
    let mut input = CutInput::start();
    let esc = &b"\x1b"[..];
    let paste = b"\x1b[200~one\rtwo\x1b[201~";
    // A paste has no limit; a press has a second.
    for (cut, after) in [(3, 100), (5, 100), (5, 1300)] {
        let parts = [
            (esc, 0, 1),
            (&paste[1..cut], 15, cut),
            (&paste[cut..], after, 0),
        ];
        input.gives(&parts, &["paste of 7 chars"], "one\ntwo");
    }
    // Anything but the rest of it is its own, and what there was were keys.
    let (key, char) = ("key Esc Press", "key char Press");
    let parts = [(esc, 0, 1), (&b"[2"[..], 15, 3), (&b"a"[..], 200, 0)];
    input.gives(&parts, &[key, char, char, char], "[2a]");
    let parts = [(esc, 0, 1), (&b"[200"[..], 15, 5), (&b"\x1b[O"[..], 15, 0)];
    let read = [key, char, char, char, char, "focus lost"];
    input.gives(&parts, &read, "[200]");
    let down = b"\x1b[<0;60;10M";
    let parts = [(esc, 0, 1), (&down[1..8], 15, 8), (&down[8..], 100, 0)];
    input.gives(&parts, &["mouse Down(Left)"], "");
    let up = b"\x1b[<0;60;10m";
    let parts = [(esc, 0, 1), (&up[1..10], 15, 10), (&up[10..], 1300, 0)];
    input.gives(&parts, &["mouse Up(Left)"], "");
    input.end();
}

/// Esc by itself, in a window where nothing else goes on, is a key within its own short time, and
/// a `[` that comes 150 ms after it is typed. The loop slept on the wait it had worked out before
/// it read the Esc, to the caret's next blink, and a `[` till then still joined it (to-do #313,
/// codex-review on 562894922, 1). A busy machine may be late with it twice in ten.
#[test]
#[cfg(unix)]
fn an_esc_alone_is_a_key_at_once_in_an_idle_window() {
    let mut input = CutInput::start();
    let mut late = Vec::new();
    for round in 0..10 {
        input.clear();
        // Each at another moment of the blink.
        std::thread::sleep(Duration::from_millis(700 + round * 53));
        let from = input.since(0).len();
        input.screen.send(b"\x1b");
        std::thread::sleep(Duration::from_millis(150));
        let alone = input.read(from) == ["key Esc Press"];
        if !alone {
            late.push(input.since(from));
        }
        input.screen.send(b"[O");
        std::thread::sleep(READ);
        if alone {
            input.has("[O]", "after an Esc's time");
        }
    }
    let times = late.len();
    assert!(times <= 2, "late {times} times: {}", late.join("\n--\n"));
    input.end();
}

/// Where a press is cut in two.
#[cfg(unix)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Cut {
    /// All but the letter that ends it, in one write after a pointer's move, which is whole.
    AfterAMove,
    /// The same with no move before it.
    BeforeItsEnd,
    /// Its first byte alone, which is Esc.
    AfterEsc,
    /// As the first, and the rest comes more than a second later, after a resize.
    Late,
    /// The same with no move before it.
    LateAlone,
}

/// Waits till Cellix stands in a write to a terminal that isn't reading: no more room for a
/// second.
#[cfg(unix)]
fn stuck_in_a_write(screen: &Screen) {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    let name = (screen.pty.as_ref().unwrap().master.tty_name()).expect("the terminal's name");
    let terminal = std::fs::OpenOptions::new()
        .write(true)
        .custom_flags(libc::O_NOCTTY)
        .open(name)
        .unwrap();
    let full = || {
        let mut look = libc::pollfd {
            fd: terminal.as_raw_fd(),
            events: libc::POLLOUT,
            revents: 0,
        };
        // SAFETY: one descriptor, open, in a struct that outlives the call, and no waiting.
        unsafe { libc::poll(&raw mut look, 1, 0) == 0 }
    };
    let deadline = Instant::now() + WAIT;
    let mut since = None;
    while since.is_none_or(|at: Instant| at.elapsed() < Duration::from_secs(1)) {
        since = full().then(|| since.unwrap_or_else(Instant::now));
        assert!(Instant::now() < deadline, "the terminal never filled");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(unix)]
fn press_as_a_change_is_written(cut: Option<Cut>) {
    let late = matches!(cut, Some(Cut::Late | Cut::LateAlone));
    use tungstenite::Message;
    let dir = project();
    let home = dir.path().join("agents-home");
    std::fs::create_dir(&home).unwrap();
    let path = dir.path().join("wide.rs");
    std::fs::write(&path, "fn main() {}\n").unwrap();
    // More than a terminal holds unread: 64 KB on Linux, with each number in a colour.
    let page = |tag: &str| {
        let line = |n: usize| {
            let numbers: String = (0..50).map(|m| format!("{}, ", (n + m) % 10)).collect();
            format!(
                "const {}_{n}: [u8; 50] = [{numbers}];\n",
                tag.to_uppercase()
            )
        };
        (0..120).map(line).collect::<String>()
    };
    let trace = dir.path().join("trace");
    let env: [(&str, &Path); 3] = [
        ("HOME", &home),
        ("CLAUDE_CONFIG_DIR", Path::new("")),
        ("CELLIX_INPUT_TRACE", &trace),
    ];
    // What came and went, in order, for a failure to show.
    let traced = || {
        let all = std::fs::read_to_string(&trace).unwrap_or_default();
        let lines: Vec<&str> = all.lines().collect();
        lines[lines.len().saturating_sub(60)..].join("\n")
    };
    let said = (Colour::default(), Answers::default());
    let mut screen = Screen::start_at(dir.path(), &["wide.rs"], &env, said, (240, 110));
    screen.wait_for("fn main");
    let mut agent = ide_of(&home);
    let (reply, replies) = std::sync::mpsc::channel();
    let ask = |id: u32, text: &str| {
        let call = serde_json::json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": "openDiff", "arguments": {
                "old_file_path": path, "new_file_path": path, "new_file_contents": text,
                "tab_name": "a"}}});
        Message::text(call.to_string())
    };
    agent.send(ask(1, &page("first"))).unwrap();
    screen.wait_for("FIRST_9");
    screen.wait_for("[Accept]");
    std::thread::sleep(Duration::from_secs(1));
    // The title's own, which answers at once: a hunk's waits to have stood a moment.
    let press_on_accept = |screen: &Screen| {
        let parser = screen.parser.lock().unwrap();
        let shown = parser.screen();
        let at = |row: u16, column: u16| {
            (column..column + 8)
                .filter_map(|x| shown.cell(row, x))
                .map(vt100::Cell::contents)
                .collect::<String>()
        };
        let (x, y) = (0..110)
            .flat_map(|row| (0..232).map(move |column| (column, row)))
            .find(|&(column, row)| at(row, column) == "[Accept]")
            .expect("the title's Accept");
        format!("\x1b[<0;{0};{1}M\x1b[<0;{0};{1}m", x + 3, y + 1)
    };
    let press = press_on_accept(&screen);
    let (first, rest) = press.split_at(match cut {
        None => press.len(),
        Some(Cut::AfterEsc) => 1,
        Some(_) => press.find('M').unwrap(),
    });
    let first = match cut {
        Some(Cut::AfterAMove | Cut::Late) => format!("\x1b[<35;120;60M{first}"),
        _ => first.to_string(),
    };
    // The terminal stops reading, the next change comes, and its write waits.
    let gate = screen.gate.clone();
    let shut = gate.lock().unwrap();
    agent.send(ask(2, &page("second"))).unwrap();
    std::thread::spawn(move || {
        while let Ok(Message::Text(text)) = agent.read() {
            let said: serde_json::Value = serde_json::from_str(&text).unwrap();
            let _ = reply.send((said["id"].as_u64(), text.to_string()));
        }
    });
    // The change is being written, and waits.
    stuck_in_a_write(&screen);
    screen.send(first.as_bytes());
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        !screen.contents().contains("SECOND_"),
        "still being written"
    );
    drop(shut);
    screen.wait_for("SECOND_9");
    if late {
        // The window gives up on it with nothing more coming in, and acknowledges what it shows.
        let deadline = Instant::now() + WAIT;
        while !(traced().split_once("gives up on"))
            // A window drawn from the workspace's state has no frames to acknowledge.
            .is_some_and(|(_, after)| {
                after.contains("window sends Ack") || after.contains("window presented frame 0 ")
            })
        {
            assert!(Instant::now() < deadline, "held for good:\n{}", traced());
            std::thread::sleep(Duration::from_millis(20));
        }
        // It slept meanwhile rather than ask over and over.
        let turns = traced().matches("more for an input's end").count();
        assert!((1..200).contains(&turns), "{turns} turns in a second");
        screen.resize((236, 110));
        std::thread::sleep(Duration::from_millis(500));
    } else {
        // Past the look that comes after the write, and well within the second.
        std::thread::sleep(Duration::from_millis(200));
    }
    let mut rest = rest;
    if late {
        // Its end alone gives nothing, and the window goes on without waiting for more.
        let (end, release) = rest.split_at(1);
        screen.send(end.as_bytes());
        std::thread::sleep(Duration::from_millis(300));
        let drawn = || traced().matches("window presented").count();
        let (before, deadline) = (drawn(), Instant::now() + WAIT);
        while drawn() == before {
            assert!(Instant::now() < deadline, "stands still:\n{}", traced());
            std::thread::sleep(Duration::from_millis(20));
        }
        rest = release;
    }
    if !rest.is_empty() {
        screen.send(rest.as_bytes());
    }
    let second = |wait: Duration| {
        let until = Instant::now() + wait;
        while let Ok((id, text)) =
            replies.recv_timeout(until.saturating_duration_since(Instant::now()))
        {
            if id == Some(2) {
                return Some(text);
            }
        }
        None
    };
    let answered = second(Duration::from_secs(2));
    assert!(answered.is_none(), "accepted unseen:\n{}", traced());
    if cut == Some(Cut::AfterEsc) {
        // Esc was a key, and the rest were letters.
        return;
    }
    let shown = screen.contents();
    // A window drawn from the workspace's state names what the new change still needs: it's
    // accepted only once every row of it has been on the screen.
    let unread = "Scroll through all of the change first";
    let refused = shown.contains("was replaced") || shown.contains(unread);
    assert_eq!(refused, !late, "{shown}\n{}", traced());
    if !shown.contains("was replaced") {
        for (wheel, until) in [("65", "End of proposed changes"), ("64", "SECOND_0:")] {
            for _ in 0..200 {
                if screen.contents().contains(until) {
                    break;
                }
                screen.send(format!("\x1b[<{wheel};150;40M").as_bytes());
                std::thread::sleep(Duration::from_millis(40));
            }
            screen.wait_for(until);
            std::thread::sleep(READ * 3);
        }
    }
    let press = press_on_accept(&screen);
    screen.send(press.as_bytes());
    let answered = second(WAIT).unwrap_or_else(|| panic!("no answer:\n{}", screen.contents()));
    assert!(answered.contains("FILE_SAVED"), "{answered}");
}

/// Ghostty and xterm keep a Shift+click for their own selection unless the program asks for
/// it with XTSHIFTESCAPE, so Cellix asks as it starts and hands it back as it ends; a
/// Shift+click on a page then selects from the click before it, with the buttons for a
/// comment beside it.
#[test]
#[cfg(unix)]
fn pty_a_shift_click_on_a_page_selects_from_the_click_before() {
    let dir = project();
    let page = "# Scan\n\nThe first words.\n\n- an item\n\n> a quote\n\nThe last words.\n";
    std::fs::write(dir.path().join("scan.md"), page).unwrap();
    let mut screen = Screen::start(dir.path(), &["scan.md"]);
    screen.wait_for("The last words.");
    assert!(written(&screen).contains("\x1b[>1s"), "asks for Shift");
    let (x, y) = place_of(&screen, "first words");
    screen.send(format!("\x1b[<0;{};{}M\x1b[<0;{};{}m", x + 1, y + 1, x + 1, y + 1).as_bytes());
    let (x, y) = place_of(&screen, "last words.");
    let x = x + "last words".len();
    // The mouse's report with Shift held: 4 in its button.
    screen.send(format!("\x1b[<4;{};{}M\x1b[<4;{};{}m", x + 1, y + 1, x + 1, y + 1).as_bytes());
    screen.wait_for("Ask (Alt");
    screen.send(b"\x11"); // Ctrl+Q
    screen.wait_exit();
    let deadline = Instant::now() + WAIT;
    while !written(&screen).contains("\x1b[>0s") {
        assert!(Instant::now() < deadline, "Shift was never handed back");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Two cells of a page's table taken with a drag, as a terminal sends one (a press, the
/// pointer moving with the button held, a release), then a right click where the pointer
/// stopped, past the last cell's words but still in that cell: the selection stays, the menu
/// offers Merge Cells, and choosing it merges them in the file. The right click once put the
/// caret there instead, as a press past a cell's last letter landed just outside what the
/// selection held, so the menu had no Merge Cells.
#[test]
#[cfg(unix)]
fn pty_cells_dragged_across_stay_selected_under_a_right_click_and_merge() {
    let dir = project();
    let page = "# Results\n\n| Model | Alpha | Beta |\n|-------|-------|------|\n\
                | Base  | 12    | 34   |\n| Large | 56    | 78   |\n\nAfter the table.\n";
    std::fs::write(dir.path().join("note.md"), page).unwrap();
    let mut screen = Screen::start(dir.path(), &["note.md"]);
    screen.wait_for("After the table.");
    let (ax, ay) = cell_of(&screen, "Alpha").unwrap();
    let (bx, by) = cell_of(&screen, "Beta").unwrap();
    screen.send(format!("\x1b[<0;{ax};{ay}M").as_bytes());
    for x in ax + 1..=bx + 1 {
        // 32 is motion, with the left button (0) held.
        screen.send(format!("\x1b[<32;{x};{by}M").as_bytes());
        std::thread::sleep(Duration::from_millis(15));
    }
    screen.send(format!("\x1b[<0;{};{by}m", bx + 1).as_bytes());
    std::thread::sleep(Duration::from_millis(200));
    // On the space after "Beta", inside its cell's line.
    let x = bx + "Beta".len() as u16;
    screen.send(format!("\x1b[<2;{x};{by}M\x1b[<2;{x};{by}m").as_bytes());
    screen.wait_for("Merge Cells");
    let (mx, my) = cell_of(&screen, "Merge Cells").unwrap();
    let mx = mx + 1;
    screen.send(format!("\x1b[<0;{mx};{my}M\x1b[<0;{mx};{my}m").as_bytes());
    screen.wait_for("Make this an HTML table?");
    screen.send(b"\r");
    screen.wait_for("Alpha Beta");
    screen.send(b"\x13"); // Ctrl+S
    screen.wait_for("Saved note.md");
    screen.send(b"\x11"); // Ctrl+Q
    screen.wait_exit();
    let saved = std::fs::read_to_string(dir.path().join("note.md")).unwrap();
    assert!(
        saved.contains("<th colspan=\"2\" align=\"center\">Alpha Beta</th>"),
        "{saved}"
    );
}

/// A fake terminal that says it speaks Kitty graphics, so the binary takes the pixel path
/// with real fonts. Returns once it has sent a tile with this size marker. Windows asks the
/// terminal nothing, so it never takes this path.
#[cfg(unix)]
fn expect_tiles(pixels: (u16, u16), reply: &[u8], tile_marker: &[u8]) {
    let dir = project();
    let pty = native_pty_system()
        .openpty(PtySize {
            rows: 12,
            cols: 40,
            pixel_width: pixels.0,
            pixel_height: pixels.1,
        })
        .unwrap();
    let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_cellix"));
    command.env("SHELL", "/bin/sh");
    // A TERM of the harness's (this machine's Ghostty) would put the binary on its
    // Ghostty path, whose tiles are sized with the person's padding, where this test's
    // size marker is for the plain path: give the binary a plain terminal.
    command.env("TERM", "xterm-256color");
    command.env("XDG_CACHE_HOME", test_cache(dir.path()));
    test_home(&mut command, dir.path());
    command.cwd(dir.path());
    command.arg("hello.txt");
    let mut child = pty.slave.spawn_command(command).unwrap();
    let mut reader = pty.master.try_clone_reader().unwrap();
    let mut input = pty.master.take_writer().unwrap();
    let raw = Arc::new(Mutex::new(Vec::new()));
    let sink = raw.clone();
    std::thread::spawn(move || {
        let mut buf = [0; 65536];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            sink.lock().unwrap().extend_from_slice(&buf[..n]);
        }
    });
    let contains = |needle: &[u8]| {
        let raw = raw.lock().unwrap();
        raw.windows(needle.len()).any(|w| w == needle)
    };
    let deadline = Instant::now() + WAIT;
    while !contains(b"a=q") {
        assert!(Instant::now() < deadline, "no graphics query");
        std::thread::sleep(Duration::from_millis(5));
    }
    input.write_all(reply).unwrap();
    input.flush().unwrap();
    let deadline = Instant::now() + WAIT;
    while !(contains(b"a=t,f=24") && contains(tile_marker)) {
        assert!(Instant::now() < deadline, "no tiles sent");
        std::thread::sleep(Duration::from_millis(20));
    }
    input.write_all(b"\x11").unwrap();
    input.flush().unwrap();
    exits_well(&mut child, &raw, WAIT);
}

#[test]
#[cfg(unix)]
fn pty_pixel_tier_sends_tiles_when_the_terminal_supports_graphics() {
    expect_tiles(
        (40 * 10, 12 * 20),
        b"\x1b_Gi=31;OK\x1b\\\x1b[?62c",
        b"s=400,v=20",
    );
}

/// Zellij can report no pixels in the window size but answers `CSI 16t`.
#[test]
#[cfg(unix)]
fn pty_pixel_tier_uses_the_reported_cell_size_without_window_pixels() {
    expect_tiles(
        (0, 0),
        b"\x1b[6;37;17t\x1b_Gi=31;OK\x1b\\\x1b[?62c",
        b"s=680,v=37",
    );
}

/// A press reported in pixels lands on the line under the pointer after the window has
/// changed size, in a terminal whose window is taller than its rows: one that counts its
/// padding or a tab bar in the height it reports. The cell's height was taken at each resize
/// as the window's pixels over its rows, two or three pixels too tall here, so low in the
/// window a press landed lines above the pointer until some later resize happened to guess
/// right. The terminal says its cell size exactly, and is asked again once the size settles.
#[test]
#[cfg(unix)]
fn pty_a_press_in_pixels_lands_on_its_line_after_a_resize() {
    // Keep host preferences out of the geometry fixture. At 110% the
    // fitted rows grow from 30 to 31 px, so 430 px legitimately crosses a
    // line. Exercise both sizes at points inside the same row before and
    // after resizing, still well below where padding would skew the click.
    for (zoom, press) in [
        (100, &b"\x1b[<0;701;431M\x1b[<0;701;431m"[..]),
        (110, &b"\x1b[<0;701;446M\x1b[<0;701;446m"[..]),
    ] {
        check_pixel_press_after_resize(zoom, press, Duration::ZERO);
    }
}

/// The same, where the terminal answers the cell's size after Cellix has stopped waiting for
/// it, as one over a slow SSH link does: the answer that comes late is taken all the same, and
/// the press lands on its line, not on the guess from the window's pixels, rows two or three
/// pixels too tall (claude-2's flake under load, 2026-12-20).
#[test]
#[cfg(unix)]
fn pty_a_press_in_pixels_lands_on_its_line_when_the_cell_size_comes_late() {
    check_pixel_press_after_resize(
        100,
        b"\x1b[<0;701;431M\x1b[<0;701;431m",
        Duration::from_millis(400),
    );
}

/// Presses at `press` before and after a resize; every answer after the first comes `late`.
#[cfg(unix)]
fn check_pixel_press_after_resize(zoom: u16, press: &[u8], late: Duration) {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join(".config/cellix");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("settings.json"),
        format!(r#"{{"interface_size":{zoom}}}"#),
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let text: String = (1..=40).map(|n| format!("line {n}\n")).collect();
    let file = dir.path().join("lines.txt");
    std::fs::write(&file, text).unwrap();
    // Cells of 10 by 20, and 90 pixels of the window that aren't rows.
    let size = |rows: u16| PtySize {
        rows,
        cols: 100,
        pixel_width: 1000,
        pixel_height: rows * 20 + 90,
    };
    let pty = native_pty_system().openpty(size(30)).unwrap();
    let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_cellix"));
    command.env("HOME", home.path());
    command.env("SHELL", "/bin/sh");
    command.env("XDG_CACHE_HOME", test_cache(dir.path()));
    command.cwd(dir.path());
    command.arg("lines.txt");
    let mut child = pty.slave.spawn_command(command).unwrap();
    let mut reader = pty.master.try_clone_reader().unwrap();
    let input: Input = Arc::new(Mutex::new(pty.master.take_writer().unwrap()));
    let raw = Arc::new(Mutex::new(Vec::new()));
    let sink = raw.clone();
    std::thread::spawn(move || {
        let mut buf = [0; 65536];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            sink.lock().unwrap().extend_from_slice(&buf[..n]);
        }
    });
    // The terminal: every time it's asked what it is, it says its cell size first, and the
    // first time that it draws pictures and reports the mouse in pixels.
    let answered = Arc::new(Mutex::new(0usize));
    {
        let (raw, input, answered) = (raw.clone(), input.clone(), answered.clone());
        std::thread::spawn(move || {
            loop {
                let asked = {
                    let raw = raw.lock().unwrap();
                    raw.windows(3).filter(|w| *w == b"\x1b[c").count()
                };
                let mut done = answered.lock().unwrap();
                while *done < asked {
                    if *done > 0 && !late.is_zero() {
                        std::thread::sleep(late);
                    }
                    let mut reply = b"\x1b[6;20;10t".to_vec();
                    if *done == 0 {
                        reply.extend_from_slice(b"\x1b[?1016;2$y\x1b_Gi=31;OK\x1b\\");
                    }
                    reply.extend_from_slice(b"\x1b[?62c");
                    let mut input = input.lock().unwrap();
                    if input.write_all(&reply).is_err() {
                        return;
                    }
                    let _ = input.flush();
                    *done += 1;
                }
                drop(done);
                std::thread::sleep(Duration::from_millis(5));
            }
        });
    }
    let send = |bytes: &[u8]| {
        let mut input = input.lock().unwrap();
        input.write_all(bytes).unwrap();
        input.flush().unwrap();
    };
    let wait = |what: &str, met: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !met() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let sent = |needle: &[u8]| {
        let raw = raw.lock().unwrap();
        raw.windows(needle.len()).any(|w| w == needle)
    };
    wait("no pictures were sent", &|| sent(b"a=t,f=24"));
    // A press past the end of a line low in the window, a letter, and a save: the line the
    // letter is on is the line the press landed on.
    let marked = |letter: char| {
        let saved = std::fs::read_to_string(&file).unwrap_or_default();
        saved
            .lines()
            .find(|line| line.contains(letter))
            .map(str::to_string)
    };
    std::thread::sleep(Duration::from_millis(500));
    send(press);
    send(b"A\x13");
    wait("the first letter was never saved", &|| {
        marked('A').is_some()
    });
    let line = marked('A').unwrap();
    assert!(line.starts_with("line "), "{line}");

    // A row more, with the same pixels that aren't rows.
    let before = *answered.lock().unwrap();
    pty.master.resize(size(31)).unwrap();
    wait("the cell's size wasn't asked again", &|| {
        *answered.lock().unwrap() > before
    });
    std::thread::sleep(Duration::from_millis(700));
    send(press);
    send(b"Z\x13");
    wait("the second letter was never saved", &|| {
        marked('Z').is_some()
    });
    assert_eq!(
        marked('Z'),
        Some(format!("{line}Z")),
        "the same place in the window is the same line"
    );
    send(b"\x11");
    exits_well(&mut child, &raw, Duration::from_secs(30));
}

#[test]
fn pty_follows_a_resize() {
    let dir = project();
    let pty = native_pty_system()
        .openpty(PtySize {
            rows: 10,
            cols: 30,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_cellix"));
    command.env("SHELL", "/bin/sh");
    command.env("XDG_CACHE_HOME", test_cache(dir.path()));
    test_home(&mut command, dir.path());
    command.cwd(dir.path());
    let mut child = pty.slave.spawn_command(command).unwrap();
    let reader = pty.master.try_clone_reader().unwrap();
    let input: Input = Arc::new(Mutex::new(pty.master.take_writer().unwrap()));
    let parser = Arc::new(Mutex::new(vt100::Parser::new(10, 120, 0)));
    let raw = Raw::default();
    pump(
        reader,
        parser.clone(),
        (input, raw.clone()),
        (Colour::default(), Answers::default()),
        Raw::default(),
        Gate::default(),
    );
    let wait = |text: &str| {
        let deadline = Instant::now() + WAIT;
        while !parser.lock().unwrap().screen().contents().contains(text) {
            let wrote = String::from_utf8_lossy(&raw.lock().unwrap()).into_owned();
            assert!(
                Instant::now() < deadline,
                "{text:?} never appeared; wrote: {wrote:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    wait("Ctrl+P open");
    assert!(
        !parser
            .lock()
            .unwrap()
            .screen()
            .contents()
            .contains("Ctrl+Q quit")
    );
    pty.master
        .resize(PtySize {
            rows: 10,
            cols: 120,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    wait("Ctrl+Q quit");
    #[cfg(unix)]
    signal::end_child(&mut *child);
    #[cfg(not(unix))]
    let _ = child.kill();
}

/// Keys typed just after the window is resized all arrive. On macOS crossterm's input source
/// took the resize's signal and dropped word of the input that came with it, which an
/// edge-triggered kqueue never gave again: the keys waited until the next one was typed, and
/// the loop spun meanwhile. One resize in eight lost its key so.
#[test]
#[cfg(unix)]
fn pty_keys_typed_just_after_a_resize_all_arrive() {
    let dir = project();
    let mut screen = Screen::start(dir.path(), &["hello.txt"]);
    screen.wait_for("hello from a file");
    let mut typed = String::new();
    for (i, letter) in ('a'..='z').chain('A'..='D').enumerate() {
        screen.resize(if i % 2 == 0 { (90, 26) } else { (100, 30) });
        screen.send(letter.to_string().as_bytes());
        typed.push(letter);
        screen.wait_for(&format!("{typed}hello from a file"));
    }
    screen.close();
    let _ = screen.wait_end();
}

#[test]
fn wait_blocks_until_closed() {
    let dir = project();
    let plan = dir.path().join("plan.md");
    std::fs::write(&plan, "# Plan\nstep\n").unwrap();
    let mut screen = Screen::start(dir.path(), &["--wait", "plan.md"]);
    screen.wait_for("step");
    assert!(screen.child.try_wait().unwrap().is_none());
    screen.send(b"\x1bc"); // Alt+C on line 1
    screen.wait_for("Comment on line 1");
    screen.send(b"nice\r");
    screen.wait_for("\u{25c6}");
    assert!(screen.child.try_wait().unwrap().is_none());
    screen.send(b"\x11");
    screen.wait_exit();
    let text = std::fs::read_to_string(plan).unwrap();
    assert!(text.ends_with("- Line 1: nice\n"), "{text}");
}

/// Comments on a page that's read only can't go back in it, so they're said where Cellix ends,
/// on the screen it leaves, and it ends as a failure (#208).
#[test]
fn a_waited_read_only_pages_comments_are_said_as_cellix_ends() {
    let dir = project();
    let folder = dir.path().join(".cellix/transcripts");
    std::fs::create_dir_all(&folder).unwrap();
    let page = folder.join("claude-1.md");
    std::fs::write(&page, "# Chat\nstep\n").unwrap();
    let mut screen = Screen::start(dir.path(), &["--wait", ".cellix/transcripts/claude-1.md"]);
    screen.wait_for("step");
    screen.send(b"\x1bc"); // Alt+C on line 1
    screen.wait_for("Comment on line 1");
    screen.send(b"nice\r");
    screen.wait_for("\u{25c6}");
    screen.send(b"\x11");
    screen.wait_for("- Line 1: nice");
    assert!(!screen.wait_end().success());
    assert_eq!(std::fs::read_to_string(&page).unwrap(), "# Chat\nstep\n");
}

/// A file outside the folder Cellix was started in gets its comments too, as a prompt an agent
/// keeps in /tmp does, and one of the project's own by the same name isn't touched: they were
/// kept under the bare name, looked for under the whole path and lost, with nothing said.
#[test]
fn a_waited_file_outside_the_project_gets_its_comments() {
    for same_name_here in [false, true] {
        let (dir, other) = (project(), project());
        let (plan, ours) = (other.path().join("plan.md"), dir.path().join("plan.md"));
        std::fs::write(&plan, "# Plan\nstep\n").unwrap();
        if same_name_here {
            std::fs::write(&ours, "# Ours\n").unwrap();
        }
        let mut screen = Screen::start(dir.path(), &["--wait", plan.to_str().unwrap()]);
        screen.wait_for("step");
        screen.send(b"\x1bc"); // Alt+C on line 1
        screen.wait_for("Comment on line 1");
        screen.send(b"nice\r");
        screen.wait_for("\u{25c6}");
        screen.send(b"\x11");
        assert!(screen.wait_end().success());
        let text = std::fs::read_to_string(&plan).unwrap();
        assert!(
            text.starts_with("# Plan\nstep\n") && text.contains("nice"),
            "{text}"
        );
        if same_name_here {
            assert_eq!(std::fs::read_to_string(&ours).unwrap(), "# Ours\n");
        }
    }
}

/// Each of the files `cellix --wait` was given gets its own comments, as `[--wait] [files]`
/// promises: only the last did, and the others' were lost with nothing said (#309). One that
/// can't be written has its comments said, and the others get theirs.
#[test]
fn every_waited_file_gets_its_own_comments() {
    for gone in [false, true] {
        let (dir, other) = (project(), project());
        let (first, last) = (dir.path().join("plan.md"), other.path().join("plan.md"));
        std::fs::write(&first, "# First\nstep\n").unwrap();
        std::fs::write(&last, "# Last\nstep\n").unwrap();
        let files = ["--wait", first.to_str().unwrap(), last.to_str().unwrap()];
        let mut screen = Screen::start(dir.path(), &files);
        screen.wait_for("Last");
        screen.send(b"\x1bc"); // Alt+C on line 1
        screen.wait_for("Comment on line 1");
        screen.send(b"for the last\r");
        screen.wait_for("\u{25c6}");
        screen.send(b"\x1b[5;5~"); // Ctrl+PageUp
        screen.wait_for("First");
        screen.send(b"\x1bc");
        screen.wait_for("Comment on line 1");
        screen.send(b"for the first\r");
        screen.wait_for("\u{25c6}");
        if gone {
            std::fs::remove_file(&first).unwrap();
        }
        screen.send(b"\x11");
        if gone {
            screen.wait_for("- Line 1: for the first");
        }
        assert_eq!(screen.wait_end().success(), !gone);
        let text = std::fs::read_to_string(&last).unwrap();
        assert!(
            text.contains("for the last") && !text.contains("for the first"),
            "{text}"
        );
        if !gone {
            let text = std::fs::read_to_string(&first).unwrap();
            assert!(
                text.contains("for the first") && !text.contains("for the last"),
                "{text}"
            );
        }
    }
}

/// The comments that wait for this project's agents are no `cellix --wait`'s: it took them, wrote
/// those on the file it was given into that file and dropped them from the ones waiting, with no
/// comment made in it at all (#309).
#[test]
fn a_waiting_editor_leaves_the_projects_waiting_comments_alone() {
    let dir = project();
    let mut screen = Screen::start(dir.path(), &["hello.txt"]);
    screen.wait_for("hello from a file");
    screen.send(b"\x1bc");
    screen.wait_for("Enter sends");
    screen.send(b"kept for later\r");
    screen.wait_for("kept for later");
    screen.send(b"\x11");
    screen.wait_exit();
    drop(screen);
    let sessions = Path::new(&test_cache(dir.path())).join("cellix/sessions");
    let queue = (std::fs::read_dir(&sessions).unwrap().flatten())
        .map(|entry| entry.path().join("unsent.json"))
        .find(|file| file.is_file())
        .expect("the comment waits");
    let kept = std::fs::read(&queue).unwrap();
    for comment in [false, true] {
        let hello = std::fs::read(dir.path().join("hello.txt")).unwrap();
        let mut screen = Screen::start(dir.path(), &["--wait", "hello.txt", "other.txt"]);
        screen.wait_for("other contents");
        if comment {
            screen.send(b"\x1bc");
            screen.wait_for("Comment on line 1");
            screen.send(b"for the other\r");
            // The comment's mark, as a plain terminal has it.
            screen.wait_for("#   1   other contents");
        }
        screen.send(b"\x11");
        assert!(screen.wait_end().success());
        assert_eq!(std::fs::read(dir.path().join("hello.txt")).unwrap(), hello);
        let other = std::fs::read_to_string(dir.path().join("other.txt")).unwrap();
        assert!(other.starts_with("other contents\n"), "{other}");
        assert_eq!(
            other.contains("- Line 1: for the other"),
            comment,
            "{other}"
        );
        assert!(!other.contains("kept for later"), "{other}");
        assert_eq!(std::fs::read(&queue).unwrap(), kept, "still waiting");
    }
}

/// Two files whose names differ only in bytes that aren't text would be one to their comments,
/// so such a file is refused before anything opens, by a link's name too, in either order (#309).
#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "only Linux's file systems take a name that isn't text"
)]
fn a_waited_file_whose_name_isnt_text_is_refused() {
    #[cfg(target_os = "linux")]
    a_name_that_isnt_text_is_refused();
}

#[cfg(target_os = "linux")]
fn a_name_that_isnt_text_is_refused() {
    use std::os::unix::ffi::OsStrExt;
    let dir = project();
    let bad = dir.path().join(std::ffi::OsStr::from_bytes(b"bad\xff.md"));
    let near = dir.path().join("bad\u{fffd}.md");
    for (file, link) in [(&bad, "one.md"), (&near, "two.md")] {
        std::fs::write(file, "# Doc\n").unwrap();
        std::os::unix::fs::symlink(file, dir.path().join(link)).unwrap();
    }
    for order in [["one.md", "two.md"], ["two.md", "one.md"]] {
        let mut screen = Screen::start(dir.path(), &["--wait", order[0], order[1]]);
        screen.wait_for("its name isn't text");
        assert!(!screen.wait_end().success());
        for file in [&bad, &near] {
            assert_eq!(std::fs::read(file).unwrap(), b"# Doc\n");
        }
    }
}

/// Comments that can't be written into the file another program waits on are said where Cellix
/// ends, with why, and it ends as a failure: they were lost, and nothing said so (#308).
#[test]
fn a_waited_files_comments_that_cant_be_written_are_said() {
    for outside in [false, true] {
        let (dir, other) = (project(), project());
        let folder = if outside { &other } else { &dir };
        let plan = folder.path().join("plan.md");
        std::fs::write(&plan, "# Plan\nstep\n").unwrap();
        let mut screen = Screen::start(dir.path(), &["--wait", plan.to_str().unwrap()]);
        screen.wait_for("step");
        screen.send(b"\x1bc"); // Alt+C on line 1
        screen.wait_for("Comment on line 1");
        screen.send(b"nice\r");
        screen.wait_for("\u{25c6}");
        std::fs::remove_file(&plan).unwrap();
        screen.send(b"\x11");
        screen.wait_for("plan.md couldn't be written");
        screen.wait_for("- Line 1: nice");
        assert!(!screen.wait_end().success());
        assert!(!plan.exists());
    }
}

/// Windows has no hang-up signal.
#[test]
#[cfg(unix)]
fn a_hang_up_leaves_nothing_behind() {
    let dir = project();
    let mut screen = Screen::start(dir.path(), &["hello.txt"]);
    screen.wait_for("hello from a file");
    let socket_exists = || {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .arg("comments")
            .current_dir(dir.path())
            .output()
            .unwrap();
        output.status.success()
    };
    assert!(socket_exists(), "the workspace socket should answer");
    screen.signal(libc::SIGHUP);
    screen.wait_exit();
    let status = screen.child.wait().unwrap();
    assert!(status.success(), "{status:?}");
    assert!(!socket_exists(), "the socket outlived Cellix");
}

/// Stops Cellix the way a closing terminal does: a stop, and the terminal gone straight
/// after. Gives how it exited, as `waitpid` says, or nothing where it ran on. It's tried a
/// few times, since the stop has to land while it waits for input. It used to read the
/// closed terminal forever.
#[cfg(unix)]
fn stopped_and_closed(dir: &Path) -> Option<i32> {
    // Its explorer shows the project's file once it has drawn.
    let shown: &[u8] = b"hello.txt";
    use std::ffi::CString;
    let binary = CString::new(env!("CARGO_BIN_EXE_cellix")).unwrap();
    let folder = CString::new(dir.as_os_str().as_encoded_bytes()).unwrap();
    let argv = [binary.as_ptr(), std::ptr::null()];
    let mut master = 0;
    let mut size = libc::winsize {
        ws_row: 30,
        ws_col: 100,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: the child only changes folder and execs, with everything it needs made before
    // the fork.
    let pid = unsafe {
        libc::forkpty(
            &mut master,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            // Linux takes the size as const and macOS as mut.
            (&raw mut size) as _,
        )
    };
    if pid == 0 {
        unsafe {
            libc::chdir(folder.as_ptr());
            libc::execv(binary.as_ptr(), argv.as_ptr());
            libc::_exit(127);
        }
    }
    assert!(pid > 0, "forkpty failed");
    // Read what it draws, so it never waits on a full terminal, until it shows `shown` (its
    // stop handler is in place by then) and a moment more, so it's waiting. A clock alone once
    // stopped it before it had started, at a low priority on a busy machine.
    let deadline = Instant::now() + WAIT;
    let mut settled: Option<Instant> = None;
    let mut drawn = Vec::new();
    let mut buffer = [0u8; 65536];
    while settled.is_none_or(|at| at.elapsed() < Duration::from_millis(500)) {
        assert!(
            Instant::now() < deadline,
            "it never showed {:?}",
            String::from_utf8_lossy(shown)
        );
        let mut ready = libc::pollfd {
            fd: master,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one pollfd, and a buffer as long as the read asks for.
        unsafe {
            if libc::poll(&mut ready, 1, 50) > 0 {
                let n = libc::read(master, buffer.as_mut_ptr().cast(), buffer.len());
                if n > 0 && settled.is_none() {
                    drawn.extend_from_slice(&buffer[..n as usize]);
                }
            }
        }
        if settled.is_none() && drawn.windows(shown.len()).any(|w| w == shown) {
            settled = Some(Instant::now());
        }
    }
    // The stop goes only while waitpid says, just then, that it runs unreaped.
    let asked = signal::to_forked(pid, libc::SIGTERM);
    // SAFETY: the terminal the test opened for it.
    unsafe { libc::close(master) };
    let deadline = Instant::now() + Duration::from_secs(6);
    let mut now = asked;
    loop {
        match now {
            signal::Forked::Ended(status) => return Some(status),
            signal::Forked::Unknown(error) => panic!("what became of {pid} can't be told: {error}"),
            signal::Forked::Running if Instant::now() < deadline => {}
            signal::Forked::Running => break,
        }
        std::thread::sleep(Duration::from_millis(50));
        now = signal::forked(pid);
    }
    // What it was doing, for the failure to show: it ends in well under a second even at
    // background priority, and its own watch ends it 2 s after a stop, so one still running
    // after 6 s is stuck, not slow (claude-dstate's verify, 2026-12-20).
    eprintln!("{}", what_it_does(pid));
    // Killed only while it still runs unreaped; left running only if the test has already
    // failed.
    signal::end_forked(pid);
    None
}

/// Where each of a running process's threads is, as the system tells it: `sample` on macOS,
/// each thread's state and wait channel on Linux.
#[cfg(unix)]
fn what_it_does(pid: libc::pid_t) -> String {
    if cfg!(target_os = "macos") {
        let sampled = std::process::Command::new("sample")
            .args([&pid.to_string(), "1", "-mayDie"])
            .output();
        return match sampled {
            Ok(out) => String::from_utf8_lossy(&out.stdout).into_owned(),
            Err(error) => format!("sample: {error}"),
        };
    }
    let tasks = std::fs::read_dir(format!("/proc/{pid}/task"));
    let mut said = String::new();
    for task in tasks.into_iter().flatten().flatten() {
        let read = |name: &str| std::fs::read_to_string(task.path().join(name)).unwrap_or_default();
        said += &format!(
            "{} {} waits in {}\n",
            read("comm").trim(),
            read("stat")
                .split(") ")
                .nth(1)
                .unwrap_or("")
                .split(' ')
                .next()
                .unwrap_or(""),
            read("wchan")
        );
    }
    said
}

/// Windows has no stop signal to send, nor forkpty to send it through.
#[test]
#[cfg(unix)]
fn a_stop_as_the_terminal_closes_still_ends_cellix() {
    let dir = project();
    for attempt in 1..=3 {
        let status = stopped_and_closed(dir.path());
        let status = status.unwrap_or_else(|| panic!("attempt {attempt}: still running"));
        // Ended well, as a stop's end is, and not by a panic's 101 or a signal.
        let well = libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0;
        assert!(
            well,
            "attempt {attempt}: ended with wait status {status:#x}"
        );
    }
}

/// The harness's terminal is sent pictures, so Cellix also says what's on screen in a file
/// when asked to. The tour waits on it rather than on a clock.
#[test]
fn the_screen_is_written_as_text_for_the_harness() {
    let dir = project();
    let told = tempfile::tempdir().unwrap();
    let file = told.path().join("screen.txt");
    let mut screen =
        Screen::start_with(dir.path(), &["hello.txt"], &[("CELLIX_SCREEN_TEXT", &file)]);
    screen.wait_for("hello from a file");
    let deadline = Instant::now() + WAIT;
    let said = || std::fs::read_to_string(&file).unwrap_or_default();
    while !said().contains("hello from a file") {
        assert!(Instant::now() < deadline, "the file says: {}", said());
        std::thread::sleep(Duration::from_millis(50));
    }
    // It follows the screen: the other file's words come once it's opened.
    let row = screen
        .contents()
        .lines()
        .position(|l| l.contains("other.txt"))
        .unwrap();
    screen.send(format!("\x1b[<0;6;{}M\x1b[<0;6;{}m", row + 1, row + 1).as_bytes());
    screen.wait_for("other contents");
    while !said().contains("other contents") {
        assert!(Instant::now() < deadline, "the file says: {}", said());
        std::thread::sleep(Duration::from_millis(50));
    }
    screen.send(b"\x11");
    screen.wait_exit();
}

/// `CELLIX_PROF` asks for a line a second of what the loop did: the first frames, drawn for
/// the window's size, what a key brings, and the bytes the terminal was sent.
#[test]
fn the_counters_say_what_the_loop_did() {
    let dir = project();
    let told = tempfile::tempdir().unwrap();
    let file = told.path().join("prof.log");
    let mut screen = Screen::start_with(dir.path(), &["hello.txt"], &[("CELLIX_PROF", &file)]);
    screen.wait_for("hello from a file");
    let sum = |key: &str| -> u64 {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let words = text.lines().flat_map(|line| line.split(' '));
        let values = words.filter_map(|word| word.strip_prefix(&format!("{key}=")));
        values.filter_map(|value| value.parse::<u64>().ok()).sum()
    };
    let deadline = Instant::now() + WAIT;
    while sum("draws") == 0 || sum("bytes") == 0 {
        assert!(
            Instant::now() < deadline,
            "no counts: {:?}",
            std::fs::read_to_string(&file)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(sum("wakes") >= sum("draws"), "a frame takes a wake");
    assert!(sum("resize") >= 1, "the first frame is the window's");
    assert!(sum("presents") >= 1);
    // A key that moves the caret is a frame drawn for input, and it's counted.
    screen.send(b"\x1b[B");
    while sum("input") == 0 {
        assert!(
            Instant::now() < deadline,
            "no input: {:?}",
            std::fs::read_to_string(&file)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    screen.send(b"\x11");
    screen.wait_exit();
}

/// A window where nothing happens draws nothing and sends the terminal nothing: the tick
/// goes on looking at the disk, and draws only what it found changed.
#[test]
fn an_idle_window_draws_and_sends_nothing() {
    let dir = project();
    let told = tempfile::tempdir().unwrap();
    let file = told.path().join("prof.log");
    let mut screen = Screen::start_with(dir.path(), &["hello.txt"], &[("CELLIX_PROF", &file)]);
    screen.wait_for("hello from a file");
    let lines = || -> Vec<String> {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        text.lines().map(str::to_string).collect()
    };
    let field = |line: &str, key: &str| -> u64 {
        let word = line
            .split(' ')
            .find_map(|w| w.strip_prefix(&format!("{key}=")));
        word.and_then(|w| w.parse().ok()).unwrap_or(u64::MAX)
    };
    // The start, and the first looks at the disk, are past by the fifth second.
    let deadline = Instant::now() + WAIT;
    while lines().len() < 7 {
        assert!(Instant::now() < deadline, "too few lines: {:?}", lines());
        std::thread::sleep(Duration::from_millis(100));
    }
    for line in &lines()[4..7] {
        assert!(field(line, "wakes") > 0, "{line}");
        assert_eq!(field(line, "bytes"), 0, "{line}");
        assert_eq!(field(line, "sent"), 0, "{line}");
        assert!(field(line, "draws") <= 1, "only the heartbeat: {line}");
    }
    screen.send(b"\x11");
    screen.wait_exit();
}

/// A window where nothing happens wakes only when something is due: with nothing turning,
/// the tick, twice a second. It used to look every 50 ms in case anything had come, about
/// twenty wakes a second with nothing to do; now whatever comes wakes it.
#[test]
fn an_idle_window_wakes_only_when_something_is_due() {
    let dir = project();
    let told = tempfile::tempdir().unwrap();
    let file = told.path().join("prof.log");
    // This idle workspace must not follow the real user's other projects or settings writes.
    let mut screen = Screen::start_with(
        dir.path(),
        &["hello.txt"],
        &[
            ("CELLIX_PROF", &file),
            ("HOME", told.path()),
            ("XDG_CONFIG_HOME", told.path()),
        ],
    );
    screen.wait_for("hello from a file");
    let lines = || -> Vec<String> {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        text.lines().map(str::to_string).collect()
    };
    let field = |line: &str, key: &str| -> u64 {
        let word = line
            .split(' ')
            .find_map(|w| w.strip_prefix(&format!("{key}=")));
        word.and_then(|w| w.parse().ok()).unwrap_or(u64::MAX)
    };
    // The start, and the first looks at the disk, are past by the fifth line.
    let deadline = Instant::now() + WAIT * 2;
    while lines().len() < 9 {
        assert!(Instant::now() < deadline, "too few lines: {:?}", lines());
        std::thread::sleep(Duration::from_millis(100));
    }
    let idle = &lines()[4..9];
    let wakes: u64 = idle.iter().map(|line| field(line, "wakes")).sum();
    let ms: u64 = idle.iter().map(|line| field(line, "ms")).sum();
    // Each line is from one wake to the first a second or more after it.
    let rate = wakes as f64 * 1000.0 / ms as f64;
    assert!(rate <= 2.01, "{rate:.2} wakes a second: {idle:#?}");
    // What comes from outside still wakes it: an agent's request opens a file between ticks.
    let opened = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
        .args(["open", "other.txt"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(opened.status.success(), "{opened:?}");
    screen.wait_for("other contents");
    screen.send(b"\x11");
    screen.wait_exit();
}

/// The tick looks at the disk on time however much input comes. With every pointer move
/// reported, a hand on the mouse held it off, and a file an agent wrote wasn't read again
/// until the hand was still.
#[test]
fn a_pointer_moving_all_the_while_doesnt_hold_off_the_tick() {
    let dir = project();
    let mut screen = Screen::start(dir.path(), &["hello.txt"]);
    screen.wait_for("hello from a file");
    std::thread::sleep(Duration::from_millis(50));
    std::fs::write(
        dir.path().join("hello.txt"),
        "written while the pointer moved\n",
    )
    .unwrap();
    let deadline = Instant::now() + WAIT;
    let mut column = 10;
    while !screen
        .contents()
        .contains("written while the pointer moved")
    {
        assert!(
            Instant::now() < deadline,
            "not read again while the pointer moved:\n{}",
            screen.contents()
        );
        column = if column == 10 { 11 } else { 10 };
        screen.send(format!("\x1b[<35;{column};5M").as_bytes());
        std::thread::sleep(Duration::from_millis(10));
    }
    screen.send(b"\x11");
    screen.wait_exit();
}

/// Closing the window is how a session often ends. Cellix finishes as it does on Quit: an
/// unsent comment is kept for next time, and the socket goes. On Windows that's a console
/// handler; elsewhere the hang-up.
#[test]
fn closing_the_terminal_keeps_unsent_comments() {
    let dir = project();
    let cellix = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(args)
            .current_dir(dir.path())
            .output()
            .unwrap()
    };
    let mut screen = Screen::start(dir.path(), &["hello.txt"]);
    screen.wait_for("hello from a file");
    screen.send(b"\x1bc");
    screen.wait_for("Enter sends");
    screen.send(b"kept for later\r");
    // The comment itself, in the pane: the comments icon is a ◆ too, there from the start.
    screen.wait_for("kept for later");
    assert!(cellix(&["comments"]).status.success());
    screen.close();
    screen.wait_exit();
    let deadline = Instant::now() + WAIT;
    while cellix(&["comments"]).status.success() {
        assert!(Instant::now() < deadline, "the socket outlived Cellix");
        std::thread::sleep(Duration::from_millis(100));
    }
    drop(screen);

    let mut again = Screen::start(dir.path(), &["hello.txt"]);
    again.wait_for("from last time");
    let json = String::from_utf8(cellix(&["comments"]).stdout).unwrap();
    assert!(json.contains("kept for later"), "{json}");
    again.send(b"\x11");
    again.wait_exit();
}

/// A terminal can go with no hang-up reaching Cellix, when Cellix runs in a session of its
/// own. Its input then reads as ended for ever, and crossterm reads that for ever: one was
/// found a week later still using a whole core. Cellix sees its terminal is gone and ends.
///
/// Run only on macOS. On Linux, reading a terminal that has gone is an error, which ends the
/// loop, and Cellix doesn't start there without a terminal of its own. It's built and
/// listed there all the same, as ignored, so the ledger's check finds it on any Unix.
#[test]
#[cfg(unix)]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the read that never ends is macOS's"
)]
fn a_terminal_that_goes_without_a_hang_up_still_ends_cellix() {
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::os::unix::process::CommandExt;
    let dir = project();
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let (mut master, mut slave) = (0, 0);
    let mut size = libc::winsize {
        ws_row: 30,
        ws_col: 100,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let (name, modes) = (std::ptr::null_mut(), std::ptr::null_mut());
    // A pointer, since macOS takes the size as one it may write through and Linux as one it
    // only reads: a pointer passes for both, where a `&mut` is one too many for Linux.
    let size: *mut libc::winsize = &mut size;
    // SAFETY: openpty fills in the two descriptors, which this test then owns and closes.
    assert_eq!(
        unsafe { libc::openpty(&mut master, &mut slave, name, modes, size) },
        0
    );
    // Cellix mustn't inherit the terminal's own end, or closing it here wouldn't close it.
    // SAFETY: sets a flag on the test's own descriptor.
    unsafe { libc::fcntl(master, libc::F_SETFD, libc::FD_CLOEXEC) };
    // SAFETY: each is a fresh copy of the terminal's end, owned by the command it's given to.
    let end = || std::process::Stdio::from(unsafe { OwnedFd::from_raw_fd(libc::dup(slave)) });
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"));
    command
        .arg("hello.txt")
        .current_dir(dir.path())
        .env("XDG_CACHE_HOME", cache.path())
        .stdin(end())
        .stdout(end())
        .stderr(end());
    // A session of its own: the terminal isn't its controlling terminal, so closing it sends
    // Cellix nothing.
    // SAFETY: setsid is safe between fork and exec.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = command.spawn().unwrap();
    // SAFETY: the test's own descriptors, used only here.
    unsafe {
        libc::close(slave);
        libc::fcntl(master, libc::F_SETFL, libc::O_NONBLOCK);
    }
    // What it draws is read, as a terminal would, until the file is up and a little longer:
    // by then it's waiting for keys.
    let started = Instant::now();
    let mut parser = vt100::Parser::new(30, 100, 0);
    let mut up = None;
    let mut buffer = [0u8; 65536];
    while up.is_none_or(|at: Instant| at.elapsed() < Duration::from_secs(1)) {
        if started.elapsed() > WAIT * 3 {
            let _ = child.kill();
            panic!("the file never showed: {}", parser.screen().contents());
        }
        // SAFETY: reads into a buffer of that length from the test's own descriptor.
        let read = unsafe { libc::read(master, buffer.as_mut_ptr().cast(), buffer.len()) };
        if read > 0 {
            parser.process(&buffer[..read as usize]);
            if up.is_none() && parser.screen().contents().contains("hello from a file") {
                up = Some(Instant::now());
            }
        } else {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    assert!(child.try_wait().unwrap().is_none(), "Cellix is running");
    // SAFETY: the terminal goes, as when its window is closed.
    unsafe { libc::close(master) };
    let deadline = Instant::now() + WAIT;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            panic!("Cellix ran on without its terminal");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    // And it ends well, as a hang-up's does, rather than by a panic's 101.
    assert!(status.success(), "Cellix ended with {status:?}");
}

/// A dropped SSH connection hangs up on Cellix. The next Cellix in the folder has the same
/// tabs, with what was typed and never saved.
#[test]
#[cfg(unix)]
fn a_dropped_connection_loses_no_unsaved_edits() {
    let dir = project();
    let cache = tempfile::tempdir().unwrap();
    let env = [("XDG_CACHE_HOME", cache.path())];
    let mut screen = Screen::start_with(dir.path(), &["hello.txt"], &env);
    screen.wait_for("hello from a file");
    screen.send(b"KEPT ");
    screen.wait_for("KEPT hello");
    screen.close();
    screen.wait_exit();
    drop(screen);
    let on_disk = std::fs::read_to_string(dir.path().join("hello.txt")).unwrap();
    assert_eq!(
        on_disk, "hello from a file\n",
        "nothing was saved to the file"
    );

    let mut again = Screen::start_with(dir.path(), &[], &env);
    again.wait_for("KEPT hello from a file");
    again.wait_for("are back as you left them");
    again.send(b"\x13"); // Ctrl+S
    let deadline = Instant::now() + WAIT;
    while !std::fs::read_to_string(dir.path().join("hello.txt"))
        .unwrap()
        .starts_with("KEPT ")
    {
        assert!(
            Instant::now() < deadline,
            "the edits should save as any edits do"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    again.send(b"\x11");
    again.wait_exit();
}

/// A stop's watch doesn't end Cellix while the loop, having seen the stop, is on its way to
/// keeping each workspace: it ended Cellix there, and a `--wait` file lost its comments, or
/// was cut half-written (claude-desk's review of 45627b4c). The loop is held on its way, past
/// the watch's 2 s, as a write to a terminal that isn't read would hold it.
#[test]
#[cfg(unix)]
fn a_stop_waits_for_a_loop_on_its_way_to_keeping_its_workspaces() {
    let dir = project();
    let cache = tempfile::tempdir().unwrap();
    let plan = dir.path().join("plan.md");
    std::fs::write(&plan, "# Plan\nstep\n").unwrap();
    let held = Path::new("2500");
    let env = [
        ("XDG_CACHE_HOME", cache.path()),
        ("CELLIX_LEAVE_DELAY_FOR_TEST", held),
    ];
    let mut screen = Screen::start_with(dir.path(), &["--wait", "plan.md"], &env);
    screen.wait_for("step");
    screen.send(b"\x1bc"); // Alt+C on line 1
    screen.wait_for("Comment on line 1");
    screen.send(b"nice\r");
    screen.wait_for("\u{25c6}");
    // Still this test's child, not waited for, so the number is still its own.
    assert!(screen.child.try_wait().unwrap().is_none());
    screen.signal(libc::SIGTERM);
    screen.wait_exit();
    let text = std::fs::read_to_string(&plan).unwrap();
    assert!(
        text.ends_with("- Line 1: nice\n"),
        "the comment wasn't kept: {text:?}"
    );
}

/// Where Cellix keeps its tabs and edits, once it has: it writes them twice a second.
#[cfg(unix)]
fn kept_in(cache: &Path) -> std::path::PathBuf {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(found) = walk(cache)
            .into_iter()
            .find(|p| p.file_name().is_some_and(|n| n == "state.json"))
        {
            return found;
        }
        assert!(Instant::now() < deadline, "Cellix kept no state");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Waits till a file `beside` picks, among those in `kept`'s folder, holds `text`.
#[cfg(unix)]
fn wait_kept(screen: &mut Screen, kept: &Path, beside: impl Fn(&str) -> bool, text: &str) {
    let deadline = Instant::now() + WAIT;
    while !walk(kept.parent().unwrap()).iter().any(|path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        beside(&name) && std::fs::read_to_string(path).is_ok_and(|all| all.contains(text))
    }) {
        if Instant::now() >= deadline {
            let story = screen.story();
            panic!(
                "{text:?} was never written:\n{}\n{story}",
                screen.contents()
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A Cellix that holds its own workspace, whose terminal goes while it's keeping an edit,
/// keeps it: the stop's watch doesn't end Cellix during that save, and the edits are kept
/// before the terminal is written to. Before, the watch ended Cellix two seconds after the
/// hang-up, whatever the loop was keeping (claude-1, from codex-106 on 98f324ef).
#[test]
#[cfg(unix)]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release has no stand-in for a slow disk"
)]
fn a_cellix_holding_its_workspace_keeps_an_edit_its_save_was_making_as_the_terminal_went() {
    let dir = project();
    let cache = tempfile::tempdir().unwrap();
    // The window holds the workspace itself, as with --wait or no server.
    let local = Path::new("local");
    let slow = cache.path().join("slow");
    let env = [
        ("XDG_CACHE_HOME", cache.path()),
        ("CELLIX_SERVER", local),
        ("CELLIX_SAVE_HELD_FOR_TEST", slow.as_path()),
    ];
    let mut screen = Screen::start_with(dir.path(), &["hello.txt"], &env);
    screen.wait_for("hello from a file");
    let kept = kept_in(cache.path());
    // The edit's save stands once it's written, before it takes the last one's place, as on a
    // slow disk. It's no lock another holds: a tick doesn't wait for that (#405).
    std::fs::write(&slow, "Khello").unwrap();
    // One letter, which can't be read in parts: the save that stands has the whole edit.
    screen.send(b"K");
    // The edit's save is under way as the terminal goes.
    wait_kept(&mut screen, &kept, |name| name.ends_with(".new"), "Khello");
    screen.close();
    // Past the watch's two seconds, then the save goes through.
    std::thread::sleep(Duration::from_millis(3000));
    let before = std::fs::read_to_string(&kept).unwrap_or_default();
    assert!(
        !before.contains("Khello"),
        "the save didn't stand: this proves nothing"
    );
    std::fs::remove_file(&slow).unwrap();
    screen.wait_exit();
    drop(screen);
    let state = std::fs::read_to_string(&kept).unwrap_or_default();
    assert!(state.contains("Khello"), "the edit wasn't kept: {state}");
    let on_disk = std::fs::read_to_string(dir.path().join("hello.txt")).unwrap();
    assert_eq!(on_disk, "hello from a file\n", "the file itself was saved");
}

/// A window goes on while another process has its folder's lock: it reads keys and draws, over
/// more than one tick, where it stood still till the lock was let go (#405). What was typed is
/// kept at the tick after that, with nothing more typed.
#[test]
#[cfg(unix)]
fn a_window_goes_on_while_another_has_its_folders_lock() {
    let dir = project();
    let cache = tempfile::tempdir().unwrap();
    let local = Path::new("local");
    let env = [("XDG_CACHE_HOME", cache.path()), ("CELLIX_SERVER", local)];
    let mut screen = Screen::start_with(dir.path(), &["hello.txt"], &env);
    screen.wait_for("hello from a file");
    let kept = kept_in(cache.path());
    let lock = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(kept.with_extension("lock"))
        .unwrap();
    lock.lock().unwrap();
    screen.send(b"ONE ");
    screen.wait_for("ONE hello");
    // Two ticks at least have found it taken.
    std::thread::sleep(Duration::from_millis(1200));
    screen.send(b"TWO ");
    screen.wait_for("ONE TWO hello");
    let before = std::fs::read_to_string(&kept).unwrap_or_default();
    assert!(
        !before.contains("ONE"),
        "kept with another's lock: {before}"
    );
    lock.unlock().unwrap();
    wait_kept(
        &mut screen,
        &kept,
        |name| name == "state.json",
        "ONE TWO hello",
    );
}

#[cfg(unix)]
fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(walk(&path));
        } else {
            found.push(path);
        }
    }
    found
}

/// Every workspace open when Cellix quits opens again next time, and `cellix ls` lists it,
/// even with nothing running in it: only those with something running used to come back.
/// Closing one from its tile lets it go.
#[test]
#[cfg(unix)]
fn every_open_workspace_comes_back_next_time() {
    let parent = tempfile::tempdir_in("/tmp").unwrap();
    let roots: Vec<_> = ["alpha", "beta", "gamma"]
        .iter()
        .map(|n| parent.path().join(n))
        .collect();
    for root in &roots {
        std::fs::create_dir(root).unwrap();
        std::fs::write(root.join("notes.txt"), "notes\n").unwrap();
    }
    // Short, since a socket's path has to fit in about a hundred bytes.
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let shell = Path::new("/bin/sh");
    let env = [("XDG_CACHE_HOME", cache.path()), ("SHELL", shell)];
    let cellix_ls = || {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .arg("ls")
            .env("XDG_CACHE_HOME", cache.path())
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    let bar = |screen: &Screen| screen.contents().lines().last().unwrap_or("").to_string();
    // Alpha has a terminal; beta and gamma, opened beside it, only their files.
    let mut screen = Screen::start_with(&roots[0], &[], &env);
    screen.wait_for("notes.txt");
    screen.send(b"\x0a"); // Ctrl+J, a terminal in the side pane
    screen.send(b"echo in-alpha-$((40+2))\r");
    screen.wait_for("in-alpha-42");
    for (index, name) in ["beta", "gamma"].iter().enumerate() {
        // The bar is drawn with the rest of the frame, which a busy machine can be late with.
        let deadline = Instant::now() + WAIT;
        // The button that opens a workspace: its mark, with its words after it where the
        // bar has a row of its own and alone where it leads the status bar's.
        while !bar(&screen).contains(" + ") {
            assert!(Instant::now() < deadline, "no bar: {}", screen.contents());
            std::thread::sleep(Duration::from_millis(50));
        }
        let line = bar(&screen);
        let column = line[..line.find(" + ").expect("the bar")].chars().count() + 2;
        let row = screen.contents().lines().count();
        screen.send(format!("\x1b[<0;{column};{row}M\x1b[<0;{column};{row}m").as_bytes());
        screen.wait_for("Folder or path to open");
        screen.send(roots[index + 1].display().to_string().as_bytes());
        std::thread::sleep(Duration::from_millis(500));
        screen.send(b"\r");
        let deadline = Instant::now() + WAIT;
        while !bar(&screen).contains(name) {
            assert!(
                Instant::now() < deadline,
                "no tile for {name}: {}",
                bar(&screen)
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    screen.send(b"\x11"); // Ctrl+Q, with nothing busy to ask about
    screen.wait_exit();
    drop(screen);
    let listed = cellix_ls();
    for name in ["alpha", "beta", "gamma"] {
        assert!(listed.contains(name), "{name} missing: {listed}");
    }
    assert!(listed.contains("open, nothing running"), "{listed}");

    // The next Cellix has all three, and closing one from its tile lets it go.
    let mut again = Screen::start_with(&roots[0], &[], &env);
    let deadline = Instant::now() + WAIT;
    while !(bar(&again).contains("beta") && bar(&again).contains("gamma")) {
        assert!(Instant::now() < deadline, "not all back: {}", bar(&again));
        std::thread::sleep(Duration::from_millis(50));
    }
    // Its close button shows once it's the workspace in front. The tiles settle as what each
    // is doing comes in, so the click is placed from the bar as it is, and made again until
    // it lands.
    let row = again.contents().lines().count();
    let deadline = Instant::now() + WAIT;
    let mut last_click = Instant::now() - Duration::from_secs(1);
    let column = loop {
        let line = bar(&again);
        let at = line.find("gamma").unwrap();
        // Before the button after the tiles: the machine's name, past that, can have an x.
        let end = line.find(" + ").unwrap_or(line.len()).max(at);
        if let Some(close) = line[at..end].find(" x") {
            break line[..at + close + 1].chars().count() + 1;
        }
        assert!(
            Instant::now() < deadline,
            "no close on gamma: {line}\n{}",
            again.contents()
        );
        if last_click.elapsed() >= Duration::from_secs(1) {
            if again.contents().contains("Folder or path to open") {
                again.send(b"\x1b");
                std::thread::sleep(Duration::from_millis(300));
            }
            let line = bar(&again);
            let on = line[..line.find("gamma").unwrap()].chars().count() + 2;
            again.send(format!("\x1b[<0;{on};{row}M\x1b[<0;{on};{row}m").as_bytes());
            last_click = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    again.send(format!("\x1b[<0;{column};{row}M\x1b[<0;{column};{row}m").as_bytes());
    let deadline = Instant::now() + WAIT;
    while bar(&again).contains("gamma") {
        assert!(
            Instant::now() < deadline,
            "gamma still open: {}",
            bar(&again)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    again.send(b"\x11");
    again.wait_exit();
    let _ = std::process::Command::new("pkill")
        .args(["-f", &cache.path().display().to_string()])
        .status();
    let listed = cellix_ls();
    assert!(!listed.contains("gamma"), "{listed}");
    assert!(listed.contains("beta"), "{listed}");
}

/// The screen's last row, where the workspaces are.
#[cfg(unix)]
fn foot(screen: &Screen) -> String {
    screen.contents().lines().last().unwrap_or("").to_string()
}

/// Opens `root` beside the workspaces a Cellix has, from the button in its bar, and waits for
/// its tile.
#[cfg(unix)]
fn open_beside(screen: &mut Screen, root: &Path) {
    let name = root.file_name().unwrap().to_string_lossy().into_owned();
    // The bar is drawn with the rest of the frame, which a busy machine can be late with.
    let deadline = Instant::now() + WAIT;
    while !foot(screen).contains(" + ") {
        assert!(Instant::now() < deadline, "no bar: {}", screen.contents());
        std::thread::sleep(Duration::from_millis(50));
    }
    let line = foot(screen);
    let column = line[..line.find(" + ").expect("the bar")].chars().count() + 2;
    let row = screen.contents().lines().count();
    screen.send(format!("\x1b[<0;{column};{row}M\x1b[<0;{column};{row}m").as_bytes());
    screen.wait_for("Folder or path to open");
    screen.send(root.display().to_string().as_bytes());
    std::thread::sleep(Duration::from_millis(500));
    screen.send(b"\r");
    let deadline = Instant::now() + WAIT;
    while !foot(screen).contains(&name) {
        assert!(
            Instant::now() < deadline,
            "no tile for {name}: {}",
            foot(screen)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A Cellix that's killed, or cut off with its connection, never gets to say what it had
/// open. A workspace is noted as open while it's open, so the next Cellix has every one of
/// them and `cellix ls` lists them. Only what had something running used to come back: after
/// a dropped SSH connection the first screen offered one workspace of several.
#[test]
#[cfg(unix)]
fn workspaces_open_when_cellix_dies_come_back() {
    let parent = tempfile::tempdir_in("/tmp").unwrap();
    let roots: Vec<_> = ["alpha", "beta", "gamma"]
        .iter()
        .map(|n| parent.path().join(n))
        .collect();
    for root in &roots {
        std::fs::create_dir(root).unwrap();
        std::fs::write(root.join("notes.txt"), "notes\n").unwrap();
    }
    // Short, since a socket's path has to fit in about a hundred bytes.
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let home = tempfile::tempdir_in("/tmp").unwrap();
    let env = [
        ("XDG_CACHE_HOME", cache.path()),
        ("SHELL", Path::new("/bin/sh")),
        ("HOME", home.path()),
    ];
    let cellix_ls = || {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .arg("ls")
            .env("XDG_CACHE_HOME", cache.path())
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    // Nothing runs in any of the three: they're only open.
    let mut screen = Screen::start_with(&roots[0], &[], &env);
    screen.wait_for("notes.txt");
    for root in &roots[1..] {
        open_beside(&mut screen, root);
    }
    screen.signal(libc::SIGKILL);
    // Ended by the kill, which nothing outlives, and not by anything of its own.
    let status = screen.wait_end();
    let killed = status.signal().is_some_and(|s| s.starts_with("Killed"));
    assert!(killed, "it ended with {status:?}, not by the kill");
    drop(screen);
    let listed = cellix_ls();
    for name in ["alpha", "beta", "gamma"] {
        assert!(listed.contains(name), "{name} missing: {listed}");
    }

    // Started at home, the next Cellix offers all three to pick from.
    let mut again = Screen::start_with(home.path(), &[], &env);
    again.wait_for("3 workspaces are open");
    for name in ["alpha", "beta", "gamma"] {
        again.wait_for(name);
    }
    again.send(b"\x11");
    again.wait_exit();
}

/// Work left running in one project is a tile in the next Cellix's bar, as a tmux window
/// would be, and `cellix ls` lists it.
#[test]
#[cfg(unix)]
fn work_left_running_is_in_the_next_cellixs_bar() {
    let parent = tempfile::tempdir().unwrap();
    let (alpha, beta) = (parent.path().join("alpha"), parent.path().join("beta"));
    for root in [&alpha, &beta] {
        std::fs::create_dir(root).unwrap();
        std::fs::write(root.join("notes.txt"), "notes\n").unwrap();
    }
    // Short, since a socket's path has to fit in about a hundred bytes.
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let shell = Path::new("/bin/sh");
    let env = [("XDG_CACHE_HOME", cache.path()), ("SHELL", shell)];
    let cellix_ls = || {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .arg("ls")
            .env("XDG_CACHE_HOME", cache.path())
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    assert!(cellix_ls().contains("Nothing is running"));

    let mut screen = Screen::start_with(&alpha, &[], &env);
    screen.wait_for("notes.txt");
    screen.send(b"\x0a"); // Ctrl+J, a terminal in the side pane
    screen.send(b"echo marker-$((40+2))\r");
    screen.wait_for("marker-42");
    screen.send(b"sleep 600\r");
    std::thread::sleep(Duration::from_millis(700));
    screen.close();
    screen.wait_exit();
    drop(screen);
    let listed = cellix_ls();
    let files = walk(cache.path());
    assert!(
        listed.contains("alpha") && listed.contains("Terminal"),
        "{listed} {files:#?}"
    );

    let mut other = Screen::start_with(&beta, &[], &env);
    other.wait_for("notes.txt");
    let bar = |screen: &Screen| screen.contents().lines().last().unwrap_or("").to_string();
    let deadline = Instant::now() + WAIT;
    while !bar(&other).contains("alpha working") {
        assert!(
            Instant::now() < deadline,
            "no tile for alpha: {:?}",
            bar(&other)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(bar(&other).contains("beta"), "{}", bar(&other));
    let line = bar(&other);
    let column = line[..line.find("alpha").unwrap()].chars().count() + 1;
    other.send(format!("\x1b[<0;{column};30M\x1b[<0;{column};30m").as_bytes());
    other.wait_for("marker-42");

    // The shell is still the one left running: it never stopped.
    let _ = std::process::Command::new("pkill")
        .args(["-f", &cache.path().display().to_string()])
        .status();
    other.send(b"\x11");
}

/// The terminal turns dark while Cellix is away, as a Mac does at sunset, and Cellix follows
/// when it comes back into focus.
#[test]
#[cfg(unix)]
fn coming_back_to_a_terminal_that_turned_dark_turns_cellix_dark() {
    let dir = project();
    let colour = Colour::default();
    *colour.lock().unwrap() = Some("ffff/ffff/ffff".to_string());
    let mut screen = Screen::start_answering(dir.path(), &["hello.txt"], &[], colour.clone());
    screen.wait_for("hello from a file");
    // The text can show before the rest of the frame has arrived, so it waits for the cell's
    // colour rather than taking it as it first is.
    let brightness = |screen: &Screen| {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let cell = {
                let parser = screen.parser.lock().unwrap();
                parser.screen().cell(10, 60).map(|c| c.bgcolor())
            };
            match cell {
                Some(vt100::Color::Rgb(r, g, b)) => {
                    return u32::from(r) + u32::from(g) + u32::from(b);
                }
                other => assert!(Instant::now() < deadline, "no colour: {other:?}"),
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    assert!(
        brightness(&screen) > 600,
        "light at first: {}",
        brightness(&screen)
    );

    *colour.lock().unwrap() = Some("1e1e/1e1e/2e2e".to_string());
    screen.send(b"\x1b[I"); // focus comes back
    let deadline = Instant::now() + WAIT;
    while brightness(&screen) > 300 {
        assert!(
            Instant::now() < deadline,
            "still light: {}",
            brightness(&screen)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    // Typing still works after the question.
    screen.send(b"x");
    screen.wait_for("xhello from a file");
    screen.send(b"\x11");
}

/// Waits until the status bar's column moves off where it is at the start of the line, and
/// gives it: the place the caret has once what came before the key that moved it is read.
#[cfg(unix)]
fn column_moved(screen: &mut Screen) -> usize {
    let deadline = Instant::now() + WAIT;
    loop {
        let contents = screen.contents();
        let column = contents.split("Ln 1, Col ").nth(1).and_then(|rest| {
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        });
        if let Some(column) = column.filter(|&column| column != 1) {
            return column;
        }
        if Instant::now() > deadline {
            let story = screen.story();
            panic!("the caret never moved:\n{contents}\n{story}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// An answer the terminal sends after Cellix has stopped waiting for it is the terminal's and
/// never keys. On a loaded machine the background's answer came late and was typed into the
/// open file as `11;rgb:1010/1111/1414`, and its tab showed it changed. Here the terminal
/// starts its answer about the colour in time and ends it late, then answers late in full,
/// as a slow link does, and the same again once Cellix asks on coming back into focus.
/// Nothing is typed, nothing changes, and a key typed right after the answers arrives.
#[test]
#[cfg(unix)]
fn pty_an_answer_that_comes_late_is_never_typed() {
    let dir = project();
    // Asked its colour, the terminal gets as far as this before the wait runs out.
    let started = (b"]11;?".to_vec(), b"\x1b]11;rgb:10".to_vec());
    let mut screen = Screen::start_with_answers(dir.path(), &["hello.txt"], vec![started]);
    screen.wait_for("hello from a file");
    screen.wait_for("Ln 1, Col 1");
    // A clean file tab shows its close mark. Compass may show an unrelated
    // pending-work dot elsewhere in the same frame.
    let assert_clean_tab = |contents: &str| {
        assert!(
            contents.lines().any(|row| row
                .split_once("hello.txt")
                .is_some_and(|(_, tail)| tail.trim_start().starts_with('x'))),
            "expected the clean hello.txt tab:\n{contents}"
        );
    };
    assert_clean_tab(&screen.contents());
    // The rest of that answer, and of the others asked with it.
    screen.send(b"10/1111/1414\x1b\\\x1b[6;37;17t\x1b[?1016;2$y\x1b[?62;22c");
    // Answers in full, as to questions asked again, ended both ways an OSC can end.
    screen.send(b"\x1b]11;rgb:1010/1111/1414\x1b\\\x1b[6;37;17t\x1b[?62;22c");
    screen.send(b"\x1b]11;rgb:1010/1111/1414\x07\x1b[?62;22c");
    // The graphics answers, where the wait had read as far as the mode's report before them.
    screen.send(b"\x1b_Gi=31;OK\x1b\\\x1b_Gi=32;EINVAL:refused\x1b\\\x1b[?5522;2$y\x1b[?62;22c");
    // End: the caret goes to the end of the line, as far as the line is long.
    screen.send(b"\x1b[F");
    let column = column_moved(&mut screen);
    let contents = screen.contents();
    assert_eq!(column, 18, "the line is as it was:\n{contents}");
    assert!(!contents.contains("rgb"), "{contents}");
    assert_clean_tab(&contents);

    // Back in focus, Cellix asks the colour again, and the answer starts and ends late again.
    let asked = |screen: &Screen| {
        let all = screen.all.lock().unwrap();
        let at = all.windows(5).rposition(|w| w == b"]11;?");
        let count = all.windows(5).filter(|w| *w == b"]11;?").count();
        // The pointer's shape is said in the frame drawn after it, once the wait has run out.
        let drawn = at.is_some_and(|at| all[at..].windows(4).any(|w| w == b"]22;"));
        count >= 2 && drawn
    };
    screen.send(b"\x1b[I");
    let deadline = Instant::now() + WAIT;
    while !asked(&screen) {
        assert!(
            Instant::now() < deadline,
            "never asked again: {}",
            screen.story()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    // The rest of it, and a key right after.
    screen.send(b"10/1111/1414\x1b\\\x1b[?62;22cx");
    screen.wait_for("hello from a filex");
    screen.send(b"\x13"); // Ctrl+S
    screen.wait_for("Saved hello.txt");
    let contents = screen.contents();
    assert!(!contents.contains("rgb"), "{contents}");
    screen.send(b"\x11");
    screen.wait_exit();
    let saved = std::fs::read_to_string(dir.path().join("hello.txt")).unwrap();
    assert_eq!(saved, "hello from a filex\n");
}

/// A report of the terminal's that Cellix never asked for takes nothing with it. One that a
/// program before it had turned on and left on, as of the system going dark, `CSI ? 997 ; 1 n`,
/// held all that came after it till a `c` or a `u` was typed (to-do #361).
#[test]
#[cfg(unix)]
fn a_report_nobody_asked_for_holds_no_input() {
    let dir = project();
    let lines: Vec<_> = (1..=80).map(|n| format!("line {n:02}\n")).collect();
    std::fs::write(dir.path().join("hello.txt"), lines.concat()).unwrap();
    let mut screen = Screen::start(dir.path(), &["hello.txt"]);
    screen.wait_for("line 05");
    screen.wait_for("Ln 1, Col 1");
    let place = |contents: &str, words: &str| {
        let row = contents
            .lines()
            .position(|row| row.contains(words))
            .unwrap();
        let line = contents.lines().nth(row).unwrap();
        (line[..line.find(words).unwrap()].chars().count(), row)
    };
    let first = screen.contents();
    assert!(!first.contains("line 32"), "{first}");
    let (x, y) = place(&first, "line 05");
    // Each behind a report of its own, and none with a `c` or a `u` in it.
    let sent = [
        (
            "a click",
            format!("\x1b[<0;{0};{1}M\x1b[<0;{0};{1}m", x + 1, y + 1),
            "Ln 5, Col 1",
        ),
        ("letters", "ohm".into(), "ohmline 05"),
        (
            "the wheel",
            format!("\x1b[<65;{};{}M", x + 1, y + 1).repeat(9),
            "line 32",
        ),
    ];
    let mut lost = Vec::new();
    for (what, keys, seen) in &sent {
        screen.send(format!("\x1b[?997;1n{keys}").as_bytes());
        let deadline = Instant::now() + Duration::from_secs(8);
        while !screen.contents().contains(seen) {
            if Instant::now() > deadline {
                lost.push(*what);
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let contents = screen.contents();
    assert!(lost.is_empty(), "never arrived: {lost:?}\n{contents}");
    assert!(!contents.contains("997"), "{contents}");
    screen.send(b"\x13"); // Ctrl+S
    screen.wait_for("Saved hello.txt");
    screen.send(b"\x11");
    screen.wait_exit();
    let saved = std::fs::read_to_string(dir.path().join("hello.txt")).unwrap();
    assert_eq!(saved, lines.concat().replace("line 05", "ohmline 05"));
}

/// An answer whose Esc was given as a key before the rest came, and whose rest is cut again, is
/// put together while one is owed: nothing of it is typed. So is the system's going dark
/// (codex-review on c120c0ea4, 2).
#[test]
#[cfg(unix)]
fn a_report_cut_twice_while_an_answer_is_owed_is_not_typed() {
    // When the trace says each of these keys was read, in order.
    let read_at = |trace: &str, keys: &str| -> Vec<f64> {
        let reads = trace.lines().filter(|line| line.contains(keys));
        reads
            .map(|line| line.split(' ').next().unwrap().parse().unwrap())
            .collect()
    };
    let attempt = |start: &str, end: &str| -> Option<String> {
        let begun = Instant::now();
        let dir = project();
        let aside = tempfile::tempdir().unwrap();
        let trace = aside.path().join("trace.txt");
        // Asked its colour, the terminal gets as far as this before the wait runs out.
        let started = (b"]11;?".to_vec(), b"\x1b]11;rgb:10".to_vec());
        let answers = Arc::new(Mutex::new(vec![started]));
        let env = [("CELLIX_INPUT_TRACE", trace.as_path())];
        let said = (Colour::default(), answers);
        let mut screen = Screen::start_full(dir.path(), &["hello.txt"], &env, said);
        screen.wait_for("hello from a file");
        screen.wait_for("Ln 1, Col 1");
        screen.send(b"10/1111/1414\x1b\\\x1b[6;37;17t\x1b[?1016;2$y\x1b[?62;22c");
        std::thread::sleep(Duration::from_millis(300));
        let traced = || std::fs::read_to_string(&trace).unwrap_or_default();
        let before = traced().len();
        screen.send(b"\x1b");
        let deadline = Instant::now() + WAIT;
        while !traced()[before..].contains("window read key Esc") {
            assert!(Instant::now() < deadline, "no Esc: {}", screen.story());
            std::thread::sleep(Duration::from_millis(1));
        }
        screen.send(start.as_bytes());
        // No sleep: at a low priority the system makes a short one several times longer.
        let sent = Instant::now();
        while sent.elapsed() < Duration::from_millis(20) {
            std::thread::yield_now();
        }
        screen.send(format!("{end}x").as_bytes());
        let sent = sent.elapsed();
        screen.wait_for("xhello from a file");
        let traced = traced();
        let esc = read_at(&traced[before..], "window read key Esc")[0];
        let keys = read_at(&traced[before..], "window read key char");
        // The rest within the 100 ms each wait has, and an answer still owed, for 10 s after the
        // first wait. Later, and they're keys, as they should be: that's another case.
        let gaps = [keys[0] - esc, keys[start.len()] - keys[start.len() - 1]];
        let late = gaps.iter().any(|gap| *gap > 0.08) || begun.elapsed() > Duration::from_secs(8);
        eprintln!("{start} came late {late}: read {gaps:?}, sent {sent:?} apart");
        if late {
            return None;
        }
        screen.send(b"\x13"); // Ctrl+S
        screen.wait_for("Saved hello.txt");
        screen.send(b"\x11");
        screen.wait_exit();
        Some(std::fs::read_to_string(dir.path().join("hello.txt")).unwrap())
    };
    for (start, end) in [("[?62;", "22c"), ("[?997;", "1n")] {
        let saved = (0..6).find_map(|_| attempt(start, end));
        assert_eq!(saved.as_deref(), Some("xhello from a file\n"), "{start}");
    }
}

/// The terminal's device attributes come to the loop once each, in order with a cell's size said
/// before them, and are no input: nothing is typed, and they end nothing that was under way. Here
/// that's a colour whose rest, behind them, would be typed into the file.
#[test]
#[cfg(unix)]
fn device_attributes_come_once_in_order_and_are_no_input() {
    let dir = project();
    let root = dir.path().canonicalize().unwrap();
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let home = tempfile::tempdir().unwrap();
    let mut window = PixelWindow::start(&root, home.path(), "local", cache.path());
    window.wait("no page", |w| w.says("hello from a file"));
    let before = window.traced().len();
    let size = window.says_wide(window.cell.0);
    let whole = format!("{size}\x1b[?62;22c{size}\x1b[?6c");
    window.screen.send(whole.as_bytes());
    window.screen.send(b"\x1b]11;rgb:1010/");
    window.screen.send(b"\x1b[?62;22c");
    window.screen.send(b"1111/1414\x1b\\");
    window.screen.send(b"\x1b[Fx");
    window.wait("no key", |w| w.says("hello from a filex"));
    let trace = window.traced();
    let answers: Vec<_> = (trace[before..].lines())
        .filter_map(|line| line.split_once("window read ").map(|(_, what)| what))
        .filter(|what| ["CellSize", "DeviceAttributes"].contains(what))
        .collect();
    let [size, end] = ["CellSize", "DeviceAttributes"];
    assert_eq!(answers, [size, end, size, end, end], "{trace}");
    window.screen.send(b"\x13"); // Ctrl+S
    window.wait("not saved", |w| w.says("Saved hello.txt"));
    let saved = std::fs::read_to_string(root.join("hello.txt")).unwrap();
    assert_eq!(saved, "hello from a filex\n");
    window.screen.send(b"\x11");
    window.screen.wait_exit();
}

/// Cellix with an empty file open, in a terminal dark at first that then answers its colour with
/// `colour`, or not.
#[cfg(unix)]
struct Typed {
    _dirs: [tempfile::TempDir; 2],
    path: std::path::PathBuf,
    trace: std::path::PathBuf,
    colour: Colour,
    screen: Screen,
}

#[cfg(unix)]
impl Typed {
    fn start() -> Self {
        Self::start_waiting("1")
    }

    /// The same, where the terminal's answers have so many times as long to come.
    fn start_waiting(times: &str) -> Self {
        let (dir, beside) = (project(), tempfile::tempdir().unwrap());
        let path = dir.path().join("typed.txt");
        std::fs::write(&path, "").unwrap();
        let trace = beside.path().join("trace.txt");
        let env = [
            ("CELLIX_INPUT_TRACE", trace.as_path()),
            (ANSWER_TIMES, Path::new(times)),
        ];
        let colour = Colour::default();
        let mut screen = Screen::start_answering(dir.path(), &["typed.txt"], &env, colour.clone());
        screen.wait_for("Ln 1");
        assert!(editor_brightness(&screen) < 300, "dark at first");
        Self {
            _dirs: [dir, beside],
            path,
            trace,
            colour,
            screen,
        }
    }

    fn answers_light(&self) {
        *self.colour.lock().unwrap() = Some("ffff/ffff/ffff".to_string());
    }

    fn wait_light(&self, what: &str) {
        let deadline = Instant::now() + WAIT;
        while editor_brightness(&self.screen) < 600 {
            assert!(Instant::now() < deadline, "{what}: still dark");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Saves it, and says what's in it once that's `text`, or a while after.
    fn saved(&mut self, text: &str) -> String {
        self.screen.send(b"\x13"); // Ctrl+S
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let saved = std::fs::read_to_string(&self.path).unwrap();
            if saved.trim() == text || Instant::now() > deadline {
                return saved.trim().to_string();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// How often the window has read an Esc by itself, by its trace: the fork gives one that nothing
/// went on with in time. The second of two is one such, whether or not it turns out a key.
#[cfg(unix)]
fn escs_read(trace: &Path) -> usize {
    let trace = std::fs::read_to_string(trace).unwrap_or_default();
    let second = trace.matches("window has the second ESC").count();
    trace.matches("window read key Esc").count() + second
}

/// Says how many times as long as they have the terminal's answers get to come. With enough of it,
/// what a test sends next goes by what the trace says has happened, and a slow machine shows the
/// same as a fast one: by the clock three tests failed on GitHub's Mac alone (to-do #409).
#[cfg(unix)]
const ANSWER_TIMES: &str = "CELLIX_ANSWER_TIMES_FOR_TEST";

/// Waits till the window's trace says so of itself.
#[cfg(unix)]
fn wait_traced(trace: &Path, what: &str, said: impl Fn(&str) -> bool) {
    let deadline = Instant::now() + WAIT;
    loop {
        let lines = std::fs::read_to_string(trace).unwrap_or_default();
        if said(&lines) {
            return;
        }
        assert!(Instant::now() < deadline, "never {what}:\n{lines}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// How often the terminal was asked its colour.
#[cfg(unix)]
fn colours_asked(screen: &Screen) -> usize {
    let all = screen.all.lock().unwrap();
    all.windows(5).filter(|w| *w == b"]11;?").count()
}

/// Sends what says the window came back, and waits until Cellix has asked the terminal its
/// colour, which this one leaves unanswered.
#[cfg(unix)]
fn come_back_asked(screen: &mut Screen, bytes: &[u8]) {
    let (before, deadline) = (colours_asked(screen), Instant::now() + WAIT);
    screen.send(bytes);
    while colours_asked(screen) == before {
        assert!(Instant::now() < deadline, "never asked: {}", screen.story());
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// What comes while the terminal is asked its colour, as the window comes back, is the person's:
/// that question's wait read it, and lost it. Nor is it asked in a paste, begun in the same write:
/// the answer, which comes at once, would be the paste's text (to-do #314).
#[test]
#[cfg(unix)]
fn what_comes_as_the_colour_is_asked_is_kept() {
    let mut typed = Typed::start();
    come_back_asked(&mut typed.screen, b"\x1b[I");
    typed.screen.send(b"kept ");
    std::thread::sleep(READ);
    typed.answers_light();
    let before = colours_asked(&typed.screen);
    typed.screen.send(b"\x1b[I\x1b[200~one ");
    std::thread::sleep(READ);
    assert_eq!(colours_asked(&typed.screen), before, "asked in a paste");
    typed.screen.send(b"two\x1b[201~");
    typed.wait_light("asked after it");
    assert_eq!(typed.saved("kept one two"), "kept one two");
    typed.screen.close();
    let _ = typed.screen.wait_end();
}

/// The shell Cellix was started from, which reads what's on the terminal for a second once Cellix
/// has left, and the file that then holds it.
#[cfg(unix)]
fn shell_that_reads(dir: &Path) -> (CommandBuilder, std::path::PathBuf) {
    let (script, left) = (dir.join("shell"), dir.join("left"));
    let (part, whole) = (left.with_extension("part"), left.display());
    let part = part.display();
    let lines = format!(
        "\"$@\"\nstty -icanon -echo min 0 time 10\ncat > '{part}'\nmv '{part}' '{whole}'\n"
    );
    std::fs::write(&script, lines).unwrap();
    let mut under = CommandBuilder::new("/bin/sh");
    under.arg(&script);
    under.arg(env!("CARGO_BIN_EXE_cellix"));
    (under, left)
}

#[cfg(unix)]
fn left_to_the_shell(screen: &mut Screen, left: &Path) -> String {
    let deadline = Instant::now() + WAIT;
    while !left.exists() {
        assert!(Instant::now() < deadline, "no end: {}", screen.story());
        std::thread::sleep(Duration::from_millis(20));
    }
    String::from_utf8_lossy(&std::fs::read(left).unwrap()).into_owned()
}

/// The colour that Cellix asked just before it leaves isn't typed into the shell: what the shell
/// would read is read here once Cellix has ended (to-do #314). With nothing asked, the same bytes
/// are there: the reader does read them. Kept past the question's time, it's taken as well.
/// Each piece goes as the trace says that Cellix is there, whatever the machine takes for it.
#[test]
#[cfg(unix)]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release build doesn't give the answers longer to come"
)]
fn a_colour_asked_as_cellix_leaves_isnt_left_to_the_shell() {
    const HELD: &str = "window is held up as it leaves";
    const WAITS: &str = "window leaves, and waits ";
    let answer = b"\x1b]11;rgb:ffff/ffff/ffff\x07";
    // What the shell has, and the trace. A piece with nothing to wait for goes 40 ms on.
    let left = |asks: bool, (times, delay): (&str, &str), pieces: &[(&str, &[u8])]| {
        let (dir, beside) = (project(), tempfile::tempdir().unwrap());
        let (under, left) = shell_that_reads(dir.path());
        let trace = beside.path().join("trace.txt");
        let env = [
            ("CELLIX_LEAVE_DELAY_FOR_TEST", Path::new(delay)),
            ("CELLIX_INPUT_TRACE", trace.as_path()),
            (ANSWER_TIMES, Path::new(times)),
        ];
        let said = (Colour::default(), Answers::default());
        let mut screen =
            Screen::start_command(under, dir.path(), &["hello.txt"], &env, said, (100, 30));
        screen.wait_for("hello from a file");
        std::thread::sleep(READ);
        if asks {
            come_back_asked(&mut screen, b"\x1b[I");
        }
        screen.send(b"\x11"); // Ctrl+Q
        for (after, piece) in pieces {
            if after.is_empty() {
                std::thread::sleep(Duration::from_millis(40));
            } else {
                wait_traced(&trace, after, |lines| lines.contains(after));
            }
            screen.send(piece);
        }
        let left = left_to_the_shell(&mut screen, &left);
        (left, std::fs::read_to_string(&trace).unwrap())
    };
    let (rest, _) = left(false, ("1", "1000"), &[(HELD, answer)]);
    assert!(rest.contains("rgb:ffff"), "the reader reads");
    // It waits 5 s for this one, which comes at once.
    let (rest, trace) = left(true, ("20", "0"), &[(WAITS, answer)]);
    assert_eq!(rest, "", "{trace}");
    // Asked for 2 s, and held up for 3.
    let (rest, trace) = left(true, ("8", "3000"), &[(HELD, answer)]);
    assert!(trace.contains(&format!("{WAITS}0 ms")), "{trace}");
    assert_eq!(rest, "", "{trace}");
    // A cell's size that comes late answers another question, and ends no wait for this one.
    // The answer comes 80 ms behind it: a Cellix that went by the size has gone by then.
    let late: &[(&str, &[u8])] = &[
        (WAITS, b"\x1b[6;40;19t"),
        ("window read CellSize", b""),
        ("", b""),
        ("", answer),
    ];
    let (rest, trace) = left(true, ("20", "0"), late);
    assert_eq!(rest, "", "{trace}");
    let (_, behind) = trace.split_once("window read CellSize").unwrap();
    let (waiting, _) = behind.split_once("window has waited").expect(&trace);
    assert!(
        waiting.contains("window read key"),
        "went by the size:\n{trace}"
    );
    // And one that never ends, a letter at a time, keeps Cellix no longer than the question does:
    // 2 s, of the 4.8 these take.
    let mut paced: Vec<(&str, &[u8])> = vec![(WAITS, b"\x1b]11;")];
    paced.extend([("", b"f".as_slice()); 120]);
    let (rest, trace) = left(true, ("8", "0"), &paced);
    let rest = rest.matches('f').count();
    assert!(rest >= 60, "only {rest} of 120 left to the shell:\n{trace}");
    assert!(rest < 120, "it waited for none:\n{trace}");
}

/// How bright the editor's background is drawn, red, green and blue added up, once it's drawn.
#[cfg(unix)]
fn editor_brightness(screen: &Screen) -> u32 {
    let deadline = Instant::now() + WAIT;
    loop {
        let cell = {
            let parser = screen.parser.lock().unwrap();
            parser.screen().cell(10, 60).map(|c| c.bgcolor())
        };
        match cell {
            Some(vt100::Color::Rgb(r, g, b)) => return u32::from(r) + u32::from(g) + u32::from(b),
            other => assert!(Instant::now() < deadline, "no colour: {other:?}"),
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// What a late answer says of the colour still counts: started in a terminal that doesn't
/// answer in time, Cellix keeps its own dark colours, and turns light when the answer comes.
#[test]
#[cfg(unix)]
fn pty_a_late_answer_about_the_colour_still_counts() {
    let dir = project();
    let mut screen = Screen::start(dir.path(), &["hello.txt"]);
    screen.wait_for("hello from a file");
    let dark = editor_brightness(&screen);
    assert!(dark < 300, "dark at first: {dark}");
    screen.send(b"\x1b]11;rgb:ffff/ffff/ffff\x1b\\\x1b[?62;22c");
    let deadline = Instant::now() + WAIT;
    while editor_brightness(&screen) < 600 {
        assert!(
            Instant::now() < deadline,
            "still dark: {}",
            screen.contents()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    screen.send(b"x");
    screen.wait_for("xhello from a file");
    assert!(!screen.contents().contains("rgb"), "{}", screen.contents());
    screen.send(b"\x11");
}

#[test]
fn cli_reads_comments_over_socket() {
    let dir = project();
    let mut screen = Screen::start(dir.path(), &["hello.txt"]);
    screen.wait_for("hello from a file");
    screen.send(b"\x1bc");
    screen.wait_for("Enter sends");
    screen.send(b"from a human\r");
    // The box closing is the comment kept. A ◆ isn't: on the cell tier the Comments icon at
    // the top right is one, there from the start, so the CLI could ask before Enter landed.
    screen.wait_gone("Enter sends");
    let cli = |args: &[&str]| {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(args)
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let json = cli(&["comments"]);
    assert!(json.contains(r#""file":"hello.txt""#), "{json}");
    assert!(json.contains(r#""text":"from a human""#), "{json}");
    assert!(cli(&["comments", "--take"]).contains("from a human"));
    assert_eq!(cli(&["comments"]).trim(), "[]");
    // The agent hears what came of it once it has: it said "ok" before Cellix had tried.
    let opened = cli(&["open", "other.txt"]);
    assert!(
        opened.starts_with("Opened ") && opened.trim().ends_with("other.txt"),
        "{opened}"
    );
    screen.wait_for("other contents");
    let missing = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
        .args(["open", "missing.txt"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&missing.stderr);
    assert!(!missing.status.success(), "{missing:?}");
    assert!(
        said.contains("Could not open") && said.contains("missing.txt"),
        "{said}"
    );
    screen.send(b"\x11");
    screen.wait_exit();
}

/// Two Cellix on one folder, the first left running as in tmux or behind a dropped SSH link:
/// an agent's `cellix open` opened its file in that one, out of sight, and its replies were
/// told there was no such comment. The one opened last takes the folder's agents, and once it
/// closes the first takes them back.
#[test]
#[cfg(unix)]
fn an_agent_reaches_the_cellix_opened_last_on_its_folder() {
    agent_opens_file(false);
}

/// With two views of the same workspace the agent's open reaches both.
#[test]
#[cfg(unix)]
fn an_agent_opens_a_file_in_both_views_of_one_server() {
    agent_opens_file(true);
}

#[cfg(unix)]
fn agent_opens_file(shared: bool) {
    let dir = project();
    let open = || {
        std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(["open", "other.txt"])
            .current_dir(dir.path())
            .output()
            .unwrap()
    };
    // Clear the override so the shared case also proves the Unix default.
    let mode = if shared { "" } else { "local" };
    let trace = tempfile::tempdir().unwrap();
    let trace = trace.path().join("trace");
    let env = [
        ("CELLIX_SERVER", Path::new(mode)),
        ("CELLIX_INPUT_TRACE", trace.as_path()),
    ];
    let mut older = Screen::start_with(dir.path(), &["hello.txt"], &env);
    older.wait_for("hello from a file");
    let mut newer = Screen::start_with(dir.path(), &["hello.txt"], &env);
    newer.wait_for("hello from a file");
    let opened = open();
    assert!(opened.status.success(), "{opened:?}");
    newer.wait_for("other contents");
    if shared && std::env::var_os("CELLIX_STATE").is_none_or(|on| on != "off") {
        // Each window drawn from the workspace's state has its own file in front: the one used
        // last shows what the agent opened, and the other has its tab.
        older.wait_for("other.txt x");
        std::thread::sleep(READ);
        click_on(&mut older, "other.txt x");
        std::thread::sleep(READ * 3);
        assert!(
            older.contents().contains("other contents"),
            "{}{}",
            older.contents(),
            trace_end(&trace)
        );
        older.wait_for("other contents");
    } else if shared {
        older.wait_for("other contents");
    } else {
        assert!(
            !older.contents().contains("other contents"),
            "the older stayed as it was"
        );
    }
    newer.send(b"\x11");
    newer.wait_exit();
    // The older takes the folder back within a few seconds of the newer closing.
    let deadline = Instant::now() + WAIT;
    while !open().status.success() {
        assert!(
            Instant::now() < deadline,
            "the older never took the folder back"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    older.wait_for("other contents");
    older.send(b"\x11");
    older.wait_exit();
}

/// Agents reach Cellix through the folder's broker, which a hang-up doesn't end: it holds the
/// folder's socket while what the folder left running runs, with no Cellix attached, and the
/// next Cellix on the folder attaches to it and answers agents again. Once nothing runs and no
/// Cellix is attached, it ends and takes the socket with it. Before it, a dropped SSH
/// connection took the socket with the window, and agents talking to each other through it
/// stopped.
#[test]
#[cfg(unix)]
fn the_folders_broker_outlives_a_hang_up_and_the_next_cellix_attaches() {
    let dir = project();
    let root = dir.path().canonicalize().unwrap();
    let socket = cellix_agent::socket_path(&root);
    // Short, since a socket's path has to fit in about a hundred bytes.
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let env = [
        ("XDG_CACHE_HOME", cache.path()),
        ("SHELL", Path::new("/bin/sh")),
    ];
    let open = || {
        std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(["open", "other.txt"])
            .current_dir(dir.path())
            .env("XDG_CACHE_HOME", cache.path())
            .output()
            .unwrap()
    };
    let mut screen = Screen::start_with(dir.path(), &["hello.txt"], &env);
    screen.wait_for("hello from a file");
    screen.send(b"\x0a"); // Ctrl+J, a terminal in the side pane, which runs on
    screen.send(b"echo marker-$((40+2))\r");
    screen.wait_for("marker-42");
    screen.send(b"sleep 600\r");
    std::thread::sleep(Duration::from_millis(700));
    screen.signal(libc::SIGHUP);
    screen.wait_exit();
    drop(screen);

    // The window is gone, and the broker still holds the socket: it answers, though with no
    // Cellix in front nothing can open a file.
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        std::os::unix::net::UnixStream::connect(&socket).is_ok(),
        "the broker went with the window"
    );
    assert!(!open().status.success(), "no window, yet a file opened");

    // The next Cellix on the folder attaches, and agents reach it.
    let mut next = Screen::start_with(dir.path(), &["hello.txt"], &env);
    next.wait_for("hello from a file");
    let opened = open();
    assert!(opened.status.success(), "{opened:?}");
    next.wait_for("other contents");

    // Nothing left running and no Cellix attached: the broker ends, and the socket with it.
    let _ = std::process::Command::new("pkill")
        .args(["-f", &cache.path().display().to_string()])
        .status();
    next.close();
    next.wait_exit();
    let deadline = Instant::now() + WAIT;
    while socket.exists() {
        assert!(Instant::now() < deadline, "the broker never ended");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The folder's broker runs in a launchd job of its own, not the job of whatever started the
/// window (here the test, standing in for the terminal app, whose quit takes every process in
/// its job, setsid or not), and takes its job away as it ends.
#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "launchd jobs are macOS's")]
fn the_folders_broker_runs_in_a_launchd_job_of_its_own_and_takes_it_away_as_it_ends() {
    #[cfg(target_os = "macos")]
    the_folders_broker_runs_in_a_launchd_job_of_its_own_and_takes_it_away_as_it_ends_on_macos();
}

#[cfg(target_os = "macos")]
fn the_folders_broker_runs_in_a_launchd_job_of_its_own_and_takes_it_away_as_it_ends_on_macos() {
    let dir = project();
    let root = dir.path().canonicalize().unwrap();
    let socket = cellix_agent::socket_path(&root);
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let env = [("XDG_CACHE_HOME", cache.path())];
    let mut screen = Screen::start_with(dir.path(), &["hello.txt"], &env);
    screen.wait_for("hello from a file");
    let deadline = Instant::now() + WAIT;
    while !socket.exists() {
        assert!(Instant::now() < deadline, "no broker answered");
        std::thread::sleep(Duration::from_millis(50));
    }
    let wanted = format!("cellix serve {}", root.display());
    let found = std::process::Command::new("pgrep")
        .args(["-f", &wanted])
        .output()
        .unwrap();
    let pid: i32 = String::from_utf8_lossy(&found.stdout)
        .lines()
        .next()
        .and_then(|line| line.trim().parse().ok())
        .expect("the broker's process");
    let job_of = |pid: i32| {
        let printed = std::process::Command::new("/bin/launchctl")
            .args(["print", &format!("pid/{pid}")])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&printed.stdout).to_string();
        text.split("resource coalition = {")
            .nth(1)
            .and_then(|block| {
                block
                    .lines()
                    .find_map(|line| line.trim().strip_prefix("name = "))
            })
            .map(|name| name.trim().to_string())
            .unwrap_or_else(|| panic!("no coalition for {pid}: {text}"))
    };
    let broker = job_of(pid);
    assert_ne!(broker, job_of(std::process::id() as i32));
    assert!(broker.starts_with("dev.cellix.apart.broker."), "{broker}");
    let loaded = |label: &str| {
        std::process::Command::new("/bin/launchctl")
            .args(["list", label])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
    };
    assert!(loaded(&broker));

    // With no window attached and nothing running, the broker ends, and its job with it.
    screen.close();
    screen.wait_exit();
    let deadline = Instant::now() + WAIT;
    while socket.exists() || loaded(&broker) {
        assert!(
            Instant::now() < deadline,
            "the broker or its job {broker} stayed"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The wheel over a full-screen program in the side pane reaches the program, as its own
/// wheel, in the Cellix that started it and in the next one, which joins it after a hang-up
/// with the program's mode changes long gone from what its host keeps. The stand-in starts as
/// Codex 0.174 does (seen in a PTY probe: bracketed paste, the Kitty keys, focus, the
/// alternate screen, the wheel's arrows off, every mouse report in SGR), then prints more
/// than the host keeps. From the user, on 0.25.3: "After resumes, I lost the codex scroll: it
/// scrolls the window but not the codex inside messages." The whole path, through the real
/// binary, the host and a terminal tab.
#[test]
#[cfg(unix)]
fn the_wheel_over_a_rejoined_full_screen_program_still_reaches_it() {
    let dir = project();
    let root = dir.path().canonicalize().unwrap();
    let heard = root.join("heard");
    let program = root.join("stand-in-codex");
    let script = format!(
        "#!/bin/sh\nstty raw -echo\n\
         printf '\\033[?2004h\\033[>7u\\033[?1004h\\033[?1049h\\033[?1007l'\n\
         printf '\\033[?1000h\\033[?1002h\\033[?1003h\\033[?1006h'\n\
         head -c 5000000 /dev/zero | tr '\\0' x\n\
         printf '\\033[H\\033[2Jstand-in ready\\r\\n'\n\
         exec cat >> '{}'\n",
        heard.display()
    );
    crate::test_program::write_program(&program, script).unwrap();
    // Short, since a socket's path has to fit in about a hundred bytes.
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let env = [
        ("XDG_CACHE_HOME", cache.path()),
        ("SHELL", Path::new("/bin/sh")),
    ];
    // A notch up over the program, and what the program hears of it.
    let wheel_heard = |screen: &mut Screen| {
        // The program holds the file open, so only what comes after is looked at.
        let since = std::fs::read(&heard).map_or(0, |h| h.len());
        let (column, row) = cell_of(screen, "stand-in ready").expect("the program on screen");
        let deadline = Instant::now() + WAIT;
        loop {
            screen.send(format!("\x1b[<64;{column};{row}M").as_bytes());
            std::thread::sleep(Duration::from_millis(200));
            let got = std::fs::read(&heard).unwrap_or_default().split_off(since);
            if got.windows(5).any(|w| w == b"\x1b[<64") {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "the wheel never reached the program: it heard {:?}\n{}",
                String::from_utf8_lossy(&got),
                screen.contents()
            );
        }
    };

    let mut screen = Screen::start_with(&root, &["hello.txt"], &env);
    screen.wait_for("hello from a file");
    screen.send(b"\x0a"); // Ctrl+J, a terminal in the side pane
    screen.send(format!("{}\r", program.display()).as_bytes());
    screen.wait_for("stand-in ready");
    wheel_heard(&mut screen);

    // The connection drops; the next Cellix on the folder joins what kept running.
    screen.signal(libc::SIGHUP);
    screen.wait_exit();
    drop(screen);
    let mut next = Screen::start_with(&root, &["hello.txt"], &env);
    next.wait_for("kept running while you were away");
    next.wait_for("stand-in ready");
    let before = cell_of(&next, "stand-in ready");
    wheel_heard(&mut next);
    // Nothing of Cellix's own moved under the wheel: the program's screen stands as it was.
    assert_eq!(
        cell_of(&next, "stand-in ready"),
        before,
        "{}",
        next.contents()
    );

    let _ = std::process::Command::new("pkill")
        .args(["-f", &cache.path().display().to_string()])
        .status();
    next.close();
    let _ = next.wait_end();
}

/// The questions a program in a terminal tab asks its terminal as it starts, as Codex does:
/// the device's attributes, the cursor's place, the colours, a mode, the Kitty keys.
#[cfg(unix)]
const ASKED_AT_START: &str =
    "printf '\\033[c\\033[6n\\033]10;?\\033\\\\\\033]11;?\\033\\\\\\033[?1007$p\\033[?u'";

/// Starts `script` as a program in a terminal tab of a Cellix on `root`, waits for `shown`,
/// hangs that Cellix up and starts the next, which joins the program, and gives it once it
/// shows `shown` again and has had a moment to take in what the host kept, with how long
/// `heard` was as the first one hung up.
#[cfg(unix)]
fn rejoined_after_a_hang_up(
    root: &Path,
    cache: &Path,
    (script, shown): (&str, &str),
    heard: &Path,
) -> (Screen, usize) {
    let program = root.join("stand-in");
    crate::test_program::write_program(&program, format!("#!/bin/sh\n{script}")).unwrap();
    let env = [("XDG_CACHE_HOME", cache), ("SHELL", Path::new("/bin/sh"))];
    let mut screen = Screen::start_with(root, &["hello.txt"], &env);
    screen.wait_for("hello from a file");
    screen.send(b"\x0a"); // Ctrl+J, a terminal in the side pane
    screen.send(format!("{}\r", program.display()).as_bytes());
    screen.wait_for(shown);
    std::thread::sleep(Duration::from_millis(500));
    let before = std::fs::read(heard).map_or(0, |h| h.len());
    screen.signal(libc::SIGHUP);
    screen.wait_exit();
    drop(screen);
    let mut next = Screen::start_with(root, &["hello.txt"], &env);
    next.wait_for("kept running while you were away");
    next.wait_for(shown);
    std::thread::sleep(Duration::from_millis(1500));
    (next, before)
}

/// What a file holds from `since` on, with its escapes made visible.
#[cfg(unix)]
fn heard_since(file: &Path, since: usize) -> String {
    let all = std::fs::read(file).unwrap_or_default();
    String::from_utf8_lossy(all.get(since..).unwrap_or_default()).replace('\x1b', "\\e")
}

/// A Cellix joining a program again shows it what the host kept, the program's old questions
/// to its terminal among it, and answered every one of them again: the answers reached the
/// program as input long after it had stopped waiting for them. Only what the program asks
/// after the join is answered. Seen with Codex behind a relay that logged its input: each
/// rejoin sent it `\e[?1007;1$y\e[?6c\e[2;1R\e]10;rgb:…` and the cursor places it asked for
/// since.
#[test]
#[cfg(unix)]
fn a_rejoined_program_is_answered_only_what_it_asks_after_the_join() {
    let dir = project();
    let root = dir.path().canonicalize().unwrap();
    let heard = root.join("heard");
    let again = root.join("ask-again");
    // It asks at its start, and asks again whenever `ask-again` appears, as a program does
    // when something tells it to look at its terminal anew.
    let script = format!(
        "stty raw -echo\n{ASKED_AT_START}\nprintf 'stand-in asked\\r\\n'\n\
         ( while :; do if [ -f '{again}' ]; then rm -f '{again}'; printf '\\033[5n'; fi; \
         sleep 0.1; done ) &\nexec cat >> '{heard}'\n",
        again = again.display(),
        heard = heard.display(),
    );
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let shown = (script.as_str(), "stand-in asked");
    let (mut next, since) = rejoined_after_a_hang_up(&root, cache.path(), shown, &heard);
    // The first Cellix answered as it asked.
    let first = heard_since(&heard, 0);
    assert!(
        first.contains("rgb:"),
        "the first Cellix never answered: {first}"
    );
    // Nothing reached it as the next Cellix joined, though its questions were in what it showed.
    let joined = heard_since(&heard, since);
    for answer in ["$y", "R", "rgb:", "?6c"] {
        assert!(
            !joined.contains(answer),
            "answered an old question again ({answer}): {joined}"
        );
    }
    // A question asked now is answered.
    std::fs::write(&again, "").unwrap();
    let deadline = Instant::now() + WAIT;
    while !heard_since(&heard, since).contains("\\e[0n") {
        assert!(
            Instant::now() < deadline,
            "a question asked after the join went unanswered: {}\n{}",
            heard_since(&heard, since),
            next.contents()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = std::process::Command::new("pkill")
        .args(["-f", &cache.path().display().to_string()])
        .status();
    next.close();
    let _ = next.wait_end();
}

/// The same at a prompt, which is where those answers showed: a program asks its questions,
/// reads the answers and ends, and a line is read at the prompt after it, as a shell's is. A
/// Cellix joining it again typed the old answers there, as if the person had.
#[test]
#[cfg(unix)]
fn a_prompt_rejoined_is_not_typed_answers_to_old_questions() {
    let dir = project();
    let root = dir.path().canonicalize().unwrap();
    let script = format!(
        "stty raw -echo min 0 time 10\n{ASKED_AT_START}\nsleep 1\n\
         dd bs=4096 count=1 > /dev/null 2>&1\nstty sane\nprintf 'prompt> '\nexec cat\n"
    );
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let shown = (script.as_str(), "prompt>");
    let nothing = root.join("nothing");
    let (mut next, _) = rejoined_after_a_hang_up(&root, cache.path(), shown, &nothing);
    let screen = next.contents();
    let prompt = screen.lines().find(|l| l.contains("prompt>")).unwrap_or("");
    assert!(
        !prompt.contains("rgb:") && !prompt.contains("6c"),
        "old answers typed at the prompt: {prompt:?}\n{screen}"
    );
    let _ = std::process::Command::new("pkill")
        .args(["-f", &cache.path().display().to_string()])
        .status();
    next.close();
    let _ = next.wait_end();
}

/// Everything Cellix has written, as text.
#[cfg_attr(not(unix), allow(dead_code))]
fn written(screen: &Screen) -> String {
    String::from_utf8_lossy(&screen.all.lock().unwrap()).into_owned()
}

#[test]
#[cfg(unix)]
fn an_agent_asking_while_cellix_is_behind_becomes_a_terminal_notification() {
    let dir = project();
    let cache = tempfile::Builder::new()
        .prefix("cxn")
        .tempdir_in("/tmp")
        .unwrap();
    let root = dir.path().canonicalize().unwrap();
    // The agent has a tab here: one running outside Cellix, with nothing here to answer it
    // in, isn't listed, counted or rung for. A stand-in for Claude Code that waits.
    let bin = tempfile::tempdir().unwrap();
    let claude = bin.path().join("claude");
    // It runs its own hooks, as a real one does: from its tab, with what Cellix gave it there.
    // Each says how it ended, and none is waited for longer than the test would.
    let script = format!(
        "#!/bin/sh\necho 'stand-in claude'\ncd '{}' || exit 1\nfor kind in notify stop; do\n  \
         left={}\n  \
         until [ -f $kind ]; do\n    \
         left=$((left - 1)); [ $left -gt 0 ] || exit 1; sleep 0.1\n  \
         done\n  \
         cellix hook $kind < $kind > $kind.said 2>&1; echo $? >> $kind.said\n  \
         mv $kind.said $kind.ended\ndone\nexec sleep 60\n",
        bin.path().display(),
        WAIT.as_secs() * 10
    );
    crate::test_program::write_program(&claude, script).unwrap();
    // What it hears of, whole at once.
    let hook = |kind: &str, input: &str| {
        let written = bin.path().join(format!("{kind}.part"));
        std::fs::write(&written, input).unwrap();
        std::fs::rename(&written, bin.path().join(kind)).unwrap();
    };
    // The hook succeeded, to its very end, which can come after its word was heard.
    let succeeded = |kind: &str| {
        let ended = bin.path().join(format!("{kind}.ended"));
        let deadline = Instant::now() + WAIT;
        while !ended.exists() {
            assert!(Instant::now() < deadline, "the {kind} hook never ended");
            std::thread::sleep(Duration::from_millis(50));
        }
        let said = std::fs::read_to_string(&ended).unwrap();
        assert_eq!(said.lines().last(), Some("0"), "the {kind} hook: {said}");
    };
    let cellix = Path::new(env!("CARGO_BIN_EXE_cellix")).parent().unwrap();
    let path = std::env::join_paths([bin.path(), cellix, Path::new("/usr/bin"), Path::new("/bin")])
        .unwrap();
    let path = std::path::PathBuf::from(path);
    let mut screen = Screen::start_with(
        dir.path(),
        &["hello.txt"],
        &[
            ("XDG_CACHE_HOME", cache.path()),
            ("TERM_PROGRAM", Path::new("ghostty")),
            ("TMUX", Path::new("")),
            ("PATH", path.as_path()),
        ],
    );
    screen.wait_for("hello from a file");
    screen.send(b"\x1b[112;6u");
    screen.wait_for("Type to search");
    screen.send(b"Open Claude Code");
    screen.wait_for("Agent: Open Claude Code");
    std::thread::sleep(Duration::from_millis(200));
    screen.send(b"\r");
    screen.wait_for("stand-in claude");
    let asking = format!(
        r#"{{"message":"Claude needs your permission to use Bash","cwd":{:?},"session_id":"s1"}}"#,
        root.to_str().unwrap()
    );
    let expected = "\x1b]777;notify;Cellix";
    // In front, the person sees it in Cellix, and the terminal isn't asked to say it.
    hook("notify", &asking);
    screen.wait_for("needs you");
    succeeded("notify");
    std::thread::sleep(Duration::from_millis(500));
    assert!(!written(&screen).contains(expected), "told while in front");

    // Behind another window, it's the terminal's own notification, through OSC 777 for
    // Ghostty, saying where and what.
    screen.send(b"\x1b[O");
    let finished = format!(
        r#"{{"cwd":{:?},"session_id":"s1"}}"#,
        root.to_str().unwrap()
    );
    hook("stop", &finished);
    let name = root.file_name().unwrap().to_string_lossy().into_owned();
    let wanted = format!("\x1b]777;notify;Cellix · {name};Claude Code finished its turn\x1b\\");
    let deadline = Instant::now() + WAIT;
    while !written(&screen).contains(&wanted) {
        assert!(
            Instant::now() < deadline,
            "no notification: {:?}",
            written(&screen).rsplit('\n').next()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        written(&screen).matches(expected).count(),
        1,
        "one per event"
    );
    succeeded("stop");
    // Quit from the file, stopping the agent's stand-in.
    let press = |screen: &mut Screen, words: &str| {
        let contents = screen.contents();
        let (row, column) = contents
            .lines()
            .enumerate()
            .find_map(|(row, line)| Some((row, line[..line.find(words)?].chars().count())))
            .unwrap_or_else(|| panic!("no {words}: {contents}"));
        let (x, y) = (column + 2, row + 1);
        screen.send(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
    };
    press(&mut screen, "hello from a file");
    screen.send(b"\x11");
    screen.wait_for("Stop and Quit");
    std::thread::sleep(READ);
    press(&mut screen, "Stop and Quit");
    screen.wait_exit();
}

/// A user quit with Stop and Quit to restart his machine for an update, and next time had to
/// resume every agent himself with `claude -r`: Stop forgot them, where a restart keeps them.
/// Stand-ins for Claude Code and Codex, each leaving its session's id through the hook as the
/// real one does, are stopped by quitting; the dialog says Stop and Quit doesn't lose their
/// conversations. Cellix started again in the folder shows each tab as stopped by quitting,
/// and Resume All starts each agent on its own session.
#[test]
#[cfg(unix)]
fn agents_stopped_by_quitting_are_offered_back_to_resume_their_own_conversations() {
    stopped_pair(false);
}

#[cfg(unix)]
#[test]
fn split_sessions_survive_stop_restart_and_resume() {
    stopped_pair(true);
}

#[cfg(unix)]
fn stopped_pair(split: bool) {
    let dir = project();
    let home = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    let args = bin.path().join("args.log");
    // Each says how it was started, then runs the hook through a shell as the agent does: one
    // that runs on after it, so the shell is its parent and the stand-in the hook's agent.
    for (program, agent, session) in [
        ("claude", "Claude Code", "cl-1"),
        ("codex", "Codex", "cx-1"),
    ] {
        let script = format!(
            "#!/bin/sh\necho \"{program} $*\" >> '{log}'\necho \"stand-in {program} $*\"\n\
             printf '{{\"session_id\":\"{session}\",\"cwd\":\"%s\"}}' \"$PWD\" | \
             sh -c 'cellix hook --agent \"{agent}\" session-start; true'\n\
             echo 'stand-in {program} hooked'\nexec sleep 60\n",
            log = args.display()
        );
        let path = bin.path().join(program);
        crate::test_program::write_program(&path, script).unwrap();
    }
    let cellix = Path::new(env!("CARGO_BIN_EXE_cellix")).parent().unwrap();
    let path = std::env::join_paths([bin.path(), cellix, Path::new("/usr/bin"), Path::new("/bin")])
        .unwrap();
    let path = std::path::PathBuf::from(path);
    // A cache of the test's own, short enough for a socket's path, to find the hosts in.
    let cache = tempfile::Builder::new()
        .prefix("cxq")
        .tempdir_in("/tmp")
        .unwrap();
    let env = [
        ("HOME", home.path()),
        ("XDG_CACHE_HOME", cache.path()),
        ("TMUX", Path::new("")),
        ("PATH", path.as_path()),
    ];
    let press = |screen: &mut Screen, words: &str| {
        let (x, y) = cell_of(screen, words).unwrap_or_else(|| panic!("no {words}"));
        let x = x + 1;
        screen.send(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
    };
    let open = |screen: &mut Screen, command: &str| {
        screen.send(b"\x1b[112;6u");
        screen.wait_for("Type to search");
        screen.send(command.as_bytes());
        screen.wait_for(&format!("Agent: {command}"));
        std::thread::sleep(Duration::from_millis(200));
        screen.send(b"\r");
    };
    let start = || {
        Screen::start_at(
            dir.path(),
            &["hello.txt"],
            &env,
            (Colour::default(), Answers::default()),
            if split { (172, 48) } else { (100, 30) },
        )
    };
    let mut screen = start();
    screen.wait_for("hello from a file");
    open(&mut screen, "Open Claude Code");
    screen.wait_for("stand-in claude hooked");
    open(&mut screen, "Open Codex");
    screen.wait_for("stand-in codex hooked");
    if split {
        screen.send(b"\x1b[112;6u");
        screen.wait_for("Type to search");
        screen.send(b"Split Side Pane Down");
        screen.wait_for("View: Split Side Pane Down");
        screen.send(b"\r");
        screen.wait_for("stand-in claude hooked");
        screen.wait_for("stand-in codex hooked");
    }
    // Each one's session is left beside its host.
    let left = |kind: &str| -> Vec<std::path::PathBuf> {
        walk(cache.path())
            .into_iter()
            .filter(|p| p.extension().is_some_and(|e| e == kind))
            .collect()
    };
    let deadline = Instant::now() + WAIT;
    while left("agent").len() < 2 {
        assert!(
            Instant::now() < deadline,
            "no sessions left: {:?} {:?}\n{}",
            walk(cache.path()),
            std::fs::read_to_string(&args),
            screen.contents()
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    // Quitting says what each choice does with them, in the dialog's own lines.
    screen.send(b"\x11");
    screen.wait_for("[Stop and Quit]");
    let (column, row) = cell_of(&screen, "Stop what's running?").unwrap();
    let said: Vec<String> = screen
        .contents()
        .lines()
        .skip(usize::from(row) - 1)
        .take(8)
        .map(|line| {
            let words: String = line
                .chars()
                .skip(usize::from(column) - 1)
                .take(52)
                .collect();
            words.trim().to_string()
        })
        .collect();
    let said = said.join(" ");
    for words in [
        "Keep Running lets Claude Code and Codex go on working while Cellix is closed;",
        "Stop and Quit stops them now. Either way they're here next time, with their \
         conversations.",
    ] {
        assert!(said.contains(words), "{words:?} in {said:?}");
    }
    std::thread::sleep(READ);
    press(&mut screen, "[Stop and Quit]");
    screen.wait_exit();
    // Both are kept aside, marked as stopped by quitting.
    let aside: Vec<_> = left("quit")
        .into_iter()
        .filter(|p| p.parent().is_some_and(|d| d.ends_with("stopped")))
        .collect();
    assert_eq!(aside.len(), 2, "{:?}", walk(cache.path()));
    for marker in &aside {
        assert!(marker.with_extension("agent").exists(), "{marker:?}");
        assert!(marker.with_extension("json").exists(), "{marker:?}");
    }

    // Started again in the folder, each tab is back, stopped by quitting, to resume.
    let mut again = start();
    again.wait_for("Stopped when you quit");
    again.wait_for("The conversation is saved");
    again.wait_for("Resume All");
    press(&mut again, "Resume All");
    let deadline = Instant::now() + WAIT;
    let started = |program: &str, wanted: &str| {
        std::fs::read_to_string(&args)
            .unwrap_or_default()
            .lines()
            .any(|line| line.starts_with(&format!("{program} {wanted}")))
    };
    while !(started("claude", "--resume cl-1") && started("codex", "resume cx-1")) {
        assert!(
            Instant::now() < deadline,
            "not resumed on their own sessions: {:?}\n{}",
            std::fs::read_to_string(&args),
            again.contents()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    again.wait_gone("Stopped when you quit");
    if split {
        again.wait_for("stand-in claude hooked");
        again.wait_for("stand-in codex hooked");
        assert_ne!(
            cell_of(&again, "stand-in claude hooked").unwrap().1,
            cell_of(&again, "stand-in codex hooked").unwrap().1
        );
    }
    again.send(b"\x11");
    again.wait_for("Stop and Quit");
    std::thread::sleep(READ);
    press(&mut again, "Stop and Quit");
    again.wait_exit();
}

/// Copilot CLI and Cursor's agent aren't installed here, so stand-ins for them are: each runs
/// the hooks `cellix setup` installed for it, as its own agent's docs say it runs them, with
/// what they say it sends, and prints that it ran. Started from the Agents list as the real
/// one would be, under its session host, what the hooks told Cellix shows in the list, and
/// the session's id is left beside the host for Resume.
#[test]
#[cfg(unix)]
fn stand_ins_for_copilot_and_cursor_report_through_the_hooks_setup_installed() {
    let dir = project();
    let home = tempfile::tempdir().unwrap();
    let bin = home.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    for agent in ["copilot", "cursor"] {
        let setup = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(["setup", agent])
            .env("HOME", home.path())
            .env_remove("COPILOT_HOME")
            .output()
            .unwrap();
        assert!(setup.status.success(), "{setup:?}");
    }
    // Each stand-in finds its hook's command in the file setup wrote, by the event's name, and
    // runs it in a shell with the event's input, as the agent does.
    let stand_in = |name: &str, hooks: &str, key: &str, events: &[(&str, String)]| {
        let mut script = format!(
            "#!/bin/sh\nhooks=\"$HOME/{hooks}\"\n\
             run() {{ cmd=$(sed -n \"/\\\"$1\\\"/,/\\\"{key}\\\"/p\" \"$hooks\" | \
             sed -n 's/.*\"{key}\": \"\\(.*\\)\",$/\\1/p' | head -1 | sed 's/\\\\\"/\"/g'); \
             printf '%s' \"$2\" | sh -c \"$cmd\"; }}\n\
             echo 'stand-in {name} ran'\n"
        );
        for (event, input) in events {
            script.push_str(&format!("run {event} '{input}'\n"));
        }
        // Past this test's patience, or a screen that fails shows one that ended.
        script.push_str("echo 'stand-in hooks ran'\nsleep 300\n");
        let path = bin.join(name);
        crate::test_program::write_program(&path, script).unwrap();
    };
    let root = dir.path().canonicalize().unwrap().display().to_string();
    stand_in(
        "copilot",
        ".copilot/hooks/cellix.json",
        "bash",
        &[
            (
                "SessionStart",
                format!(r#"{{"session_id":"cp-1","cwd":"{root}","source":"startup"}}"#),
            ),
            (
                "UserPromptSubmit",
                format!(r#"{{"session_id":"cp-1","cwd":"{root}","prompt":"Fix it"}}"#),
            ),
            (
                "Notification",
                format!(
                    r#"{{"session_id":"cp-1","cwd":"{root}","notification_type":"permission_prompt","message":"Allow cargo publish?"}}"#
                ),
            ),
        ],
    );
    stand_in(
        "cursor-agent",
        ".cursor/hooks.json",
        "command",
        &[
            (
                "sessionStart",
                format!(
                    r#"{{"session_id":"cu-1","conversation_id":"cu-1","workspace_roots":["{root}"]}}"#
                ),
            ),
            (
                "beforeSubmitPrompt",
                format!(
                    r#"{{"conversation_id":"cu-1","workspace_roots":["{root}"],"prompt":"Fix it"}}"#
                ),
            ),
            (
                "stop",
                format!(
                    r#"{{"conversation_id":"cu-1","workspace_roots":["{root}"],"status":"completed"}}"#
                ),
            ),
        ],
    );
    let cellix = Path::new(env!("CARGO_BIN_EXE_cellix")).parent().unwrap();
    let path = std::env::join_paths([
        bin.as_path(),
        cellix,
        Path::new("/usr/bin"),
        Path::new("/bin"),
    ])
    .unwrap();
    let path = std::path::PathBuf::from(path);
    // A cache of the test's own, short enough for a socket's path, to find the hosts in.
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let env = [
        ("HOME", home.path()),
        ("PATH", path.as_path()),
        ("XDG_CACHE_HOME", cache.path()),
    ];
    // The stand-ins run on after Quit.
    let _stop = StopServer::new(dir.path(), &env);
    let mut screen = Screen::start_with(dir.path(), &[], &env);
    screen.wait_for("other.txt");
    // The Agents list, through the palette, waited for until the palette has gone.
    let list_agents = |screen: &mut Screen| {
        screen.send(b"\x1b[112;6u");
        screen.wait_for("Type to search");
        screen.send(b"List Agents");
        screen.wait_for("Agent: List Agents");
        std::thread::sleep(Duration::from_millis(200));
        screen.send(b"\r");
        screen.wait_gone("Type to search");
    };
    // The list stays in front after each agent's news, as List Agents again would close it.
    // It stands agents by urgency: Copilot CLI asking, with what it asks under it, and Cursor
    // CLI, its turn finished, no longer under Working: idle, or done where the host heard of it
    // only once the list was in front.
    list_agents(&mut screen);
    for (name, says) in [
        ("Copilot CLI", ["Allow cargo publish?"; 2]),
        ("Cursor CLI", ["IDLE 1", "DONE 1"]),
    ] {
        screen.wait_for("ROLES");
        screen.wait_for(name);
        let contents = screen.contents();
        let (row, column) = contents
            .lines()
            .enumerate()
            // Not the welcome page's own "Start ..." row, which offers the same agent.
            .filter(|(_, line)| !line.contains(&format!("Start {name}")))
            .filter_map(|(row, line)| Some((row, line[..line.find(name)?].chars().count())))
            .last()
            .unwrap_or_else(|| panic!("no {name} to start: {contents}"));
        let (x, y) = (column + 2, row + 1);
        screen.send(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
        screen.wait_for("stand-in hooks ran");
        list_agents(&mut screen);
        let deadline = Instant::now() + WAIT;
        while !says.iter().any(|said| screen.contents().contains(said)) {
            let shown = screen.contents();
            assert!(Instant::now() < deadline, "none of {says:?}: {shown}");
            std::thread::sleep(Duration::from_millis(20));
        }
        screen.wait_gone("WORKING");
    }
    // Each one's session is left beside its host, which is what Resume reads.
    let left: Vec<String> = walk(cache.path())
        .into_iter()
        .filter(|p| p.extension().is_some_and(|e| e == "agent"))
        .map(|p| std::fs::read_to_string(p).unwrap())
        .collect();
    for (agent, session) in [("Copilot", "cp-1"), ("Cursor", "cu-1")] {
        let word = format!(r#""agent":"{agent}","session":"{session}""#);
        assert!(left.iter().any(|l| l.contains(&word)), "{word} in {left:?}");
    }
    screen.send(b"\x11");
}

/// A stand-in for Claude Code resuming a conversation (`claude -r <id>`), typed at a Terminal
/// tab's prompt. It loads plugins as Claude Code does, from `--plugin-dir` and the folders
/// `CLAUDE_CODE_PLUGIN_DIRS` names, and has none otherwise. It writes what Claude Code writes
/// of its process (`sessions/<pid>.json`) and the conversation's transcript with its title,
/// then runs each plugin's hook for an event as Claude Code does, the command its
/// `hooks/hooks.json` gives, through `sh -c` with the event on its input: its start, and for
/// each line typed at it, `work` a prompt, `ask` a permission it asks for, `done` its turn's
/// end.
#[cfg(unix)]
const RESUMING_CLAUDE: &str = r#"#!/bin/sh
dirs=
while [ $# -gt 0 ]; do
  case "$1" in
    -r|--resume) id=$2; shift 2 ;;
    --plugin-dir) dirs="$dirs:$2"; shift 2 ;;
    *) shift ;;
  esac
done
dirs="$dirs:$CLAUDE_CODE_PLUGIN_DIRS"
home="$HOME/.claude"
folder=$(printf %s "$PWD" | sed 's/[^A-Za-z0-9]/-/g')
mkdir -p "$home/sessions" "$home/projects/$folder"
printf '{"type":"user","message":{"role":"user","content":"Look at %s"}}\n{"type":"ai-title","aiTitle":"Fix %s","sessionId":"%s"}\n' "$id" "$id" "$id" > "$home/projects/$folder/$id.jsonl"
printf '{"pid":%s,"sessionId":"%s","cwd":"%s","kind":"interactive","entrypoint":"cli","name":"x","nameSource":"derived"}' $$ "$id" "$PWD" > "$home/sessions/$$.json"
hook() {
  input=$(printf '{"session_id":"%s","cwd":"%s","hook_event_name":"%s","source":"resume","prompt":"Go on","notification_type":"permission_prompt","message":"Claude needs your permission to use Bash"}' "$id" "$PWD" "$1")
  ran=0
  saved=$IFS
  IFS=:
  for dir in $dirs; do
    IFS=$saved
    [ -f "$dir/hooks/hooks.json" ] || continue
    cmd=$(sed -n "/\"$1\"/,/\"command\":/p" "$dir/hooks/hooks.json" | sed -n 's/.*"command": "\(.*\)"$/\1/p' | head -1 | sed 's/\\"/"/g')
    [ -n "$cmd" ] || continue
    printf '%s' "$input" | sh -c "$cmd" > /dev/null 2>&1
    ran=$((ran + 1))
  done
  IFS=$saved
  echo "$ran hooks for $1"
}
hook SessionStart
echo "resumed $id"
while IFS= read -r line; do
  case "$line" in
    work) hook UserPromptSubmit; echo "working on $id" ;;
    ask) hook Notification; echo "asking for $id" ;;
    done) hook Stop; echo "done with $id" ;;
  esac
done
"#;

/// Three Terminal tabs, each with an earlier conversation resumed at its prompt, as the user
/// did with seven (`claude -r`), who never installed Cellix's plugin for every session: the
/// real binary, its session hosts, and the hooks of the plugin a Terminal tab gives Claude
/// Code. Each is an agent of its own in the Agents list, under what its own hooks last said
/// (the user, 10 December: "I only see the first agent", "it keeps saying idle although it's
/// working"). `cellix` isn't on the shell's PATH, so the hooks find it by `CELLIX_BIN`.
#[test]
#[cfg(unix)]
fn pty_each_agent_resumed_at_a_terminals_prompt_is_listed_as_its_hooks_say() {
    let dir = project();
    let home = tempfile::tempdir().unwrap();
    let bin = home.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let claude = bin.join("claude");
    crate::test_program::write_program(&claude, RESUMING_CLAUDE).unwrap();
    let path =
        std::env::join_paths([bin.as_path(), Path::new("/usr/bin"), Path::new("/bin")]).unwrap();
    let path = std::path::PathBuf::from(path);
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let claude_home = home.path().join(".claude");
    let data = home.path().join(".local/share");
    let env = [
        ("HOME", home.path()),
        ("PATH", path.as_path()),
        ("XDG_CACHE_HOME", cache.path()),
        ("XDG_DATA_HOME", data.as_path()),
        ("CLAUDE_CONFIG_DIR", claude_home.as_path()),
        ("CLAUDE_CODE_PLUGIN_DIRS", Path::new("")),
        ("CELLIX_BIN", Path::new("")),
        ("CELLIX_AGENT", Path::new("")),
        ("CELLIX_NAME", Path::new("")),
        ("CELLIX_HELD", Path::new("")),
        ("TMUX", Path::new("")),
    ];
    // The agents run on after Quit.
    let _stop = StopServer::new(dir.path(), &env);
    let mut screen = Screen::start_with(dir.path(), &[], &env);
    screen.wait_for("other.txt");
    let palette = |screen: &mut Screen, words: &str, command: &str| {
        screen.send(b"\x1b[112;6u");
        screen.wait_for("Type to search");
        screen.send(words.as_bytes());
        screen.wait_for(command);
        std::thread::sleep(Duration::from_millis(200));
        screen.send(b"\r");
        screen.wait_gone("Type to search");
    };
    for (n, id) in ["alpha", "bravo", "charlie"].iter().enumerate() {
        if n == 0 {
            screen.send(b"\x0a"); // Ctrl+J, a terminal in the side pane
        } else {
            palette(&mut screen, "New Terminal", "Terminal: New Terminal");
        }
        screen.wait_for("$ ");
        screen.send(format!("claude -r {id}\r").as_bytes());
        screen.wait_for(&format!("resumed {id}"));
        // Claude Code found the plugin the Terminal gave it, and ran its hook.
        screen.wait_for("1 hooks for SessionStart");
    }
    // The one in front starts on something.
    screen.send(b"work\r");
    screen.wait_for("working on charlie");
    palette(&mut screen, "List Agents", "Agent: List Agents");
    let listed = |screen: &mut Screen, words: &str| {
        let deadline = Instant::now() + WAIT;
        while !screen.contents().contains(words) {
            assert!(
                Instant::now() < deadline,
                "never {words:?} in the list:\n{}",
                screen.contents()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    listed(&mut screen, "WORKING 1");
    listed(&mut screen, "IDLE 2");
    for id in ["alpha", "bravo", "charlie"] {
        listed(&mut screen, &format!("Fix {id}"));
    }
    screen.send(b"\x11");
}

/// Kiro CLI isn't installed here, so a stand-in for it is: it says it's 3.5.0 when asked, and
/// started, it runs the hooks `cellix setup kiro` wrote, as Kiro CLI's docs say a command hook
/// is run: found by its trigger, in a shell, with the event's JSON on its input and the prompt
/// in `USER_PROMPT`, which the JSON leaves out. Started from the Agents list as `kiro-cli chat`,
/// its tab takes the prompt for its name, it needs you in the list and on the workspace's tile,
/// and its session is left beside its host for Resume. `--remove` takes back the file alone.
#[test]
#[cfg(unix)]
fn a_stand_in_for_kiro_cli_reports_through_the_hooks_setup_installed() {
    let dir = project();
    let home = tempfile::tempdir().unwrap();
    let bin = home.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let root = dir.path().canonicalize().unwrap().display().to_string();
    let session = "f2946a26-3735-4b08-8d05-c928010302d5";
    let event = |name: &str, more: &str| {
        format!(r#"{{"hook_event_name":"{name}","cwd":"{root}","session_id":"{session}"{more}}}"#)
    };
    let asks = r#","tool_name":"execute_bash","tool_input":{"command":"cargo publish"},"permission":{"capability":"shell","command":"cargo publish"}"#;
    let script = format!(
        r##"#!/bin/sh
if [ "$1" = "--version" ]; then echo "kiro-cli 3.5.0"; exit 0; fi
hooks="$HOME/.kiro/hooks/cellix.json"
run() {{
  cmd=$(awk -v t="$1" 'index($0, "\"trigger\": \"" t "\"") {{ found = 1 }}
    found && index($0, "\"command\": \"") {{
      sub(/.*"command": "/, ""); sub(/",?$/, ""); gsub(/\\"/, "\""); print; exit
    }}' "$hooks")
  printf '%s' "$2" | USER_PROMPT="$3" sh -c "$cmd"
}}
# A first row of its own: while it asks, the line saying so stands over the pane's first row.
echo
echo "kiro-cli $*"
run SessionStart '{start}'
run UserPromptSubmit '{prompt}' 'Refund route for unpaid orders'
run PermissionRequest '{asks}'
echo 'stand-in hooks ran'
sleep 60
"##,
        start = event("agentSpawn", ""),
        prompt = event("userPromptSubmit", ""),
        asks = event("PermissionRequest", asks),
    );
    let stand_in = bin.join("kiro-cli");
    crate::test_program::write_program(&stand_in, script).unwrap();
    let cellix = Path::new(env!("CARGO_BIN_EXE_cellix")).parent().unwrap();
    let path = std::env::join_paths([
        bin.as_path(),
        cellix,
        Path::new("/usr/bin"),
        Path::new("/bin"),
    ])
    .unwrap();
    let path = std::path::PathBuf::from(path);
    // The person's own hooks, which setup and remove leave alone.
    let hooks = home.path().join(".kiro/hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    std::fs::write(hooks.join("mine.json"), r#"{"version":"v1","hooks":[]}"#).unwrap();
    let setup = |args: &[&str]| {
        let run = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .arg("setup")
            .args(args)
            .env("HOME", home.path())
            .env("PATH", &path)
            .output()
            .unwrap();
        assert!(run.status.success(), "{run:?}");
        String::from_utf8_lossy(&run.stdout).to_string()
    };
    let said = setup(&["kiro"]);
    assert!(said.starts_with("Installed."), "{said}");
    let written = std::fs::read_to_string(hooks.join("cellix.json")).unwrap();
    assert!(written.contains("PermissionRequest"), "3.5.0 has it");

    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let env = [
        ("HOME", home.path()),
        ("PATH", path.as_path()),
        ("XDG_CACHE_HOME", cache.path()),
    ];
    let mut screen = Screen::start_with(dir.path(), &[], &env);
    screen.wait_for("other.txt");
    let list_agents = |screen: &mut Screen| {
        screen.send(b"\x1b[112;6u");
        screen.wait_for("Type to search");
        screen.send(b"List Agents");
        screen.wait_for("Agent: List Agents");
        std::thread::sleep(Duration::from_millis(200));
        screen.send(b"\r");
        screen.wait_gone("Type to search");
    };
    // Installed, it's under START; started, it runs its chat and the hooks.
    list_agents(&mut screen);
    // The list's own ROLES, not the welcome page's "Start Kiro CLI" row, which shows sooner.
    screen.wait_for("ROLES");
    screen.wait_for("Kiro CLI");
    let contents = screen.contents();
    let (row, column) = contents
        .lines()
        .enumerate()
        // Not the welcome page's own "Start Kiro CLI" row, which offers the same agent.
        .filter(|(_, line)| !line.contains("Start Kiro CLI"))
        .filter_map(|(row, line)| Some((row, line[..line.find("Kiro CLI")?].chars().count())))
        .last()
        .unwrap_or_else(|| panic!("no Kiro CLI to start: {contents}"));
    let (x, y) = (column + 2, row + 1);
    screen.send(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
    screen.wait_for("kiro-cli chat");
    screen.wait_for("stand-in hooks ran");
    // Its tab is named by the prompt, from `USER_PROMPT`, cut short in a pane this narrow.
    screen.wait_for("K Refund rou");
    // The list says it needs you, and what it asks; so does the workspace's tile at the foot.
    list_agents(&mut screen);
    screen.wait_for("NEEDS YOU");
    screen.wait_for("Kiro asks to run");
    let contents = screen.contents();
    let foot = contents.lines().rfind(|l| !l.trim().is_empty()).unwrap();
    assert!(foot.contains("needs you"), "the tile: {foot}\n{contents}");
    // Its session is left beside its host, which is what Resume reads.
    let left: Vec<String> = walk(cache.path())
        .into_iter()
        .filter(|p| p.extension().is_some_and(|e| e == "agent"))
        .map(|p| std::fs::read_to_string(p).unwrap())
        .collect();
    let word = format!(r#""agent":"Kiro","session":"{session}""#);
    assert!(left.iter().any(|l| l.contains(&word)), "{word} in {left:?}");
    screen.send(b"\x11");

    // Remove takes back the file setup wrote, and nothing else.
    assert_eq!(setup(&["kiro", "--remove"]).trim(), "Removed.");
    assert!(!hooks.join("cellix.json").exists());
    assert!(hooks.join("mine.json").exists());
}

/// A stand-in agent for `cellix agent`: it says it's up and answers each line it's given, and
/// told `ask` it says through Cellix's real hook, as Codex's would, that it's asking the person
/// leave to run something. It runs the hook through a shell, as agents do.
#[cfg(unix)]
const FAKE_AGENT: &str = r#"#!/bin/sh
printf 'fake agent up\n'
while IFS= read -r line; do
  printf 'got: %s\n' "$line"
  if [ "$line" = ask ]; then
    sh -c 'printf "{\"session_id\":\"f1\",\"cwd\":\"%s\",\"notification_type\":\"permission_prompt\",\"message\":\"Allow Bash?\"}" "$PWD" | cellix hook --agent Codex notify'
    printf 'asked\n'
  fi
done
"#;

/// `cellix agent` with the real binary on both ends: it finds the Cellix that has the folder
/// open, the person says yes in a card first, what's sent and read crosses the socket, and a
/// program's real hook saying it's asking keeps a message from answering for the person.
#[test]
#[cfg(unix)]
fn pty_agents_start_and_message_each_other_through_the_socket() {
    use std::process::{Command, Stdio};
    let dir = project();
    let root = dir.path().canonicalize().unwrap();
    let fake = root.join("fake-agent");
    crate::test_program::write_program(&fake, FAKE_AGENT).unwrap();
    // Short, since a socket's path has to fit in about a hundred bytes.
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let agent = |args: &[&str], folder: &Path| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cellix"));
        command
            .arg("agent")
            .args(args)
            .current_dir(folder)
            .env("XDG_CACHE_HOME", cache.path())
            .stdin(Stdio::null());
        // Run as an agent outside Cellix would be: no terminal, no session of its own.
        for name in ["CELLIX_NAME", "CELLIX_HELD", "CLAUDECODE", "GEMINI_CLI"] {
            command.env_remove(name);
        }
        command.output().unwrap()
    };
    let text = |out: &std::process::Output| {
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        said + &String::from_utf8_lossy(&out.stderr)
    };

    // With no Cellix here, it says so and what to do.
    let nobody = agent(&["ls"], &root);
    assert_eq!(nobody.status.code(), Some(1));
    assert!(
        text(&nobody).contains("no Cellix has this folder open"),
        "{}",
        text(&nobody)
    );

    let mut screen = Screen::start_with(&root, &[], &[("XDG_CACHE_HOME", cache.path())]);
    screen.wait_for("hello.txt");
    let fake_path = fake.display().to_string();
    let args = [
        "run",
        "--name",
        "helper",
        "--task",
        "hi",
        fake_path.as_str(),
    ];
    let started = std::thread::scope(|scope| {
        let starting = scope.spawn(|| agent(&args, &root));
        // Asked first, in a card.
        screen.wait_for("An agent wants to start fake-agent");
        // Allow is the last of the card's buttons, after Always Allow Here.
        screen.wait_for("Always Allow Here");
        // A card takes no press in its first 300 ms (0.39.2).
        std::thread::sleep(READ);
        let contents = screen.contents();
        let row = contents
            .lines()
            .position(|l| l.contains("Always Allow Here"))
            .unwrap();
        let line = contents.lines().nth(row).unwrap();
        let column = line[..line.rfind("Allow").unwrap()].chars().count() + 1;
        let (row, column) = (row + 1, column + 1);
        screen.send(format!("\x1b[<0;{column};{row}M\x1b[<0;{column};{row}m").as_bytes());
        screen.wait_gone("wants to start");
        starting.join().unwrap()
    });
    assert_eq!(started.status.code(), Some(0), "{}", text(&started));
    let json: serde_json::Value = serde_json::from_slice(&started.stdout).unwrap();
    assert_eq!(json["name"], "helper");
    assert_eq!(json["task_sent"], true);

    // What it was given reached it, and what it said comes back.
    let deadline = Instant::now() + WAIT;
    loop {
        let read = agent(&["read", "helper"], &root);
        if text(&read).contains("got: hi") {
            break;
        }
        assert!(Instant::now() < deadline, "never read: {}", text(&read));
        std::thread::sleep(Duration::from_millis(100));
    }
    let listed = agent(&["ls"], &root);
    let list: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(list[0]["name"], "helper", "{list}");

    // Told to ask, it reports through the real hook that it's asking the person, and then a
    // message to it is refused with nothing typed.
    let sent = agent(&["send", "helper", "ask"], &root);
    assert_eq!(sent.status.code(), Some(0), "{}", text(&sent));
    let deadline = Instant::now() + WAIT;
    loop {
        let listed = agent(&["ls"], &root);
        if text(&listed).contains("\"asking\"") {
            break;
        }
        assert!(Instant::now() < deadline, "never asking: {}", text(&listed));
        std::thread::sleep(Duration::from_millis(100));
    }
    // Held while it asks, and refused once the send's own deadline passes.
    let refused = agent(
        &["send", "helper", "rm everything", "--timeout", "3"],
        &root,
    );
    assert_eq!(refused.status.code(), Some(4), "{}", text(&refused));
    assert!(text(&refused).contains("Allow Bash?"), "{}", text(&refused));
    let read = agent(&["read", "helper"], &root);
    assert!(!text(&read).contains("rm everything"), "{}", text(&read));

    let stopped = agent(&["stop", "helper"], &root);
    assert_eq!(stopped.status.code(), Some(0), "{}", text(&stopped));
    drop(screen);
    let _ = Command::new("pkill")
        .args(["-f", &cache.path().display().to_string()])
        .status();
}

/// `cellix agent` run from a linked worktree of the project Cellix has open reaches that
/// Cellix, as from the project's own folder. It said no Cellix had the folder open: it looked
/// for a socket at the worktree, which no Cellix serves (to-do #124).
#[test]
#[cfg(unix)]
fn pty_agent_commands_reach_the_cellix_from_a_linked_worktree() {
    use std::process::{Command, Stdio};
    let dir = project();
    let root = dir.path().canonicalize().unwrap();
    let git = |args: &[&str]| {
        let done = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(done.status.success(), "{args:?}: {done:?}");
    };
    git(&["init", "-q"]);
    git(&["add", "-A"]);
    git(&["commit", "-qm", "Start"]);
    git(&["worktree", "add", "-q", ".claude/worktrees/x", "-b", "x"]);
    let worktree = root.join(".claude/worktrees/x");
    // Short, since a socket's path has to fit in about a hundred bytes.
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let agent = |args: &[&str], folder: &Path| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cellix"));
        command
            .arg("agent")
            .args(args)
            .current_dir(folder)
            .env("XDG_CACHE_HOME", cache.path())
            .stdin(Stdio::null());
        for name in [
            "CELLIX_NAME",
            "CELLIX_HELD",
            "CELLIX_WORKSPACE",
            "CLAUDECODE",
            "GEMINI_CLI",
        ] {
            command.env_remove(name);
        }
        command.output().unwrap()
    };
    let text = |out: &std::process::Output| {
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        said + &String::from_utf8_lossy(&out.stderr)
    };
    let mut screen = Screen::start_with(&root, &[], &[("XDG_CACHE_HOME", cache.path())]);
    screen.wait_for("hello.txt");
    let listed = agent(&["ls"], &worktree);
    assert_eq!(listed.status.code(), Some(0), "{}", text(&listed));
    let list: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert!(list.is_array(), "{list}");
    // A message for nobody is refused by the Cellix it reached, for the agent it names.
    let sent = agent(&["send", "nobody", "hi"], &worktree);
    assert!(
        !text(&sent).contains("no Cellix has this folder open"),
        "{}",
        text(&sent)
    );
    assert_eq!(
        sent.status.code(),
        Some(3),
        "no such agent: {}",
        text(&sent)
    );
    drop(screen);
    let _ = Command::new("pkill")
        .args(["-f", &cache.path().display().to_string()])
        .status();
}

/// A stand-in helper that answers its lead through Cellix: told `relay X`, it sends the lead
/// `pong X` with `cellix agent send`, as an agent reporting back does.
#[cfg(unix)]
const FAKE_RELAY: &str = r#"#!/bin/sh
printf 'relay up\n'
while IFS= read -r line; do
  printf 'got: %s\n' "$line"
  case "$line" in
    relay\ *) cellix agent send lead "pong ${line#relay }" && printf 'sent pong\n' ;;
  esac
done
"#;

/// Two agents keep talking to each other after the Cellix the person looked at hangs up, as
/// when an SSH connection drops: their calls go to the folder's broker, which types messages
/// into each through its host with no window attached. The next Cellix on the folder finds
/// both still running, with what they said. Before the broker, every `cellix agent` call
/// failed once the window had gone, and the conversation stopped.
#[test]
#[cfg(unix)]
fn agents_keep_talking_after_the_cellix_hangs_up() {
    use std::process::{Command, Stdio};
    let dir = project();
    let root = dir.path().canonicalize().unwrap();
    for (name, script) in [("fake-agent", FAKE_AGENT), ("fake-relay", FAKE_RELAY)] {
        let path = root.join(name);
        crate::test_program::write_program(&path, script).unwrap();
    }
    // Short, since a socket's path has to fit in about a hundred bytes.
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let agent = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cellix"));
        command
            .arg("agent")
            .args(args)
            .current_dir(&root)
            .env("XDG_CACHE_HOME", cache.path())
            .stdin(Stdio::null());
        for name in ["CELLIX_NAME", "CELLIX_HELD", "CLAUDECODE", "GEMINI_CLI"] {
            command.env_remove(name);
        }
        command.output().unwrap()
    };
    let text = |out: &std::process::Output| {
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        said + &String::from_utf8_lossy(&out.stderr)
    };
    let reads = |name: &str, want: &str| {
        let deadline = Instant::now() + WAIT;
        loop {
            let read = agent(&["read", name]);
            if text(&read).contains(want) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{name} never said {want:?}: {}",
                text(&read)
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    };

    let env = [("XDG_CACHE_HOME", cache.path())];
    let mut screen = Screen::start_with(&root, &[], &env);
    screen.wait_for("hello.txt");
    // The person lets agents here start others without asking, once.
    let lead_path = root.join("fake-agent").display().to_string();
    let started = std::thread::scope(|scope| {
        let starting = scope.spawn(|| agent(&["run", "--name", "lead", lead_path.as_str()]));
        screen.wait_for("Always Allow Here");
        // A card takes no press in its first 300 ms (0.39.2).
        std::thread::sleep(READ);
        let contents = screen.contents();
        let row = contents
            .lines()
            .position(|l| l.contains("Always Allow Here"))
            .unwrap();
        let line = contents.lines().nth(row).unwrap();
        let column = line[..line.find("Always Allow Here").unwrap()]
            .chars()
            .count()
            + 2;
        let (row, column) = (row + 1, column + 1);
        screen.send(format!("\x1b[<0;{column};{row}M\x1b[<0;{column};{row}m").as_bytes());
        screen.wait_gone("wants to start");
        starting.join().unwrap()
    });
    assert_eq!(started.status.code(), Some(0), "{}", text(&started));
    let relay_path = root.join("fake-relay").display().to_string();
    let started = agent(&["run", "--name", "helper", relay_path.as_str()]);
    assert_eq!(started.status.code(), Some(0), "{}", text(&started));
    reads("helper", "relay up");

    // The connection drops: the window hangs up and goes.
    screen.signal(libc::SIGHUP);
    screen.wait_exit();
    drop(screen);

    // With no window, the helper is told to report back, and it does: its own `cellix agent
    // send` reaches the lead through the broker.
    let sent = agent(&["send", "helper", "relay ping1"]);
    assert_eq!(sent.status.code(), Some(0), "{}", text(&sent));
    reads("helper", "sent pong");
    reads("lead", "got: pong ping1");
    let listed = agent(&["ls"]);
    let list: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    let names: Vec<&str> = (list.as_array().unwrap().iter())
        .filter_map(|m| m["name"].as_str())
        .collect();
    assert!(
        names.contains(&"lead") && names.contains(&"helper"),
        "{list}"
    );

    // The next Cellix on the folder finds both still running, and the conversation goes on.
    let mut next = Screen::start_with(&root, &[], &env);
    next.wait_for("kept running while you were away");
    let sent = agent(&["send", "helper", "relay ping2"]);
    assert_eq!(sent.status.code(), Some(0), "{}", text(&sent));
    reads("lead", "got: pong ping2");

    for name in ["helper", "lead"] {
        let stopped = agent(&["stop", name]);
        assert_eq!(stopped.status.code(), Some(0), "{}", text(&stopped));
    }
    drop(next);
    let _ = Command::new("pkill")
        .args(["-f", &cache.path().display().to_string()])
        .status();
}

/// An agent that starts others when told: `start NAME PROGRAM` as itself, and `start-own NAME
/// PROGRAM` with its name put aside, as `env -u CELLIX_NAME` does.
const FAKE_STARTER: &str = r#"#!/bin/sh
printf 'starter up\n'
while IFS= read -r line; do
  printf 'got: %s\n' "$line"
  case "$line" in
    start-own\ *) set -- ${line#start-own }; env -u CELLIX_NAME cellix agent run --name "$1" "$2" >/dev/null && printf 'started %s\n' "$1" ;;
    start\ *) set -- ${line#start }; cellix agent run --name "$1" "$2" >/dev/null && printf 'started %s\n' "$1" ;;
  esac
done
"#;

/// An agent that puts its name aside to start one, `env -u CELLIX_NAME cellix agent run …`,
/// starts it for the person: no parent, so a tab of its own. Its call was still found to come
/// from its session by where that's held, and it was recorded as the parent all the same (to-do
/// #128). One it starts as itself is its helper, as before.
#[test]
#[cfg(unix)]
fn pty_an_agent_that_puts_its_name_aside_starts_one_of_the_persons() {
    use std::process::{Command, Stdio};
    let dir = project();
    let root = dir.path().canonicalize().unwrap();
    for (name, script) in [("fake-agent", FAKE_AGENT), ("fake-starter", FAKE_STARTER)] {
        let path = root.join(name);
        crate::test_program::write_program(&path, script).unwrap();
    }
    // Short, since a socket's path has to fit in about a hundred bytes.
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let agent = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cellix"));
        command
            .arg("agent")
            .args(args)
            .current_dir(&root)
            .env("XDG_CACHE_HOME", cache.path())
            .stdin(Stdio::null());
        for name in ["CELLIX_NAME", "CELLIX_HELD", "CLAUDECODE", "GEMINI_CLI"] {
            command.env_remove(name);
        }
        command.output().unwrap()
    };
    let text = |out: &std::process::Output| {
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        said + &String::from_utf8_lossy(&out.stderr)
    };
    let reads = |name: &str, want: &str| {
        let deadline = Instant::now() + WAIT;
        loop {
            let read = agent(&["read", name]);
            if text(&read).contains(want) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{name} never said {want:?}: {}",
                text(&read)
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    let env = [("XDG_CACHE_HOME", cache.path())];
    let mut screen = Screen::start_with(&root, &[], &env);
    screen.wait_for("hello.txt");
    // The person lets agents here start others without asking, once.
    let starter = root.join("fake-starter").display().to_string();
    let started = std::thread::scope(|scope| {
        let starting = scope.spawn(|| agent(&["run", "--name", "lead", starter.as_str()]));
        screen.wait_for("Always Allow Here");
        // A card takes no press in its first 300 ms (0.39.2).
        std::thread::sleep(READ);
        let contents = screen.contents();
        let row = contents
            .lines()
            .position(|l| l.contains("Always Allow Here"))
            .unwrap();
        let line = contents.lines().nth(row).unwrap();
        let column = line[..line.find("Always Allow Here").unwrap()]
            .chars()
            .count()
            + 2;
        let (row, column) = (row + 1, column + 1);
        screen.send(format!("\x1b[<0;{column};{row}M\x1b[<0;{column};{row}m").as_bytes());
        screen.wait_gone("wants to start");
        starting.join().unwrap()
    });
    assert_eq!(started.status.code(), Some(0), "{}", text(&started));
    reads("lead", "starter up");
    let fake = root.join("fake-agent").display().to_string();
    for (line, name) in [("start", "kid"), ("start-own", "own")] {
        let sent = agent(&["send", "lead", &format!("{line} {name} {fake}")]);
        assert_eq!(sent.status.code(), Some(0), "{}", text(&sent));
        reads("lead", &format!("started {name}"));
    }
    let listed = agent(&["ls"]);
    let list: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    let parent = |name: &str| {
        let member = list.as_array().unwrap().iter().find(|m| m["name"] == name);
        member.unwrap_or_else(|| panic!("no {name}: {list}"))["parent"].clone()
    };
    assert_eq!(parent("kid"), "lead", "{list}");
    assert!(parent("own").is_null(), "{list}");
    for name in ["kid", "own", "lead"] {
        let _ = agent(&["stop", name]);
    }
    drop(screen);
    let _ = Command::new("pkill")
        .args(["-f", &cache.path().display().to_string()])
        .status();
}

/// What `harness/live/term.py`, a headless terminal that takes Kitty graphics as Ghostty does,
/// printed while it ran the real binary on `hello.txt` in `dir` through `steps`, each a JSON
/// list. Nothing in the environment says there's a connection, a multiplexer or Claude Code
/// between, as for a person's Ghostty, whatever runs the tests; `env` comes on top.
#[cfg(unix)]
fn headless(dir: &Path, steps: &[String], env: &[(&str, &Path)]) -> String {
    let scratch = tempfile::tempdir().unwrap();
    let script = scratch.path().join("script.json");
    std::fs::write(&script, format!("[{}]", steps.join(", "))).unwrap();
    let term = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../harness/live/term.py");
    let mut command = std::process::Command::new("python3");
    command
        .arg("-I")
        .arg(term)
        .arg(&script)
        .arg(env!("CARGO_BIN_EXE_cellix"))
        .arg("hello.txt")
        .current_dir(dir);
    for name in [
        "SSH_CONNECTION",
        "SSH_CLIENT",
        "SSH_TTY",
        "TMUX",
        "STY",
        "ZELLIJ",
        "CLAUDECODE",
        "CELLIX_MOD",
        "CELLIX_TILE_FILES",
        "CELLIX_TIER",
    ] {
        command.env_remove(name);
    }
    command
        .env("CELLIX_MACHINE", "dev-box")
        .env("SHELL", "/bin/sh")
        // The caret held still, as the tour holds it: pictures of one screen compared are
        // the same only if both caught the caret in the same half of its blink.
        .env("CELLIX_CURSOR_BLINK", "0")
        .env("TERM_SIZE", "100x26")
        .env("TERM_ROW", "56")
        .env("TERM_COLUMN", "19")
        .env("HOME", scratch.path())
        .env("XDG_CACHE_HOME", scratch.path())
        .env("CELLIX_ROW_FIT", "0");
    // Where each input and frame went, hop by hop, said when the script fails: a key a busy
    // machine seemed to ignore had to be hunted by force before 0.39.0.
    let trace = scratch.path().join("input-trace.log");
    command.env("CELLIX_INPUT_TRACE", &trace);
    for (name, value) in env {
        command.env(name, value);
    }
    let output = command
        .output()
        .expect("python3 runs the headless terminal");
    let printed = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "{printed}{}{}",
        String::from_utf8_lossy(&output.stderr),
        trace_end(&trace)
    );
    printed
}

/// The end of a run's input trace, for its failure.
#[cfg(unix)]
fn trace_end(trace: &Path) -> String {
    const LINES: usize = 200;
    let Ok(text) = std::fs::read_to_string(trace) else {
        return String::new();
    };
    let lines: Vec<&str> = text.lines().collect();
    let from = lines.len().saturating_sub(LINES);
    format!(
        "\nthe input trace's last {} of {} lines:\n{}",
        lines.len() - from,
        lines.len(),
        lines[from..].join("\n")
    )
}

/// A headless script that fails says where its input went, hop by hop: the step that sent
/// the key, the window reading it and taking it, so a key a busy machine seemed to ignore
/// says where it stopped.
#[test]
#[cfg(unix)]
fn a_failing_headless_script_shows_where_its_input_went() {
    let project = project();
    let steps = [
        r#"["until","hello from a file"]"#.to_owned(),
        r#"["keys","\\e"]"#.to_owned(),
        r#"["until","words this screen never shows",2]"#.to_owned(),
    ];
    // The screen as text, for its "until" steps to read.
    let scratch = tempfile::tempdir().unwrap();
    let text = scratch.path().join("screen.txt");
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        headless(
            project.path(),
            &steps,
            &[("CELLIX_SCREEN_TEXT", text.as_path())],
        );
    }))
    .expect_err("the script fails");
    let said = failed.downcast_ref::<String>().cloned().unwrap_or_default();
    for hop in [
        "terminal step [\"keys\", \"\\\\e\"]",
        "window read key Esc Press",
        "window takes key Esc Press",
    ] {
        assert!(said.contains(hop), "no {hop:?} in: {said}");
    }
}

/// A shell Cellix starts doesn't see the trace's variable, so a Cellix run in it doesn't write
/// into the same trace; the server Cellix starts still traces into it.
#[test]
#[cfg(unix)]
fn a_shell_cellix_starts_never_writes_into_its_trace() {
    let project = project();
    let scratch = tempfile::tempdir().unwrap();
    let text = scratch.path().join("screen.txt");
    let trace = scratch.path().join("trace.log");
    let steps = [
        r#"["until","hello from a file"]"#.to_owned(),
        r#"["keys","\\eOP"]"#.to_owned(),
        r#"["until","Type to search"]"#.to_owned(),
        r#"["keys","New Terminal"]"#.to_owned(),
        r#"["until","New Terminal"]"#.to_owned(),
        r#"["keys","\r"]"#.to_owned(),
        r#"["gone","New Terminal"]"#.to_owned(),
        r#"["keys","echo \"seen:${CELLIX_INPUT_TRACE:-none}:\" > seen.txt\r"]"#.to_owned(),
        r#"["until-file","seen.txt","seen:"]"#.to_owned(),
        // Its shell ended before the script is, and its tab with it: a server keeps a shell
        // that still runs, with its session host, after its window goes.
        r#"["keys","exit\r"]"#.to_owned(),
        r#"["gone","> seen.txt"]"#.to_owned(),
    ];
    headless(
        project.path(),
        &steps,
        &[
            ("CELLIX_SCREEN_TEXT", text.as_path()),
            ("CELLIX_INPUT_TRACE", trace.as_path()),
        ],
    );
    let seen = std::fs::read_to_string(project.path().join("seen.txt")).unwrap();
    assert_eq!(seen.trim(), "seen:none:", "the shell saw the trace's file");
    let traced = std::fs::read_to_string(&trace).unwrap();
    assert!(
        // A window drawn from the workspace's state sends acts, one drawn from frames keys.
        traced.contains(" server takes key") || traced.contains(" server takes act"),
        "the server traced nothing: {traced}"
    );
}

/// What a `["bytes", label]` step said: (bytes written, files taken, the files' bytes).
#[cfg(unix)]
fn counted(printed: &str, label: &str) -> (usize, usize, usize) {
    let line = printed
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{label}: ")))
        .unwrap_or_else(|| panic!("no {label:?} in {printed}"));
    let numbers: Vec<usize> = line
        .split(' ')
        .filter_map(|word| word.parse().ok())
        .collect();
    (numbers[0], numbers[1], numbers[2])
}

/// In Ghostty on this machine, tiles are temporary files the terminal reads and deletes, so a
/// frame of new tiles writes their names rather than their pixels. The headless terminal takes
/// them as Ghostty does: the first paint and a resize look exactly as they do inline, for a
/// fraction of the bytes, and nothing is left in the temp folder once Cellix has gone.
#[test]
#[cfg(unix)]
fn tiles_go_as_files_to_ghostty_here_and_look_the_same_for_fewer_bytes() {
    use std::os::unix::fs::PermissionsExt;
    let dir = project();
    let temp = tempfile::Builder::new()
        .prefix("cxf")
        .tempdir_in("/tmp")
        .unwrap();
    // The user's own temp folder, as macOS gives each user one: private.
    let own = temp.path().join("tmp");
    std::fs::create_dir(&own).unwrap();
    std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut seen = Vec::new();
    for (run, switch) in [("files", None), ("inline", Some("0"))] {
        let shot = |name: &str| temp.path().join(format!("{run}-{name}.png"));
        let steps = [
            r#"["until", "hello from a file"]"#.to_string(),
            format!(r#"["shot", {:?}]"#, shot("first")),
            r#"["bytes", "first paint"]"#.to_string(),
            r#"["resize", 80, 22]"#.to_string(),
            r#"["until", "hello from a file"]"#.to_string(),
            format!(r#"["shot", {:?}]"#, shot("resized")),
            r#"["bytes", "resize"]"#.to_string(),
        ];
        let cache = temp.path().join(format!("{run}-cache"));
        let text = temp.path().join(format!("{run}-screen.txt"));
        let mut env = vec![
            ("TMPDIR", own.as_path()),
            ("XDG_CACHE_HOME", cache.as_path()),
            ("CELLIX_SCREEN_TEXT", text.as_path()),
        ];
        if let Some(switch) = switch {
            env.push(("CELLIX_TILE_FILES", Path::new(switch)));
        }
        let printed = headless(dir.path(), &steps, &env);
        let pictures = [
            std::fs::read(shot("first")).unwrap(),
            std::fs::read(shot("resized")).unwrap(),
        ];
        seen.push((
            counted(&printed, "first paint"),
            counted(&printed, "resize"),
            pictures,
        ));
    }
    let (filed, inline) = (&seen[0], &seen[1]);
    eprintln!(
        "first paint: {} bytes written with files ({} files of {} bytes), {} inline; \
         resize: {} with files ({} files of {} bytes), {} inline",
        filed.0.0, filed.0.1, filed.0.2, inline.0.0, filed.1.0, filed.1.1, filed.1.2, inline.1.0
    );
    assert!(filed.0.1 > 0 && filed.1.1 > 0, "tiles went as files");
    assert_eq!(
        (inline.0.1, inline.1.1),
        (0, 0),
        "and not with the switch off"
    );
    assert!(filed.0.0 * 3 < inline.0.0, "first paint");
    assert!(filed.1.0 * 3 < inline.1.0, "resize");
    assert!(filed.2 == inline.2, "the same pictures either way");
    // The terminal took every file, and Cellix cleared its own folder as it ended: what's
    // left is the user's folder, empty.
    let ours: Vec<_> = std::fs::read_dir(&own)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.to_string_lossy().contains("cellix-tiles-"))
        .collect();
    assert_eq!(ours.len(), 1, "{ours:?}");
    let left: Vec<_> = std::fs::read_dir(&ours[0]).unwrap().collect();
    assert!(left.is_empty(), "left in {:?}: {left:?}", ours[0]);
}

/// The caret blinks on the pixel tiers for a placement each half second and no wake of its
/// own: the tick keeps the blink's time, so a window with a caret in front wakes twice a
/// second, as one with none does, and once the row's two looks are in the terminal a blink
/// sends no picture. Behind another window it stays shown, and Cellix sends nothing at all.
/// The real binary in the headless terminal the tour uses, which takes pictures as Ghostty
/// does, counted by its own profile (`CELLIX_PROF`) a second at a time.
#[test]
#[cfg(unix)]
fn a_blinking_caret_costs_a_placement_and_no_wake_of_its_own() {
    let dir = project();
    let scratch = tempfile::tempdir().unwrap();
    let prof = scratch.path().join("prof.log");
    let cache = scratch.path().join("cache");
    let text = scratch.path().join("screen.txt");
    // How many lines the profile has, at each of four moments.
    let mark = |n: usize| scratch.path().join(format!("mark{n}"));
    let at = |n: usize| {
        let command = format!("wc -l < {:?} > {:?}", prof, mark(n));
        format!(r#"["run", {command:?}]"#)
    };
    let steps = [
        r#"["until", "hello from a file"]"#.to_string(),
        r#"["wait", 3]"#.to_string(),
        at(1),
        r#"["bytes", "settled"]"#.to_string(),
        // Long enough for three whole lines of the profile, which comes every second or
        // second and a half: five seconds held two on CI's Linux.
        r#"["wait", 8]"#.to_string(),
        r#"["bytes", "in front"]"#.to_string(),
        at(2),
        // The terminal says the window went behind another.
        r#"["keys", "\\e[O"]"#.to_string(),
        r#"["wait", 1.5]"#.to_string(),
        at(3),
        r#"["bytes", "left"]"#.to_string(),
        r#"["wait", 8]"#.to_string(),
        r#"["bytes", "behind"]"#.to_string(),
        at(4),
    ];
    let env = [
        ("HOME", scratch.path()),
        ("XDG_CONFIG_HOME", scratch.path()),
        ("CELLIX_CURSOR_BLINK", Path::new("1")),
        ("CELLIX_PROF", prof.as_path()),
        ("XDG_CACHE_HOME", cache.as_path()),
        ("CELLIX_SCREEN_TEXT", text.as_path()),
    ];
    let printed = headless(dir.path(), &steps, &env);
    let lines: Vec<String> = std::fs::read_to_string(&prof)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    let marked = |n: usize| -> usize {
        let said = std::fs::read_to_string(mark(n)).unwrap();
        said.trim().parse().unwrap()
    };
    let field = |line: &str, key: &str| -> u64 {
        let word = line
            .split(' ')
            .find_map(|w| w.strip_prefix(&format!("{key}=")));
        word.and_then(|w| w.parse().ok()).unwrap_or(u64::MAX)
    };
    // Whole lines only, from the one after a mark to the mark after it.
    let span = |from: usize, to: usize| &lines[marked(from) + 1..marked(to)];
    let sum = |lines: &[String], key: &str| lines.iter().map(|l| field(l, key)).sum::<u64>();
    let rate = |lines: &[String]| sum(lines, "wakes") as f64 * 1000.0 / sum(lines, "ms") as f64;
    let front = span(1, 2);
    let behind = span(3, 4);
    assert!(front.len() >= 3 && behind.len() >= 3, "{lines:#?}");
    // In front: a present each half, a placement's few dozen bytes, and no picture.
    let (bytes, files, _) = counted(&printed, "in front");
    eprintln!(
        "in front: {:.2} wakes a second, {} presents sent, {bytes} bytes in eight seconds; \
         behind: {:.2} wakes a second, {} bytes",
        rate(front),
        sum(front, "sent"),
        rate(behind),
        sum(behind, "bytes")
    );
    assert!(
        sum(front, "sent") >= 2 * front.len() as u64 - 1,
        "{front:#?}"
    );
    assert_eq!(sum(front, "tiles"), 0, "no tile: {front:#?}");
    assert_eq!(files, 0, "{printed}");
    assert!(
        bytes > 0 && bytes < 8 * 2 * 200,
        "{bytes} bytes in eight seconds"
    );
    assert!(
        rate(front) <= 2.05,
        "{:.2} wakes a second: {front:#?}",
        rate(front)
    );
    // Behind: nothing sent, and the tick's wakes alone.
    assert_eq!(counted(&printed, "behind").0, 0, "{printed}");
    assert_eq!(sum(behind, "bytes"), 0, "{behind:#?}");
    assert!(
        rate(behind) <= 2.01,
        "{:.2} wakes a second: {behind:#?}",
        rate(behind)
    );
}

/// `cellix reply <id> --done "…"`, as an agent runs it, with the real binary on both ends: the
/// running Cellix keeps the comment marked addressed by that agent, still open for the
/// reviewer to settle.
#[test]
#[cfg(unix)]
fn pty_an_agent_says_it_addressed_a_comment() {
    use std::process::{Command, Stdio};
    let dir = project();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join(".cellix")).unwrap();
    let thread =
        r#"[{"id":1,"file":"hello.txt","line":1,"quote":"hello","text":"Say goodbye too."}]"#;
    std::fs::write(root.join(".cellix/threads.json"), thread).unwrap();
    // Short, since a socket's path has to fit in about a hundred bytes.
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let mut screen = Screen::start_with(&root, &[], &[("XDG_CACHE_HOME", cache.path())]);
    screen.wait_for("hello.txt");
    let reply = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_cellix"))
            .arg("reply")
            .args(args)
            .current_dir(&root)
            .env("XDG_CACHE_HOME", cache.path())
            .env("CELLIX_AGENT", "Codex")
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    // A comment that isn't there says which Cellix was asked and what is open in it, so
    // the agent answers the right one rather than guessing.
    let missing = reply(&["#7", "a", "guess"]);
    let said = String::from_utf8_lossy(&missing.stderr).into_owned();
    assert!(!missing.status.success(), "{said}");
    assert!(said.contains("no comment #7"), "{said}");
    assert!(said.contains("open ones are #1"), "{said}");
    // The number as Cellix shows it, with its #, is the comment's number.
    let done = reply(&["#1", "--done", "added", "a", "goodbye"]);
    let said = String::from_utf8_lossy(&done.stderr).into_owned();
    assert!(done.status.success(), "{said}");
    let deadline = Instant::now() + WAIT;
    loop {
        let kept = std::fs::read_to_string(root.join(".cellix/threads.json")).unwrap_or_default();
        if kept.contains("Addressed: added a goodbye") {
            assert!(kept.contains("\"author\": \"Codex\""), "{kept}");
            assert!(kept.contains("\"resolved\": false"), "{kept}");
            break;
        }
        assert!(Instant::now() < deadline, "never kept: {kept}");
        std::thread::sleep(Duration::from_millis(100));
    }
    drop(screen);
    let _ = Command::new("pkill")
        .args(["-f", &cache.path().display().to_string()])
        .status();
}

/// `cellix comments --waiting`, as the Claude Code mod runs it, against the real binary: a
/// page's comment no agent has had is listed, as `cellix comments` (the review's on code
/// alone) never listed it, and one already told isn't; asking takes nothing.
#[test]
#[cfg(unix)]
fn pty_comments_waiting_lists_a_pages_comments() {
    use std::process::{Command, Stdio};
    let dir = project();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(root.join("notes.md"), "# Notes\n\nThe cache goes first.\n").unwrap();
    std::fs::create_dir_all(root.join(".cellix")).unwrap();
    let threads = r#"[
      {"id":1,"file":"notes.md","line":3,"quote":"cache","text":"Why first?"},
      {"id":2,"file":"notes.md","line":3,"quote":"first","text":"Told already.","told":0}
    ]"#;
    std::fs::write(root.join(".cellix/threads.json"), threads).unwrap();
    // Short, since a socket's path has to fit in about a hundred bytes.
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let mut screen = Screen::start_with(&root, &[], &[("XDG_CACHE_HOME", cache.path())]);
    screen.wait_for("hello.txt");
    let comments = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_cellix"))
            .arg("comments")
            .args(args)
            .current_dir(&root)
            .env("XDG_CACHE_HOME", cache.path())
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{said}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    assert_eq!(comments(&[]).trim(), "[]", "the review's alone");
    let waiting = comments(&["--waiting"]);
    assert!(waiting.contains("Why first?"), "{waiting}");
    assert!(!waiting.contains("Told already."), "{waiting}");
    assert_eq!(comments(&["--waiting"]), waiting, "read, not taken");
    drop(screen);
    let _ = Command::new("pkill")
        .args(["-f", &cache.path().display().to_string()])
        .status();
}

/// Ask, through the real binary: a selection's Ask opens the field under the words, Enter runs
/// the agent's command line found on the PATH, here a stand-in that writes down what it was
/// given, and its answer shows on the card. The stand-in hears it's a side question, gets the
/// document with the selection marked, and nothing is typed into any terminal.
#[test]
#[cfg(unix)]
fn pty_ask_answers_a_side_question_on_a_card() {
    let dir = project();
    std::fs::write(
        dir.path().join("note.md"),
        "# Notes\n\nWe rely on ICL to adapt the model.\n",
    )
    .unwrap();
    let bin = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let record = bin.path().join("record");
    let init = r#"{"type":"system","subtype":"init","session_id":"pty-1"}"#;
    let result = r#"{"type":"result","subtype":"success","is_error":false,"result":"In-context learning, from examples in the prompt."}"#;
    let script = format!(
        "#!/bin/sh\nprintf '%s' \"$CELLIX_SIDE_QUESTION\" > '{r}.side'\n/bin/cat > '{r}.prompt'\nprintf '%s\\n' '{init}' '{result}'\n",
        r = record.display()
    );
    let claude = bin.path().join("claude");
    crate::test_program::write_program(&claude, script).unwrap();
    // Only the stand-in and the system's own tools: never a real agent's command line.
    let path = std::path::PathBuf::from(format!("{}:/usr/bin:/bin", bin.path().display()));
    let mut screen = Screen::start_with(
        dir.path(),
        &["note.md"],
        &[("PATH", path.as_path()), ("HOME", home.path())],
    );
    screen.wait_for("We rely on ICL");
    let (x, y) = place_of(&screen, "ICL");
    let click = format!("\x1b[<0;{c};{r}M\x1b[<0;{c};{r}m", c = x + 2, r = y + 1);
    screen.send(format!("{click}{click}").as_bytes());
    screen.wait_for("Ask (Alt");
    let (x, y) = place_of(&screen, "Ask (Alt");
    screen.send(format!("\x1b[<0;{c};{r}M\x1b[<0;{c};{r}m", c = x + 2, r = y + 1).as_bytes());
    screen.wait_for("Explain");
    screen.send(b"What is it?\r");
    screen.wait_for("In-context learning");
    let read = |end: &str| {
        std::fs::read_to_string(format!("{}.{end}", record.display())).unwrap_or_default()
    };
    assert_eq!(read("side"), "1", "told it's a side question");
    let prompt = read("prompt");
    assert!(prompt.contains("We rely on ⟦ICL⟧ to adapt"), "{prompt}");
    assert!(prompt.contains("What is it?"), "{prompt}");
    let note = std::fs::read_to_string(dir.path().join("note.md")).unwrap();
    assert_eq!(
        note, "# Notes\n\nWe rely on ICL to adapt the model.\n",
        "nothing typed in"
    );
    screen.send(b"\x1b");
    screen.wait_gone("In-context learning");
    screen.send(b"\x11"); // Ctrl+Q
    screen.wait_exit();
}

/// What `cellix todo` writes, a running Cellix shows: the real binary adds a to-do and the
/// view reads it on its next tick, then the CLI marks it done and it folds away.
#[test]
#[cfg(unix)]
fn cellix_todo_changes_the_list_a_running_cellix_shows() {
    let dir = project();
    let mut screen = Screen::start(dir.path(), &["hello.txt"]);
    screen.wait_for("hello from a file");
    // The To-dos view, from the palette.
    screen.send(b"\x1b[112;6u"); // Ctrl+Shift+P, Kitty keyboard protocol
    screen.wait_for("Type to search");
    screen.send(b"Show To-dos");
    screen.wait_for("View: Show To-dos");
    screen.send(b"\r");
    screen.wait_for("TO-DOS");
    screen.wait_for("No to-dos yet.");

    // The real binary writes the log; the view reads it on a tick, with no message between.
    let run = |args: &[&str]| {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(args)
            .current_dir(dir.path())
            .env_remove("CELLIX_AGENT")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    run(&["todo", "add", "Write the notes"]);
    // Its number and the start of its title: the narrowest sidebar cuts the rest short.
    screen.wait_for("#1 Write the");
    run(&["todo", "set", "Write the notes", "done"]);
    screen.wait_for("Show 1 done");

    run(&["todo", "add", "Render the report"]);
    screen.wait_for("#2 Render the");
    let events = cellix_review::todos::load(dir.path());
    let items = cellix_review::todos::list_from(&events);
    let item = cellix_review::todos::find(&items, "Render the report").unwrap();
    cellix_review::todos::record(
        dir.path(),
        &cellix_review::todos::Event::FinishLeaf {
            at: cellix_review::todos::now(),
            id: item.id.clone(),
            operation: "screen-fixture".into(),
            expected_events: events.len(),
            number: item.number,
        },
    )
    .unwrap();
    screen.wait_for("Show 2 done");

    screen.send(b"\x11"); // Ctrl+Q
    screen.wait_exit();
}

/// A stand-in for Claude Code, started for a catch-up: it says it's ready through Cellix's
/// real hook, run through a shell as an agent runs its hooks, and once its work is in (as
/// its start's last argument, the way Claude Code takes its first prompt) it notes what it
/// found with the real `cellix compass note --at … --from …`, and says its turn is over.
#[cfg(unix)]
const CATCH_UP_CLAUDE: &str = r#"#!/bin/sh
hook() {
  sh -c 'printf "{\"session_id\":\"cu1\",\"cwd\":\"%s\",\"prompt\":\"catch up\"}" "$PWD" | cellix hook "$1"' sh "$1" > /dev/null 2>&1
}
printf 'stand-in claude up\n'
hook session-start
given=
note() {
  hook prompt
  cellix compass note --kind dropped "Dropped syncing over SSH" --why "Most people had no keys set up" --at HEAD > /dev/null
  cellix compass note --kind change "Search waits until sync is done" --why "Sync bugs blocked the beta" --at 2025-01-20 --from hello.txt:1 > /dev/null
  printf 'noted two\n'
  hook stop
}
for last do :; done
case "$last" in
  *"review them together"*) note ;;
esac
while IFS= read -r line; do
  case "$line" in
    *"review them together"*) given=1 ;;
    "")
      if [ -n "$given" ]; then
        note
        given=
      fi ;;
  esac
done
"#;

/// The catch-up with the real binary end to end: the palette's Compass: Catch up with an
/// agent tracks the workspace and starts the person's agent (a stand-in on PATH) in the side
/// pane with its work as its start's own argument, as Claude Code takes its first prompt; it
/// notes with the real CLI, and once its turn is over the catch-up has finished, its two
/// notes dated and sourced, marked as its own and waiting for the person's yes. Nothing
/// reaches the person's own settings.
#[test]
#[cfg(unix)]
fn pty_a_catch_up_agent_notes_with_dates_and_sources() {
    let dir = project();
    let root = dir.path().canonicalize().unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(args)
            .env("GIT_AUTHOR_DATE", "2025-03-04T10:00:00Z")
            .env("GIT_COMMITTER_DATE", "2025-03-04T10:00:00Z")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    // On a branch of a known name: the machine's default (`master` on CI's runners) took two
    // more columns of the bar, which then cut the message the test waits for short.
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.email", "t@example.com"]);
    git(&["config", "user.name", "T"]);
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "Drop SSH sync"]);
    let hash = git(&["rev-parse", "--short", "HEAD"]);
    let home = tempfile::tempdir().unwrap();
    let cache = tempfile::Builder::new()
        .prefix("cxk")
        .tempdir_in("/tmp")
        .unwrap();
    let bin = tempfile::tempdir().unwrap();
    let claude = bin.path().join("claude");
    crate::test_program::write_program(&claude, CATCH_UP_CLAUDE).unwrap();
    let cellix = Path::new(env!("CARGO_BIN_EXE_cellix")).parent().unwrap();
    let path = std::env::join_paths([bin.path(), cellix, Path::new("/usr/bin"), Path::new("/bin")])
        .unwrap();
    let path = std::path::PathBuf::from(path);
    let mut screen = Screen::start_with(
        &root,
        &["hello.txt"],
        &[
            ("XDG_CACHE_HOME", cache.path()),
            ("HOME", home.path()),
            ("XDG_CONFIG_HOME", &home.path().join(".config")),
            ("TMUX", Path::new("")),
            ("CELLIX_AGENT", Path::new("")),
            ("CELLIX_NAME", Path::new("")),
            ("PATH", path.as_path()),
        ],
    );
    screen.wait_for("hello from a file");
    screen.send(b"\x1b[112;6u");
    screen.wait_for("Type to search");
    screen.send(b"Catch up with an agent");
    screen.wait_for("Compass: Catch up with an agent");
    std::thread::sleep(Duration::from_millis(200));
    screen.send(b"\r");

    // Its screen soon shows it working: the log says how it went.
    let log = root.join(".cellix/compass.jsonl");
    let lines = || -> Vec<serde_json::Value> {
        std::fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    };
    let deadline = Instant::now() + WAIT;
    loop {
        let all = lines();
        if all.iter().any(|l| l["kind"] == "catch_up_end") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "never finished: {all:?}\n{}",
            screen.contents()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    let all = lines();
    let started = all.iter().find(|l| l["kind"] == "catch_up").unwrap();
    let id = started["id"].as_str().unwrap();
    assert_eq!(started["by"], "Claude Code");
    let ended = all.iter().find(|l| l["kind"] == "catch_up_end").unwrap();
    assert_eq!(ended["title"], "finished", "{all:?}");
    let notes: Vec<&serde_json::Value> = all
        .iter()
        .filter(|l| l["kind"] == "dropped" || l["kind"] == "change")
        .collect();
    assert_eq!(notes.len(), 2, "{all:?}");
    let day = |value: &serde_json::Value| value["at"].as_u64().unwrap() / 86_400_000;
    assert_eq!(day(notes[0]), 20_151, "the commit's day, 4 March 2025");
    assert_eq!(notes[0]["from"], hash.as_str());
    assert_eq!(day(notes[1]), 20_108, "20 January 2025");
    assert_eq!(notes[1]["from"], "hello.txt:1");
    for note in &notes {
        assert_eq!(note["catch_up"], id, "{note}");
        assert_eq!(note["by"], "Claude Code");
        assert!(
            note.get("confirmed").is_none(),
            "waits for the person: {note}"
        );
    }
    // It's tracked in the stand-in home, and the bar says the notes wait, as one.
    let settings = std::fs::read_to_string(home.path().join(".config/cellix/settings.json"))
        .unwrap_or_default();
    assert!(settings.contains("\"compass\""), "{settings}");
    screen.wait_for("1 needs you");
    // The bar's message says how many; its end can be cut where the bar is full, so only the
    // count is waited for.
    screen.wait_for("finished catching up: 2 notes");

    drop(screen);
    let _ = std::process::Command::new("pkill")
        .args(["-f", &cache.path().display().to_string()])
        .status();
}

#[test]
#[cfg(unix)]
fn active_work_keeps_its_approved_contract_when_a_proposal_is_edited() {
    use serde_json::Value;
    use std::process::{Command, Stdio};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("workspace");
    let other = dir.path().join("another");
    let home = dir.path().join("home");
    for folder in [&root, &other, &home] {
        std::fs::create_dir(folder).unwrap();
    }
    let root = dunce::canonicalize(root).unwrap();
    let program = env!("CARGO_BIN_EXE_cellix");
    let adopt = |objective, criterion| {
        let p = cellix::harness::preview(objective, &[], &[criterion], None).unwrap();
        std::fs::create_dir_all(root.join(".cellix")).unwrap();
        std::fs::write(
            root.join(cellix::harness::FILE_NAME),
            serde_json::to_string(&p).unwrap(),
        )
        .unwrap();
    };
    let cli = |args: &[&str]| {
        Command::new(program)
            .args(args)
            .current_dir(&root)
            .env("HOME", &home)
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    let json = |args: &[&str]| {
        let output = cli(args);
        assert!(output.status.success(), "{:?}", output.stderr);
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let review = || {
        let mut screen =
            Screen::start_with(&root, &["harness", "approve"], &[("HOME", home.as_path())]);
        screen.wait_for("Type approve");
        screen
    };
    let approve = || {
        let mut screen = review();
        screen.send(b"approve\r");
        screen.wait_exit();
    };
    let id = cellix_review::todos::add(&root, "Measure recall", "you", "you", None, "").unwrap();
    adopt("Evaluate the baseline", "Recall exceeds 0.8");
    assert!(!cli(&["harness", "approve"]).status.success());
    assert_eq!(
        json(&["harness", "revisions"])["revisions"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    // Set-aside checks before it asks: with no record, and with one that matches its folder,
    // it says so and asks nothing, at a terminal or not.
    let refused = String::from_utf8(cli(&["harness", "set-aside"]).stderr).unwrap();
    assert!(refused.contains("no approval record"), "{refused}");
    approve();
    let refused = cli(&["harness", "set-aside"]);
    assert!(!refused.status.success());
    let refused = String::from_utf8(refused.stderr).unwrap();
    assert!(refused.contains("nothing needs setting aside"), "{refused}");
    let mut asked = Screen::start_with(
        &root,
        &["harness", "set-aside"],
        &[("HOME", home.as_path())],
    );
    asked.wait_for("nothing needs setting aside");
    assert!(!asked.wait_end().success());
    assert!(
        !asked.contents().contains("Type set aside"),
        "{}",
        asked.contents()
    );
    let first = json(&["harness", "revisions"])["head"]
        .as_str()
        .unwrap()
        .to_string();
    approve();
    assert_eq!(
        json(&["harness", "revisions"])["revisions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let pin = json(&["harness", "pin", "#1", &first]);
    assert_eq!(pin["todo_id"], id);
    adopt("Evaluate a new candidate", "Matching data and split");
    let pending = json(&["harness", "brief", &id]);
    assert_eq!(
        pending["proposal"]["contract"]["objective"],
        "Evaluate the baseline"
    );
    let mut stale = review();
    adopt("Evaluate a held-out sample", "Matching data and split");
    stale.send(b"approve\r");
    assert!(!stale.wait_end().success());
    assert_eq!(json(&["harness", "revisions"])["head"], first);
    approve();
    let second = json(&["harness", "revisions"])["head"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(first, second);
    assert_eq!(
        json(&["harness", "revision", &first])["proposal"]["contract"]["acceptance_criteria"][0],
        "Recall exceeds 0.8"
    );
    assert!(!cli(&["harness", "pin", &id, &second]).status.success());
    assert_eq!(json(&["harness", "pin", &id, &first]), pin);
    let record_folder = home.join(".config/cellix/harness-revisions");
    let lock = std::fs::read_dir(record_folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|ext| ext == "lock"))
        .unwrap();
    let unrelated = other.join("unrelated.lock");
    std::fs::rename(&lock, &unrelated).unwrap();
    std::os::unix::fs::symlink(&unrelated, &lock).unwrap();
    assert!(!cli(&["harness", "pin", &id, &first]).status.success());
    std::fs::remove_file(&lock).unwrap();
    std::fs::rename(&unrelated, &lock).unwrap();
    assert_eq!(json(&["harness", "pin", &id, &first]), pin);

    let empty = Command::new(program)
        .args(["harness", "revisions"])
        .current_dir(&other)
        .env("HOME", &home)
        .output()
        .unwrap();
    assert!(empty.status.success());
    assert!(serde_json::from_slice::<Value>(&empty.stdout).unwrap()["head"].is_null());

    // A real broker is restarted between probes; no native runner or account is used.
    struct Broker(std::process::Child);
    impl Drop for Broker {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let with_broker = || {
        let child = Command::new(program)
            .arg("workspace-broker")
            .arg(&root)
            .env("HOME", &home)
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let _broker = Broker(child);
        let deadline = Instant::now() + WAIT;
        loop {
            let output = cli(&["harness", "preflight", &id]);
            assert!(!output.status.success());
            if let Ok(value) = serde_json::from_slice::<Value>(&output.stdout) {
                break value;
            }
            assert!(
                Instant::now() < deadline,
                "broker unavailable: {:?}",
                output.stderr
            );
            std::thread::sleep(Duration::from_millis(25));
        }
    };
    let blocked = with_broker();
    assert_eq!(blocked["revision"], first);
    assert_eq!(blocked["dispatch_allowed"], false);
    assert!(
        blocked["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b == "worker_isolation_unverified")
    );
    cellix_review::todos::edit(&root, &id, "Run a different experiment").unwrap();
    let changed = cli(&["harness", "brief", &id]);
    assert!(!changed.status.success());
    assert!(String::from_utf8_lossy(&changed.stderr).contains("todo_changed"));
    assert!(changed.stdout.is_empty());
    assert!(
        with_broker()["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b == "todo_changed")
    );

    cellix_review::todos::edit(&root, &id, "Measure recall").unwrap();
    assert_eq!(
        json(&["harness", "brief", &id])["work_pin"]["revision"],
        first
    );
    let log = root.join(".cellix/todos.jsonl");
    let held = other.join("unrelated.jsonl");
    std::fs::rename(&log, &held).unwrap();
    std::os::unix::fs::symlink(&held, &log).unwrap();
    let escaped = cli(&["harness", "brief", &id]);
    assert!(!escaped.status.success());
    assert!(escaped.stdout.is_empty());
    std::fs::remove_file(&log).unwrap();
    std::fs::rename(&held, &log).unwrap();
    std::fs::hard_link(&log, &held).unwrap();
    let linked = cli(&["harness", "brief", &id]);
    assert!(!linked.status.success());
    assert!(linked.stdout.is_empty());
    std::fs::remove_file(&held).unwrap();
    assert!(cli(&["harness", "brief", &id]).status.success());
    let original = std::fs::read(&log).unwrap();
    let collision = serde_json::json!({"kind":"replace","at":1,"source":"other","owner":"other",
        "items":[{"id":id,"text":"Measure recall","state":"todo"}]});
    let mut file = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
    writeln!(file, "{collision}").unwrap();
    assert!(
        with_broker()["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b == "todo_recreated")
    );
    std::fs::write(&log, original).unwrap();
    cellix_review::todos::remove(&root, &id).unwrap();
    let recovered = with_broker();
    assert_eq!(recovered["revision"], first);
    assert!(
        recovered["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b == "todo_removed")
    );
    let created = std::fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|e| e["kind"] == "add" && e["id"] == id)
        .unwrap();
    let append = |event: &Value| {
        let mut file = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
        writeln!(file, "{event}").unwrap();
    };
    append(&created);
    let recreated = with_broker();
    assert!(
        recreated["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b == "todo_recreated")
    );
    assert!(!cli(&["harness", "brief", &id]).status.success());
    assert!(!cli(&["harness", "pin", &id, &first]).status.success());
    let mut rewritten = created.clone();
    rewritten["at"] = serde_json::json!(0);
    std::fs::write(&log, format!("{rewritten}\n")).unwrap();
    assert!(
        with_broker()["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b == "todo_history_changed")
    );
    let mut overflow = created;
    overflow["number"] = serde_json::json!(u64::MAX);
    append(&overflow);
    let malformed = with_broker();
    assert_eq!(malformed["dispatch_allowed"], false);
    assert!(
        malformed["error"]
            .as_str()
            .unwrap()
            .contains("numbers need local review")
    );
}

#[test]
#[cfg(unix)]
fn pty_new_workspace_harness_previews_in_its_folder_and_can_cancel() {
    let origin = project();
    let home = tempfile::tempdir().unwrap();
    let mut screen = Screen::start_with(origin.path(), &["hello.txt"], &[("HOME", home.path())]);
    screen.wait_for("hello from a file");
    screen.send(b"\x1b[112;6u");
    screen.wait_for("Type to search");
    screen.send(b"Open Folder as a Workspace");
    screen.wait_for("Workspace: Open Folder");
    screen.send(b"\r");
    screen.wait_for("Folder or path");
    screen.send(b"~/new-study");
    screen.wait_for("Set up a project harness");
    // Tick the harness's choice (Enter on it), then go up to the offer and make the folder.
    screen.send(b"\x1b[B\x1b[B\r");
    screen.wait_for("V Set up a project harness");
    screen.send(b"\x1b[A\x1b[A\r");
    // The new workspace's Project setup page; Cancel leaves it, writing nothing.
    screen.wait_for("Set up new-study");
    screen.wait_for("What should this project deliver?");
    screen.send(b"Measure signal quality");
    screen.wait_for("Measure signal quality");
    click_on(&mut screen, "[Next]");
    screen.wait_for("Who leads the work?");
    click_on(&mut screen, "[Next]");
    screen.wait_for("Draft, not saved");
    click_on(&mut screen, "[Back]");
    screen.wait_for("Who leads the work?");
    click_on(&mut screen, "[Back]");
    screen.wait_for("Measure signal quality");
    click_on(&mut screen, "[Cancel]");
    let deadline = Instant::now() + WAIT;
    while screen
        .contents()
        .contains("What should this project deliver?")
    {
        assert!(Instant::now() < deadline, "the page stayed open");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(home.path().join("new-study").is_dir());
    assert!(
        !home
            .path()
            .join("new-study")
            .join(cellix::harness::FILE_NAME)
            .exists()
    );
    assert!(!origin.path().join(cellix::harness::FILE_NAME).exists());
    assert_eq!(
        std::fs::read_to_string(origin.path().join("hello.txt"))
            .unwrap()
            .trim(),
        "hello from a file"
    );
    screen.close();
    screen.wait_exit();
}

#[test]
#[cfg(unix)]
fn pty_adopt_harness_reopens_the_saved_contract_and_preserves_existing_work() {
    let dir = project();
    let home = tempfile::tempdir().unwrap();
    let instructions = b"Keep the existing calibration protocol.\n";
    std::fs::write(dir.path().join("AGENTS.md"), instructions).unwrap();
    let proposal = cellix::harness::preview(
        "Check the existing calibration",
        &["engineering"],
        &["A passing check"],
        None,
    )
    .unwrap();
    cellix::harness::save(dir.path(), &proposal).unwrap();
    let stored = dir.path().join(cellix::harness::FILE_NAME);
    let original = std::fs::read(&stored).unwrap();
    let mut screen = Screen::start_with(dir.path(), &["hello.txt"], &[("HOME", home.path())]);
    screen.wait_for("hello from a file");
    screen.send(b"\x1b[112;6u");
    screen.wait_for("Type to search");
    screen.send(b"Adopt harness");
    screen.wait_for("Workspace: Adopt harness");
    screen.send(b"\r");
    // The saved draft opens on the Project setup page's Review, where it was left; Save draft
    // keeps it byte for byte, and Cancel leaves it be.
    screen.wait_for("Draft saved, not approved");
    screen.wait_for("Check the existing calibration");
    click_on(&mut screen, "[Save draft]");
    screen.wait_for("already holds this harness");
    click_on(&mut screen, "[Cancel]");
    let deadline = Instant::now() + WAIT;
    while screen.contents().contains("Draft saved, not approved") {
        assert!(Instant::now() < deadline, "the page stayed open");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(std::fs::read(stored).unwrap(), original);
    assert_eq!(
        std::fs::read(dir.path().join("AGENTS.md")).unwrap(),
        instructions
    );
    screen.close();
    screen.wait_exit();
}

#[test]
#[cfg(unix)]
fn activating_the_reviewed_survey_enables_compass_and_is_safe_to_repeat() {
    use serde_json::Value;
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let home = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(args)
            .current_dir(root)
            .env("HOME", home.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let open = || Screen::start_with(root, &["harness", "setup"], &[("HOME", home.path())]);
    let mut setup = open();
    setup.wait_for("What outcome should this project deliver?");
    setup.send(b"Review a rendered dashboard\r");
    setup.wait_for("engineering");
    setup.send(b"ui\r");
    setup.wait_for("satisfy you?");
    setup.send(b"Exercise the dashboard on a narrow terminal\r");
    setup.wait_for("Type yes to save");
    setup.send(b"yes\r");
    setup.wait_for("Type activate");
    setup.send(b"activate\r");
    setup.wait_exit();
    let first = run(&["harness", "revisions"]);
    assert_eq!(first["revisions"].as_array().unwrap().len(), 1);
    let status = run(&["compass", "--json"]).to_string();
    assert!(status.contains("Review a rendered dashboard"));
    let rev = first["head"].as_str().unwrap();
    let task = cellix_review::todos::add(
        root,
        "Review keyboard focus",
        "developer",
        "developer",
        None,
        "",
    )
    .unwrap();
    run(&["harness", "pin", &task, rev]);
    let checklist = run(&["harness", "acceptance", "checklist", &task]);
    assert_eq!(checklist["revision"], rev);
    assert!(
        checklist["criteria"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["requirement"] == "Exercise the dashboard on a narrow terminal")
    );
    let proposal = root.join(cellix::harness::FILE_NAME);
    let original = std::fs::read(&proposal).unwrap();
    let mut again = open();
    again.wait_for("Type activate");
    again.send(b"activate\r");
    again.wait_exit();
    assert_eq!(run(&["harness", "revisions"])["head"], first["head"]);
    let mut changed = open();
    changed.wait_for("Type activate");
    let other = cellix::harness::preview("Changed during confirmation", &[], &[], None).unwrap();
    std::fs::write(&proposal, serde_json::to_vec(&other).unwrap()).unwrap();
    changed.send(b"activate\r");
    assert!(!changed.wait_end().success());
    assert_eq!(run(&["harness", "revisions"])["head"], first["head"]);
    assert_ne!(std::fs::read(proposal).unwrap(), original);
}

#[test]
#[cfg(unix)]
fn manual_leadership_moves_in_both_directions_without_dispatch_or_automatic_failback() {
    use serde_json::Value;
    use std::process::{Command, Stdio};
    let project = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(project.path()).unwrap();
    let home = home.path();
    let bin = env!("CARGO_BIN_EXE_cellix");
    let cli = |args: &[&str]| {
        let o = Command::new(bin)
            .arg("harness")
            .args(args)
            .current_dir(&root)
            .env("HOME", home)
            .env("XDG_CACHE_HOME", home.join("cache"))
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        serde_json::from_slice::<Value>(&o.stdout).unwrap()
    };
    let ready = |args: &[&str], prompt| {
        let mut words = vec!["harness"];
        words.extend_from_slice(args);
        let mut screen = Screen::start_with(&root, &words, &[("HOME", home)]);
        screen.wait_for(prompt);
        screen
    };
    let confirm = |args: &[&str], ok| {
        let mut screen = ready(args, "Type confirm");
        screen.send(b"confirm\r");
        assert_eq!(screen.wait_end().success(), ok, "{}", screen.contents());
    };
    let p = cellix::harness::preview(
        "Check the measured baseline",
        &[],
        &["Held-out recall exceeds 0.8"],
        None,
    )
    .unwrap();
    cellix::harness::save(&root, &p).unwrap();
    let mut approve = ready(&["approve"], "Type approve");
    approve.send(b"approve\r");
    approve.wait_exit();
    let observed = cli(&["leadership"]);
    let rev = observed["approved_revision"].as_str().unwrap();
    assert!(observed["coordination"]["lead"].is_null());
    let id = cellix_review::todos::add(&root, "Measure recall", "you", "you", None, "").unwrap();
    cli(&["pin", &id, rev]);
    let other =
        cellix_review::todos::add(&root, "Ask for independent review", "you", "you", None, "")
            .unwrap();
    confirm(
        &[
            "transfer",
            "0",
            &"0".repeat(64),
            "stale-approval",
            "claude",
            "Stale approval",
        ],
        false,
    );
    let lead = [
        "transfer",
        "0",
        rev,
        "lead-1",
        "claude",
        "Start project coordination",
    ];
    confirm(&lead, true);
    let first = cli(&["leadership", "lead-1"]);
    assert_eq!(first["previous_lead"], Value::Null);
    assert_eq!(
        first["approved_proposal"]["contract"]["objective"],
        "Check the measured baseline"
    );
    assert_eq!(first["request"]["action"]["provider"], "claude");
    assert_eq!(first["handoff"]["work"][0]["id"], id);
    assert_eq!(first["handoff"]["work"][0]["pinned_revision"], rev);
    assert_eq!(first["handoff"]["work"][1]["id"], other);
    assert_eq!(first["handoff"]["work"][1]["situation"], "awaiting_pin");
    let out = [
        "availability",
        "1",
        rev,
        "quota",
        "claude",
        "unavailable",
        "Operator observed quota limit",
    ];
    confirm(&out, true);
    assert_eq!(cli(&["leadership"])["coordination"]["lead"], "claude");
    let takeover = [
        "transfer",
        "2",
        rev,
        "takeover",
        "codex",
        "Continue the same work",
    ];
    let mut left = ready(&takeover, "Type confirm");
    let mut rival = ready(
        &[
            "transfer",
            "2",
            rev,
            "rival",
            "another",
            "Concurrent change",
        ],
        "Type confirm",
    );
    left.send(b"confirm\r");
    left.wait_exit();
    rival.send(b"confirm\r");
    assert!(!rival.wait_end().success());
    confirm(&takeover, true);
    confirm(
        &[
            "transfer",
            "2",
            rev,
            "takeover",
            "codex",
            "Different reason",
        ],
        false,
    );
    confirm(
        &[
            "transfer",
            "3",
            rev,
            "blocked",
            "claude",
            "Still unavailable",
        ],
        false,
    );
    confirm(
        &[
            "availability",
            "3",
            rev,
            "reset",
            "claude",
            "available",
            "Operator observed recovery",
        ],
        true,
    );
    let current = cli(&["leadership"]);
    assert_eq!(current["coordination"]["sequence"], 4);
    assert_eq!(current["coordination"]["lead"], "codex");
    assert_eq!(current["dispatch_allowed"], false);
    assert_eq!(current["worker_initialization"], "unverified");
    // Editing the original proposal does not change the approved contract or this pin.
    let draft = cellix::harness::preview("Different objective", &[], &[], None).unwrap();
    std::fs::create_dir_all(root.join(".cellix")).unwrap();
    std::fs::write(
        root.join(cellix::harness::FILE_NAME),
        serde_json::to_vec(&draft).unwrap(),
    )
    .unwrap();
    cellix_review::todos::edit(&root, &id, "A different assignment").unwrap();
    confirm(
        &[
            "transfer",
            "4",
            rev,
            "return",
            "claude",
            "Manual return after recovery",
        ],
        true,
    );
    let received = cli(&["leadership", "return"]);
    assert_eq!(received["previous_lead"], "codex");
    assert_eq!(received["request"]["approved_revision"], rev);
    assert_eq!(received["handoff"]["work"][0]["situation"], "todo_changed");
    assert_eq!(received["handoff"]["work"][0]["outcome"], "Measure recall");
    confirm(&lead, true);
    assert_eq!(cli(&["leadership", "lead-1"]), first);
    let check = || {
        let mut broker = Command::new(bin)
            .arg("workspace-broker")
            .arg(&root)
            .env("HOME", home)
            .env("XDG_CACHE_HOME", home.join("cache"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + WAIT;
        let result = loop {
            let o = Command::new(bin)
                .args(["harness", "leadership", "--broker"])
                .current_dir(&root)
                .env("HOME", home)
                .env("XDG_CACHE_HOME", home.join("cache"))
                .output()
                .unwrap();
            if o.status.success() {
                break serde_json::from_slice::<Value>(&o.stdout).unwrap();
            }
            if Instant::now() >= deadline {
                let _ = broker.kill();
                let _ = broker.wait();
                panic!(
                    "broker did not return workspace leadership: {}",
                    String::from_utf8_lossy(&o.stderr)
                );
            }
            std::thread::sleep(Duration::from_millis(25));
        };
        let _ = broker.kill();
        let _ = broker.wait();
        result
    };
    let before = check();
    let after = check();
    assert_eq!(before, after);
    assert_eq!(after["coordination"]["lead"], "claude");
    assert_eq!(after["coordination"]["sequence"], 5);
    assert_eq!(
        after["approved_proposal"]["contract"]["objective"],
        "Check the measured baseline"
    );
    assert_eq!(after["dispatch_allowed"], false);
}

#[test]
#[cfg(unix)]
fn an_external_reviewer_claims_pinned_work_and_reports_verified_artifact_identity() {
    use serde_json::{Value, json};
    use std::process::Command;
    let project = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let root = project.path();
    let bin = env!("CARGO_BIN_EXE_cellix");
    let cli = |args: &[&str]| {
        Command::new(bin)
            .env("HOME", home.path())
            .current_dir(root)
            .args(args)
            .output()
            .unwrap()
    };
    let proposal =
        cellix::harness::preview("Check retrieval", &[], &["Verify the held-out split"], None)
            .unwrap();
    cellix::harness::save(root, &proposal).unwrap();
    let task = cellix_review::todos::add(root, "Validate measured recall", "you", "you", None, "")
        .unwrap();
    let mut approve = Screen::start_with(root, &["harness", "approve"], &[("HOME", home.path())]);
    approve.wait_for("Type approve");
    approve.send(b"approve\r");
    approve.wait_exit();
    let history: Value = serde_json::from_slice(&cli(&["harness", "revisions"]).stdout).unwrap();
    let revision = history["head"].as_str().unwrap();
    assert!(cli(&["harness", "pin", &task, revision]).status.success());
    let artifact = root.join("measured.json");
    std::fs::write(&artifact, br#"{"recall":0.5}"#).unwrap();
    let assign = |key, path| {
        cli(&[
            "harness",
            "review",
            "assign",
            key,
            &task,
            "scientist",
            path,
            "--share-artifact",
        ])
    };
    for invalid in ["../measured.json", ".cellix/todos.jsonl"] {
        assert!(!assign("bad", invalid).status.success());
    }
    std::os::unix::fs::symlink(&artifact, root.join("linked.json")).unwrap();
    assert!(!assign("bad", "linked.json").status.success());
    assert!(assign("split", "measured.json").status.success());
    let rpc = |actor: &str, args: Value| assigned_review_rpc(root, home.path(), actor, args);
    let list = json!({"action":"list"});
    assert_eq!(
        rpc("stranger", list.clone())["structuredContent"]["assigned"],
        json!([])
    );
    let claim = json!({"action":"claim","key":"split","claim":"session-one"});
    assert_eq!(rpc("stranger", claim.clone())["isError"], true);
    let first = rpc("scientist", claim.clone())["structuredContent"].clone();
    assert_eq!(first["revision"], revision);
    assert_eq!(first["task"], task);
    assert_eq!(first["objective"], "Check retrieval");
    assert_eq!(rpc("scientist", claim)["structuredContent"], first);
    assert_eq!(
        rpc(
            "scientist",
            json!({"action":"claim","key":"split","claim":"other-session"})
        )["isError"],
        true
    );
    let read = json!({"action":"read","key":"split","claim":"session-one"});
    let bytes = rpc("scientist", read.clone());
    use base64::Engine;
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(bytes["structuredContent"]["data"].as_str().unwrap())
            .unwrap(),
        br#"{"recall":0.5}"#
    );
    assert_eq!(rpc("stranger", read)["isError"], true);
    let report = json!({"action":"report","key":"split","claim":"session-one","verdict":"inconclusive","finding":"The split provenance is missing.","evidence_sha256":first["evidence"]["sha256"]});
    std::fs::write(&artifact, br#"{"recall":0.6}"#).unwrap();
    assert_eq!(rpc("scientist", report.clone())["isError"], true);
    std::fs::write(&artifact, br#"{"recall":0.5}"#).unwrap();
    cellix_review::todos::set(root, &task, cellix_review::todos::State::Done).unwrap();
    assert_eq!(
        rpc("scientist", report.clone())["structuredContent"]["acceptance"],
        "unverified"
    );
    assert_eq!(
        rpc("scientist", report)["structuredContent"]["status"],
        "reported"
    );
    let receipt: Value =
        serde_json::from_slice(&cli(&["harness", "review", "show", "split"]).stdout).unwrap();
    assert_eq!(receipt["result"]["verdict"], "inconclusive");
    assert_eq!(
        rpc("scientist", list)["structuredContent"]["assigned"],
        json!([])
    );
    assert!(assign("second", "measured.json").status.success());
    assert!(
        cli(&["harness", "review", "cancel", "second"])
            .status
            .success()
    );
    assert_eq!(
        rpc(
            "scientist",
            json!({"action":"claim","key":"second","claim":"again"})
        )["isError"],
        true
    );
    let no_share = cli(&[
        "harness",
        "review",
        "assign",
        "metadata",
        &task,
        "scientist",
        "measured.json",
    ]);
    assert!(no_share.status.success());
    let local = rpc(
        "scientist",
        json!({"action":"claim","key":"metadata","claim":"local"}),
    );
    assert_eq!(local["structuredContent"]["share_artifact"], false);
    assert_eq!(
        rpc(
            "scientist",
            json!({"action":"read","key":"metadata","claim":"local"})
        )["isError"],
        true
    );
    let records = home.path().join(".config/cellix/harness-revisions");
    let file = std::fs::read_dir(records)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|f| f.extension().is_some_and(|ext| ext == "json"))
        .unwrap();
    let original: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    for (field, invalid) in [
        ("claim_id", json!("bad/key")),
        ("reported_at", Value::Null),
        ("cancelled", json!(true)),
    ] {
        let mut damaged = original.clone();
        damaged["reviews"]["split"][field] = invalid;
        std::fs::write(&file, serde_json::to_vec(&damaged).unwrap()).unwrap();
        assert_eq!(rpc("scientist", json!({"action":"list"}))["isError"], true);
    }
}
#[test]
#[cfg(unix)]
fn accepting_pinned_work_rechecks_each_criterion_and_detects_changed_evidence() {
    use serde_json::{Value, json};
    let project = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let root = project.path();
    let bin = env!("CARGO_BIN_EXE_cellix");
    let cli = |args: &[&str]| {
        std::process::Command::new(bin)
            .env("HOME", home.path())
            .current_dir(root)
            .args(args)
            .output()
            .unwrap()
    };
    let open = |args: &[&str]| Screen::start_with(root, args, &[("HOME", home.path())]);
    let read = |args: &[&str]| {
        let out = cli(args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let proposal = cellix::harness::preview(
        "Correct the import totals",
        &[],
        &["Import matches the source total"],
        None,
    )
    .unwrap();
    cellix::harness::save(root, &proposal).unwrap();
    let id = cellix_review::todos::add(
        root,
        "Validate the importer",
        "developer",
        "developer",
        None,
        "",
    )
    .unwrap();
    let mut approve = open(&["harness", "approve"]);
    approve.wait_for("Type approve");
    approve.send(b"approve\r");
    approve.wait_exit();
    let history = read(&["harness", "revisions"]);
    let rev = history["head"].as_str().unwrap();
    read(&["harness", "pin", &id, rev]);
    let checklist = ["harness", "acceptance", "checklist", &id];
    let show = ["harness", "acceptance", "show", &id];
    let accept = ["harness", "accept", &id, "--evidence", "checklist.json"];
    let mut rows = read(&checklist);
    assert_eq!(rows["revision"], rev);
    assert!(
        rows["criteria"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["requirement"] == "Import matches the source total")
    );
    let file = root.join("checklist.json");
    std::fs::write(&file, serde_json::to_vec(&rows).unwrap()).unwrap();
    assert!(!open(&accept).wait_end().success());
    let artifact = root.join("validation.txt");
    std::fs::write(&artifact, "fixture: 32 rows, sum 125.75; actual 125.75").unwrap();
    for row in rows["criteria"].as_array_mut().unwrap() {
        row["artifact"] = json!("validation.txt");
        row["explanation"] = json!("The fixture and imported records both sum to 125.75.");
    }
    std::fs::write(&file, serde_json::to_vec(&rows).unwrap()).unwrap();
    assert!(!open(&accept).wait_end().success());
    cellix_review::todos::set(root, &id, cellix_review::todos::State::Done).unwrap();
    assert_eq!(read(&show)["status"], "unverified");
    // Neither a pipe nor an incomplete contract can accept work.
    assert!(!cli(&accept).status.success());
    let mut partial = rows.clone();
    partial["criteria"].as_array_mut().unwrap().pop();
    std::fs::write(&file, serde_json::to_vec(&partial).unwrap()).unwrap();
    assert!(!open(&accept).wait_end().success());
    std::fs::write(&file, serde_json::to_vec(&rows).unwrap()).unwrap();
    let mut stale = open(&accept);
    stale.wait_for("Type accept");
    std::fs::write(&artifact, "fixed fixture: both totals 125.75").unwrap();
    stale.send(b"accept\r");
    assert!(!stale.wait_end().success());
    assert_eq!(read(&show)["status"], "unverified");
    let confirm = || {
        let mut vote = open(&accept);
        vote.wait_for("Type accept");
        vote.send(b"accept\r");
        vote.wait_exit();
        read(&show)
    };
    let receipt = confirm();
    let external = |flag| {
        use std::process::{Command, Stdio};
        let mut process = Command::new(bin)
            .env("HOME", home.path())
            .args(["mcp", "serve", "--workspace"])
            .arg(root)
            .arg(flag)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = process.stdin.take().unwrap();
        for msg in [
            json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"external-observer","version":"1"}}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":1,"method":"resources/read","params":{"uri":"cellix://workspace/progress"}}),
        ] {
            writeln!(stdin, "{msg}").unwrap();
        }
        drop(stdin);
        let replies = process.wait_with_output().unwrap();
        assert!(replies.status.success());
        serde_json::from_slice::<Value>(
            replies
                .stdout
                .trim_ascii_end()
                .rsplit(|b| *b == b'\n')
                .next()
                .unwrap(),
        )
        .unwrap()
    };
    assert!(external("--share-harness")["error"].is_object());
    let response = external("--share-progress");
    let facts: Value =
        serde_json::from_str(response["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(facts["revision"], rev);
    assert_eq!(facts["tasks_with_recorded_acceptance"], 1);
    assert_eq!(facts["recent_decisions"][0]["task"], id);
    assert_eq!(
        facts["recent_decisions"][0]["artifacts"],
        receipt["decision"]["evidence"]["artifacts"]
    );
    assert!(!facts.to_string().contains("both totals 125.75"));

    assert_eq!(receipt["status"], "accepted");
    assert_eq!(
        receipt["decision"]["evidence"]["artifacts"]["validation.txt"]
            .as_str()
            .unwrap()
            .len(),
        64
    );
    let report = read(&["harness", "evaluate"]);
    assert_eq!(report["workloads_with_recorded_acceptance"], 1);
    assert_eq!(report["outcomes"][0]["task"], id);
    assert_eq!(
        report["outcomes"][0]["artifacts"],
        serde_json::json!(["validation.txt"])
    );
    assert_eq!(confirm(), receipt);
    let unrelated = cellix_review::todos::add(root, "Other work", "you", "you", None, "").unwrap();
    cellix_review::todos::set(root, &unrelated, cellix_review::todos::State::Done).unwrap();
    assert_eq!(read(&show), receipt);
    cellix_review::todos::set(root, &id, cellix_review::todos::State::Doing).unwrap();
    cellix_review::todos::set(root, &id, cellix_review::todos::State::Done).unwrap();
    assert_eq!(read(&show)["status"], "work_changed");
    assert_eq!(confirm()["status"], "accepted");

    std::fs::write(&artifact, "revised fixture; rerun required").unwrap();
    assert_eq!(read(&show)["status"], "evidence_changed");
    std::fs::remove_file(artifact).unwrap();
    assert_eq!(read(&show)["status"], "needs_revalidation");
}

#[cfg(unix)]
fn assigned_review_rpc(
    root: &Path,
    home: &Path,
    actor: &str,
    args: serde_json::Value,
) -> serde_json::Value {
    use serde_json::{Value, json};
    use std::process::{Command, Stdio};
    let mut child = Command::new(env!("CARGO_BIN_EXE_cellix"))
        .env("HOME", home)
        .args(["mcp", "serve", "--workspace"])
        .arg(root)
        .args(["--allow-reviews", actor])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for msg in [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"client","version":"1"}}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"review_assignment","arguments":args}}),
    ] {
        writeln!(input, "{msg}").unwrap();
    }
    drop(input);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let reply: Value =
        serde_json::from_str(String::from_utf8_lossy(&out.stdout).lines().last().unwrap()).unwrap();
    reply["result"].clone()
}

#[test]
#[cfg(unix)]
fn scientific_acceptance_requires_a_completed_compass_run_and_separate_reviews_of_its_gates() {
    use serde_json::{Value, json};
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let home = tempfile::tempdir().unwrap();
    let open = |args: &[&str]| Screen::start_with(root, args, &[("HOME", home.path())]);
    let read = |args: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .current_dir(root)
            .env("HOME", home.path())
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let proposal =
        cellix::harness::preview("Evaluate baseline retrieval", &["publication"], &[], None)
            .unwrap();
    cellix::harness::save(root, &proposal).unwrap();
    let mut approve = open(&["harness", "approve"]);
    approve.wait_for("Type approve");
    approve.send(b"approve\r");
    approve.wait_exit();
    let task = cellix_review::todos::add(
        root,
        "Validate the baseline",
        "engineer",
        "engineer",
        None,
        "",
    )
    .unwrap();
    let head = read(&["harness", "revisions"]);
    read(&["harness", "pin", &task, head["head"].as_str().unwrap()]);
    let mut checklist = read(&["harness", "acceptance", "checklist", &task]);
    let folder = root.join("runs/base");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("config.json"),
        br#"{"seed":7,"model":"test-fixture"}"#,
    )
    .unwrap();
    std::fs::write(
        folder.join("history.jsonl"),
        br#"{"step":1,"metrics":{"recall":0.4}}
"#,
    )
    .unwrap();
    let result = "runs/base/results.json";
    let recorded = |status: &str| {
        let run = json!({
            "status": status, "dataset": "fixture",
            "evaluation_protocol": "fixed split", "metrics": {"recall": 0.4},
        });
        std::fs::write(root.join(result), serde_json::to_vec(&run).unwrap()).unwrap()
    };
    recorded("running");
    std::fs::write(root.join("manuscript.md"), "Baseline under study.").unwrap();
    cellix_review::todos::set(root, &task, cellix_review::todos::State::Done).unwrap();
    let science_gate = "Record independent scientific and reproducibility findings.";
    let paper_gate = "Record an independent review of the manuscript and its limitations.";
    let review = |key: &str,
                  who: &str,
                  file: &str,
                  gate: &str,
                  verdict: &str,
                  resolves: Option<&str>| {
        let mut args = vec![
            "harness",
            "review",
            "assign",
            key,
            &task,
            who,
            file,
            "--share-artifact",
            "--gate",
            gate,
        ];
        if let Some(prior) = resolves {
            args.extend(["--resolves", prior]);
        }
        read(&args);
        let invoke = |arguments: Value| assigned_review_rpc(root, home.path(), who, arguments);
        let claim = invoke(json!({"action":"claim","key":key,"claim":"session"}));
        let hash = &claim["structuredContent"]["evidence"]["sha256"];
        assert!(hash.is_string());
        assert_eq!(claim["structuredContent"]["gates"], json!([gate]));
        assert_eq!(claim["structuredContent"]["resolves"], json!(resolves));
        assert_eq!(
            invoke(
                json!({"action":"report","key":key,"claim":"session","evidence_sha256":hash,"verdict":verdict,"finding":"Reviewed the declared fixture against its protocol."})
            )["structuredContent"]["status"],
            "reported"
        );
    };
    let independent = proposal.contract.independent_gates();
    let evidence_path = root.join("checklist.json");
    for row in checklist["criteria"].as_array_mut().unwrap() {
        let criterion = row["requirement"].as_str().unwrap();
        let paper = criterion.contains("manuscript");
        let is_review = independent.contains(criterion);
        row["artifact"] = json!(if paper { "manuscript.md" } else { result });
        row["explanation"] = json!("Checked the supplied fixture and its stated limitations.");
        if is_review {
            row["review"] = json!(if paper { "paper" } else { "science" });
        }
    }
    std::fs::write(&evidence_path, serde_json::to_vec(&checklist).unwrap()).unwrap();
    let accept = ["harness", "accept", &task, "--evidence", "checklist.json"];
    let show = ["harness", "acceptance", "show", &task];
    // An explicitly running fixture cannot establish an executed-result gate.
    assert!(!open(&accept).wait_end().success());
    recorded("completed");
    review(
        "science",
        "scientist",
        result,
        science_gate,
        "reviewed",
        None,
    );
    review(
        "paper",
        "engineer",
        "manuscript.md",
        paper_gate,
        "reviewed",
        None,
    );
    // A positive scientific finding does not cover the separate publication gate.
    assert!(!open(&accept).wait_end().success());
    review(
        "wrong-scope",
        "editor",
        "manuscript.md",
        "Validate the baseline",
        "reviewed",
        None,
    );
    let manuscript = checklist["criteria"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row["review"] == "paper")
        .unwrap();
    manuscript["review"] = json!("wrong-scope");
    std::fs::write(&evidence_path, serde_json::to_vec(&checklist).unwrap()).unwrap();
    assert!(!open(&accept).wait_end().success());
    review(
        "independent-paper",
        "editor",
        "manuscript.md",
        paper_gate,
        "reviewed",
        None,
    );
    let manuscript = checklist["criteria"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row["review"] == "wrong-scope")
        .unwrap();
    manuscript["review"] = json!("independent-paper");
    std::fs::write(&evidence_path, serde_json::to_vec(&checklist).unwrap()).unwrap();
    read(&[
        "harness",
        "review",
        "assign",
        "pending",
        &task,
        "auditor",
        result,
        "--gate",
        science_gate,
    ]);
    assert!(!open(&accept).wait_end().success());
    read(&["harness", "review", "cancel", "pending"]);
    review(
        "objection",
        "replicator",
        result,
        science_gate,
        "changes_requested",
        None,
    );
    assert!(!open(&accept).wait_end().success());
    assert_eq!(read(&show)["status"], "unverified");
    // The correction and its new review must refer to the current bytes.
    std::fs::write(root.join(result),br#"{"status":"finished","metrics":{"recall":0.42},"dataset":"fixture","evaluation_protocol":"corrected fixed split"}"#).unwrap();
    // A positive finding on the revised file cannot implicitly clear an earlier objection.
    review(
        "recheck",
        "replicator",
        result,
        science_gate,
        "reviewed",
        None,
    );
    let science = checklist["criteria"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row["review"] == "science")
        .unwrap();
    science["review"] = json!("recheck");
    std::fs::write(&evidence_path, serde_json::to_vec(&checklist).unwrap()).unwrap();
    assert!(!open(&accept).wait_end().success());
    review(
        "uncertain",
        "replicator",
        result,
        science_gate,
        "inconclusive",
        Some("objection"),
    );
    assert!(!open(&accept).wait_end().success());
    review(
        "resolution",
        "replicator",
        result,
        science_gate,
        "reviewed",
        Some("uncertain"),
    );
    let mut confirm = open(&accept);
    confirm.wait_for("Type accept");
    confirm.send(b"accept\r");
    confirm.wait_exit();
    assert_eq!(read(&show)["status"], "accepted");
    let receipt = read(&show);
    assert_eq!(
        receipt["decision"]["evidence"]["run_sources"][result]
            .as_object()
            .unwrap()
            .len(),
        2
    );
    std::fs::write(
        folder.join("config.json"),
        br#"{"seed":8,"model":"test-fixture"}"#,
    )
    .unwrap();
    assert_eq!(read(&show)["status"], "evidence_changed");
    std::fs::write(folder.join("history.jsonl"), br#"{"status":"finished"}"#).unwrap();
    assert_eq!(read(&show)["status"], "needs_revalidation");
    recorded("failed");
    assert_eq!(read(&show)["status"], "needs_revalidation");
}

#[test]
#[cfg(unix)]
fn restoring_a_strategy_preserves_the_active_contract_and_existing_task_pins() {
    use serde_json::Value;
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let home = tempfile::tempdir().unwrap();
    let open = |args: &[&str]| Screen::start_with(root, args, &[("HOME", home.path())]);
    let read = |args: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .env("HOME", home.path())
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let approve = |objective, lead| {
        let draft = cellix::harness::preview(objective, &[], &[objective], Some(lead)).unwrap();
        std::fs::create_dir_all(root.join(".cellix")).unwrap();
        std::fs::write(
            root.join(cellix::harness::FILE_NAME),
            serde_json::to_vec(&draft).unwrap(),
        )
        .unwrap();
        let mut screen = open(&["harness", "approve"]);
        screen.wait_for("Type approve");
        screen.send(b"approve\r");
        screen.wait_exit();
        read(&["harness", "revisions"])["head"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let earlier = approve("Prototype objective", "codex");
    let active = approve("Accepted production threshold", "claude");
    let pinned =
        cellix_review::todos::add(root, "Measure the customer journey", "you", "you", None, "")
            .unwrap();
    read(&["harness", "pin", &pinned, &active]);
    let args = ["harness", "rollback", earlier.as_str()];
    let preview = read(&["harness", "rollback", &earlier, "--preview"]);
    assert_eq!(preview["changes"]["contract"], serde_json::json!([]));
    assert_eq!(
        preview["proposal"]["contract"]["objective"],
        "Accepted production threshold"
    );
    assert_eq!(preview["proposal"]["strategy"]["preferred_lead"], "codex");
    let mut stale = open(&args);
    stale.wait_for("Type restore");
    let advanced = approve("Current production threshold", "claude");
    stale.send(b"restore\r");
    assert!(!stale.wait_end().success());
    assert_eq!(read(&["harness", "revisions"])["head"], advanced);
    // A user may be preparing a different portable proposal while choosing the
    // active strategy. Restoration works entirely on approved local revisions.
    let path = root.join(cellix::harness::FILE_NAME);
    let portable = std::fs::read(&path).unwrap();
    let restore = || {
        let mut screen = open(&args);
        screen.wait_for("Type restore");
        screen.send(b"restore\r");
        screen.wait_exit();
        read(&["harness", "revisions"])
    };
    let result = restore();
    let id = result["head"].as_str().unwrap();
    assert_ne!(id, earlier);
    assert_ne!(id, advanced);
    let revision = read(&["harness", "revision", id]);
    assert_eq!(
        revision["proposal"]["contract"]["objective"],
        "Current production threshold"
    );
    assert_eq!(revision["strategy_from"], earlier);
    assert_eq!(revision["proposal"]["strategy"]["preferred_lead"], "codex");
    assert_eq!(result["pins"][&pinned], active);
    assert_eq!(restore(), result);
    assert_eq!(std::fs::read(path).unwrap(), portable);
}

#[test]
#[cfg(unix)]
fn activating_a_strategy_candidate_preserves_all_approved_gates_and_rechecks_the_file() {
    use serde_json::Value;
    let project = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let root = project.path();
    let open = |args: &[&str]| Screen::start_with(root, args, &[("HOME", home.path())]);
    let cli = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .env("HOME", home.path())
            .current_dir(root)
            .args(args)
            .output()
            .unwrap()
    };
    let read = |args: &[&str]| {
        let out = cli(args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let original = cellix::harness::preview(
        "Measure serving latency",
        &["production"],
        &["Meet the latency target"],
        Some("claude"),
    )
    .unwrap();
    cellix::harness::save(root, &original).unwrap();
    let mut approve = open(&["harness", "approve"]);
    approve.wait_for("Type approve");
    approve.send(b"approve\r");
    approve.wait_exit();
    let before = read(&["harness", "revisions"]);
    let id = before["head"].as_str().unwrap();
    let path = root.join("candidate.json");
    let store = |objective, modules: &[&str], lead| {
        let p =
            cellix::harness::preview(objective, modules, &["Meet the latency target"], Some(lead))
                .unwrap();
        std::fs::write(&path, serde_json::to_vec(&p).unwrap()).unwrap();
    };
    let args = [
        "harness",
        "activate-strategy",
        "candidate.json",
        "--base",
        id,
    ];
    store("Measure serving latency", &["engineering"], "codex");
    assert!(!open(&args).wait_end().success());
    store("Weakened objective", &["production"], "codex");
    assert!(
        !cli(&[
            "harness",
            "activate-strategy",
            "candidate.json",
            "--preview"
        ])
        .status
        .success()
    );
    store("Measure serving latency", &["production"], "codex");
    let preview = read(&[
        "harness",
        "activate-strategy",
        "candidate.json",
        "--base",
        id,
        "--preview",
    ]);
    assert_eq!(preview["changes"]["contract"], serde_json::json!([]));
    let mut changed = open(&args);
    changed.wait_for("Type activate");
    store("Measure serving latency", &["production"], "other");
    changed.send(b"activate\r");
    assert!(!changed.wait_end().success());
    assert_eq!(read(&["harness", "revisions"]), before);
    store("Measure serving latency", &["production"], "codex");
    let mut valid = open(&args);
    valid.wait_for("Type activate");
    valid.send(b"activate\r");
    valid.wait_exit();
    let after = read(&["harness", "revisions"]);
    let head = after["head"].as_str().unwrap();
    let active = read(&["harness", "revision", head]);
    assert_eq!(
        active["proposal"]["contract"],
        serde_json::to_value(&original.contract).unwrap()
    );
    assert_eq!(active["proposal"]["strategy"]["preferred_lead"], "codex");
    assert!(
        !cli(&[
            "harness",
            "activate-strategy",
            "candidate.json",
            "--base",
            id,
            "--preview"
        ])
        .status
        .success()
    );
}

/// Approving a harness writes a role for its lead and each role its workflow names, in
/// `.cellix/roles`: an independent review's lead, run by the proposed lead's Codex, and its
/// reviewer, by the first provider it prefers that Cellix starts. Approving again writes
/// only what's missing: an edited reviewer stays byte for byte. The real binary's Agents tab
/// then lists both as the project's, under the approved harness.
#[test]
#[cfg(unix)]
fn approving_a_harness_writes_its_roles_and_keeps_edited_ones() {
    let project = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let root = project.path();
    let mut proposal =
        cellix::harness::preview("Correct customer totals", &[], &[], Some("codex")).unwrap();
    cellix::harness::workflow::select(&mut proposal, "independent-review").unwrap();
    let workflow = proposal.strategy.workflow.as_mut().unwrap();
    workflow.roles[1].preferred_providers = vec!["future-runner".into(), "claude".into()];
    cellix::harness::save(root, &proposal).unwrap();
    let approve = || {
        let mut screen =
            Screen::start_with(root, &["harness", "approve"], &[("HOME", home.path())]);
        screen.wait_for("Type approve");
        screen.send(b"approve\r");
        screen.wait_exit();
    };
    approve();
    let revisions = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
        .args(["harness", "revisions"])
        .env("HOME", home.path())
        .current_dir(root)
        .output()
        .unwrap();
    let revisions: serde_json::Value = serde_json::from_slice(&revisions.stdout).unwrap();
    let head = revisions["head"].as_str().unwrap().to_string();
    let roles = root.join(".cellix/roles");
    let lead = std::fs::read_to_string(roles.join("lead.md")).unwrap();
    assert!(lead.starts_with("---\nagent: codex\n"), "{lead}");
    assert!(lead.contains("\nname: Project lead\n"), "{lead}");
    assert!(lead.contains(&format!("revision {head}")), "{lead}");
    assert!(lead.contains("cellix harness done N"), "{lead}");
    let reviewer = std::fs::read_to_string(roles.join("reviewer.md")).unwrap();
    assert!(reviewer.starts_with("---\nagent: claude\n"), "{reviewer}");
    assert!(reviewer.contains("\nname: Reviewer\n"), "{reviewer}");
    assert!(reviewer.contains("- review (after implement, when implement reports)"));
    assert!(
        !reviewer.contains("Correct customer totals"),
        "no task text"
    );

    // Edited, and the lead's file gone: approving again brings back only the lead's.
    let edited = "---\nagent: codex\nname: Reviewer\n---\nReview it my way.\n";
    std::fs::write(roles.join("reviewer.md"), edited).unwrap();
    std::fs::remove_file(roles.join("lead.md")).unwrap();
    approve();
    assert_eq!(
        std::fs::read(roles.join("reviewer.md")).unwrap(),
        edited.as_bytes()
    );
    assert_eq!(
        std::fs::read_to_string(roles.join("lead.md")).unwrap(),
        lead
    );

    // The Agents tab lists them, the project's own, under the approved harness.
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let env = [("HOME", home.path()), ("XDG_CACHE_HOME", cache.path())];
    let mut screen = Screen::start_with(root, &[], &env);
    screen.wait_for(".cellix");
    screen.send(b"\x1b[112;6u");
    screen.wait_for("Type to search");
    screen.send(b"List Agents");
    screen.wait_for("Agent: List Agents");
    std::thread::sleep(Duration::from_millis(200));
    screen.send(b"\r");
    screen.wait_gone("Type to search");
    screen.wait_for("Lead + reviewer");
    screen.wait_for("Project lead");
    screen.wait_for("this project");
}

#[test]
#[cfg(unix)]
fn workflow_stages_follow_pinned_evidence_and_scoped_review_findings_across_restart() {
    use serde_json::{Value, json};
    let project = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let root = project.path();
    let open = |args: &[&str]| Screen::start_with(root, args, &[("HOME", home.path())]);
    let read = |args: &[&str]| {
        let r = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(args)
            .env("HOME", home.path())
            .current_dir(root)
            .output()
            .unwrap();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        serde_json::from_slice::<Value>(&r.stdout).unwrap()
    };
    let mut proposal = cellix::harness::preview("Correct customer totals", &[], &[], None).unwrap();
    cellix::harness::workflow::select(&mut proposal, "independent-review").unwrap();
    cellix::harness::save(root, &proposal).unwrap();
    let mut approve = open(&["harness", "approve"]);
    approve.wait_for("Type approve");
    approve.send(b"approve\r");
    approve.wait_exit();
    let revisions = read(&["harness", "revisions"]);
    let rev = revisions["head"].as_str().unwrap();
    let add = |outcome: &str| {
        let id = cellix_review::todos::add(root, outcome, "you", "you", None, "").unwrap();
        read(&["harness", "pin", &id, rev]);
        id
    };
    let parent = add("Deliver correct totals");
    let implement = add("Implement the correction");
    let review = add("Check reported totals");
    let fix = add("Resolve reported discrepancies");
    for (stage, task) in [
        ("implement", &implement),
        ("review", &review),
        ("remediate", &fix),
    ] {
        let mut screen = open(&["harness", "workflow", "link", &parent, stage, task]);
        screen.wait_for("Type link");
        screen.send(b"link\r");
        screen.wait_exit();
    }
    let status = |key: &str| {
        let plan = read(&["harness", "workflow", "show", &parent]);
        plan["stages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["stage"] == key)
            .unwrap()
            .clone()
    };
    assert_eq!(status("implement")["state"], "ready");
    assert_eq!(status("review")["state"], "waiting_for_dependency");
    let accept = |task: &str| {
        let mut form = read(&["harness", "acceptance", "checklist", task]);
        for row in form["criteria"].as_array_mut().unwrap() {
            row["artifact"] = json!("checks.txt");
            row["explanation"] = json!("The fixture totals matched the validation record.");
        }
        std::fs::write(
            root.join("criteria.json"),
            serde_json::to_vec(&form).unwrap(),
        )
        .unwrap();
        let mut screen = open(&["harness", "accept", task, "--evidence", "criteria.json"]);
        screen.wait_for("Type accept");
        screen.send(b"accept\r");
        screen.wait_exit();
    };
    cellix_review::todos::set(root, &implement, cellix_review::todos::State::Done).unwrap();
    assert_eq!(status("review")["state"], "waiting_for_dependency");
    std::fs::write(
        root.join("checks.txt"),
        "Matched the source totals for the fixture.",
    )
    .unwrap();
    accept(&implement);
    assert_eq!(status("review")["state"], "ready");
    read(&[
        "harness",
        "review",
        "assign",
        "finding",
        &review,
        "reviewer",
        "checks.txt",
    ]);
    let claim = assigned_review_rpc(
        root,
        home.path(),
        "reviewer",
        json!({"action":"claim","key":"finding","claim":"session"}),
    );
    let hash = &claim["structuredContent"]["evidence"]["sha256"];
    let result = assigned_review_rpc(
        root,
        home.path(),
        "reviewer",
        json!({"action":"report","key":"finding","claim":"session","verdict":"changes_requested","finding":"The negative total still needs validation.","evidence_sha256":hash}),
    );
    assert_ne!(result["isError"], true, "{result}");
    assert_eq!(status("review")["source"], "finding");
    assert_eq!(status("remediate")["state"], "ready");
    assert_eq!(status("remediate")["attempt_limit"], 2);
    std::fs::write(
        root.join("checks.txt"),
        "The underlying measurements changed.",
    )
    .unwrap();
    assert_eq!(status("implement")["state"], "ready");
    assert_eq!(status("remediate")["state"], "waiting_for_dependency");
}

#[test]
#[cfg(unix)]
fn native_session_start_receives_the_approved_context_only_in_its_own_workspace() {
    use serde_json::{Value, json};
    use std::process::{Command, Stdio};
    let project = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let root = project.path();
    let bin = env!("CARGO_BIN_EXE_cellix");
    let draft = cellix::harness::preview(
        "Review the dashboard in the actual application",
        &["ui"],
        &["Check keyboard focus"],
        None,
    )
    .unwrap();
    cellix::harness::save(root, &draft).unwrap();
    let event_for = |agent: &str, location: &Path, name: Option<&str>, marker: Option<&str>| {
        let mut cmd = Command::new(bin);
        cmd.env("HOME", home.path())
            .env_remove(cellix_agent::team::NAME_VAR)
            .current_dir(root)
            .args(["hook", "--agent", agent, "session-start"]);
        cmd.env_remove("CELLIX_HARNESS_REVISION");
        if let Some(id) = marker {
            cmd.env("CELLIX_HARNESS_REVISION", id);
        }
        if let Some(name) = name {
            cmd.env(cellix_agent::team::NAME_VAR, name);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        writeln!(
            child.stdin.take().unwrap(),
            "{}",
            json!({"cwd":location,"session_id":"fixture-session"})
        )
        .unwrap();
        let reply = child.wait_with_output().unwrap();
        assert!(reply.status.success());
        if reply.stdout.is_empty() {
            return String::new();
        }
        let payload: Value = serde_json::from_slice(&reply.stdout).unwrap();
        payload["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap_or("")
            .to_owned()
    };
    let event = |agent, location, name| event_for(agent, location, name, None);
    assert!(!event("Codex", root, Some("lead")).contains("approved_revision"));
    let mut approve = Screen::start_with(root, &["harness", "approve"], &[("HOME", home.path())]);
    approve.wait_for("Type approve");
    approve.send(b"approve\r");
    approve.wait_exit();
    let changed = cellix::harness::preview("Draft for later", &[], &[], None).unwrap();
    std::fs::create_dir_all(root.join(".cellix")).unwrap();
    std::fs::write(
        root.join(cellix::harness::FILE_NAME),
        serde_json::to_vec(&changed).unwrap(),
    )
    .unwrap();
    for agent in ["Claude Code", "Codex", "Gemini"] {
        let context = event(agent, root, Some("lead"));
        assert!(context.contains("Review the dashboard in the actual application"));
        assert!(context.contains("approved_revision"));
        assert!(!context.contains("Draft for later"));
        assert!(context.contains("cellix harness brief TODO_ID"));
    }
    assert!(!event("Codex", other.path(), Some("lead")).contains("approved_revision"));
    assert!(!event("Codex", root, None).contains("approved_revision"));
    assert!(!event("Kiro", root, Some("lead")).contains("approved_revision"));
    let history = std::process::Command::new(bin)
        .env("HOME", home.path())
        .current_dir(root)
        .args(["harness", "revisions"])
        .output()
        .unwrap();
    let history: Value = serde_json::from_slice(&history.stdout).unwrap();
    let first = history["head"].as_str().unwrap();
    let reserved = format!("harness-lead-{}", &first[..12]);
    let task =
        cellix_review::todos::add(root, "Review keyboard focus", "lead", "lead", None, "").unwrap();
    let pin = Command::new(bin)
        .env("HOME", home.path())
        .current_dir(root)
        .args(["harness", "pin", &task, first])
        .output()
        .unwrap();
    assert!(
        pin.status.success(),
        "{}",
        String::from_utf8_lossy(&pin.stderr)
    );
    let mut approve = Screen::start_with(root, &["harness", "approve"], &[("HOME", home.path())]);
    approve.wait_for("Type approve");
    approve.send(b"approve\r");
    approve.wait_exit();
    let current = event("Codex", root, Some("lead"));
    assert!(current.contains("Draft for later") && current.contains(r#""pinned_work_items":0"#));
    let prior = event_for("Codex", root, Some(&reserved), Some(first));
    assert!(
        prior.contains(first) && prior.contains("Review the dashboard in the actual application")
    );
    assert!(!prior.contains("Draft for later") && prior.contains(r#""pinned_work_items":1"#));
    let unknown = format!(
        "{}{}",
        &first[..63],
        if first.ends_with('0') { "1" } else { "0" }
    );
    for id in [
        Some(unknown.as_str()),
        None,
        Some("unknown"),
        Some("0000000000000000000000000000000000000000000000000000000000000000"),
    ] {
        let brief = event_for("Codex", root, Some(&reserved), id);
        assert!(brief.contains("recorded lead revision is unavailable"));
        assert!(!brief.contains("Draft for later") && !brief.contains("approved_revision"));
    }
}

#[test]
#[cfg(unix)]
fn revision_evaluation_links_repeated_review_findings_without_counting_task_activity_as_acceptance()
{
    use serde_json::{Value, json};
    let project = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let root = project.path();
    let cli = |args: &[&str]| {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .env("HOME", home.path())
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let gate = "Keyboard selection preserves focus";
    let approve = |lead: &str| {
        let p = cellix::harness::preview("Correct keyboard navigation", &[], &[gate], Some(lead))
            .unwrap();
        std::fs::create_dir_all(root.join(".cellix")).unwrap();
        std::fs::write(
            root.join(cellix::harness::FILE_NAME),
            serde_json::to_vec(&p).unwrap(),
        )
        .unwrap();
        let mut screen =
            Screen::start_with(root, &["harness", "approve"], &[("HOME", home.path())]);
        screen.wait_for("Type approve");
        screen.send(b"approve\r");
        screen.wait_exit();
        cli(&["harness", "revisions"])["head"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let revision = approve("codex");
    let file = "focus.txt";
    std::fs::write(root.join(file), "Focus left the list after selection.").unwrap();
    for (index, key) in ["first", "second"].into_iter().enumerate() {
        let task =
            cellix_review::todos::add(root, key, "implementer", "implementer", None, "").unwrap();
        cli(&["harness", "pin", &task, &revision]);
        cellix_review::todos::set(root, &task, cellix_review::todos::State::Done).unwrap();
        cli(&[
            "harness", "review", "assign", key, &task, "qa", file, "--gate", gate,
        ]);
        let invoke = |args: Value| assigned_review_rpc(root, home.path(), "qa", args);
        let claim = invoke(json!({"action":"claim","key":key,"claim":"local"}));
        let hash = claim["structuredContent"]["evidence"]["sha256"].clone();
        assert!(hash.is_string());
        assert_eq!(
            invoke(
                json!({"action":"report","key":key,"claim":"local","verdict":"changes_requested","finding":"Focus did not return to the selected item.","evidence_sha256":hash})
            )["structuredContent"]["status"],
            "reported"
        );
        let report = cli(&["harness", "evaluate"]);
        assert_eq!(report["pinned_tasks"], index + 1);
        assert_eq!(report["reviews"]["changes_requested"], index + 1);
        assert_eq!(report["workloads_with_recorded_acceptance"], 0);
        assert_eq!(report["recommendations"].as_array().unwrap().len(), index);
        assert!(report["paid_cost_per_accepted_outcome"].is_null());
    }
    let brief = || cli(&["compass", "brief", ".", "--json"])["brief"].clone();
    let repeated = |brief: &Value| {
        brief["recommendations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["title"] == "Investigate a repeated review finding")
            .cloned()
    };
    let observed = brief();
    let guidance = repeated(&observed).unwrap();
    assert_eq!(guidance["evidence"], json!([file]));
    let reason = guidance["reason"].as_str().unwrap();
    for witness in [gate, &revision[..12], "2 separate tasks", "first, second"] {
        assert!(reason.contains(witness), "{reason}");
    }
    let report = cli(&["harness", "evaluate", &revision]);
    assert_eq!(report["recommendations"][0]["gate"], gate);
    assert_eq!(
        report["recommendations"][0]["reviews"],
        json!(["first", "second"])
    );
    assert_ne!(approve("claude"), revision);
    assert!(repeated(&brief()).is_none());
    assert_eq!(cli(&["harness", "evaluate"])["pinned_tasks"], 0);
    assert_eq!(cli(&["harness", "evaluate", &revision]), report);
}

#[test]
#[cfg(unix)]
fn an_mcp_client_reads_the_approved_contract_and_only_its_granted_tools() {
    use serde_json::{Value, json};
    use std::process::{Command, Stdio};
    let project = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let root = project.path();
    let proposal = cellix::harness::preview(
        "Approved objective",
        &[],
        &["Verify the customer journey"],
        None,
    )
    .unwrap();
    cellix::harness::save(root, &proposal).unwrap();
    let mut approve = Screen::start_with(root, &["harness", "approve"], &[("HOME", home.path())]);
    approve.wait_for("Type approve");
    approve.send(b"approve\r");
    approve.wait_exit();
    let later = cellix::harness::preview("Unapproved secret draft", &[], &[], None).unwrap();
    std::fs::create_dir_all(root.join(".cellix")).unwrap();
    std::fs::write(
        root.join(cellix::harness::FILE_NAME),
        serde_json::to_vec(&later).unwrap(),
    )
    .unwrap();
    let exchange = |flags: &[&str]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_cellix"))
            .env("HOME", home.path())
            .args(["mcp", "serve", "--workspace"])
            .arg(root)
            .args(flags)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        for msg in [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"fixture","version":"1"}}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":2,"method":"resources/read","params":{"uri":"cellix://workspace/harness"}}),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/list","params":{}}),
            json!({"jsonrpc":"2.0","id":4,"method":"resources/read","params":{"uri":"cellix://workspace/harness-preview"}}),
        ] {
            writeln!(input, "{msg}").unwrap();
        }
        drop(input);
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>()
    };
    let restricted = exchange(&[]);
    assert!(restricted[1]["error"].is_object());
    assert!(restricted[2]["error"].is_object());
    let active = exchange(&[
        "--share-harness",
        "--allow-work-requests",
        "qa",
        "--allow-reviews",
        "qa",
    ]);
    let contract: Value =
        serde_json::from_str(active[1]["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(contract["revision"].as_str().unwrap().len(), 64);
    assert_eq!(contract["contract"]["objective"], "Approved objective");
    assert_eq!(
        contract["contract"]["acceptance_criteria"][0],
        "Verify the customer journey"
    );
    assert!(active[3]["error"].is_object());
    assert!(
        !serde_json::to_string(&active)
            .unwrap()
            .contains("Unapproved secret draft")
    );
    let names = active[2]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(names, ["request_work", "work_status", "review_assignment"]);
    assert!(
        !Command::new(env!("CARGO_BIN_EXE_cellix"))
            .env("HOME", home.path())
            .args(["mcp", "config", "qa", "--workspace"])
            .arg(root)
            .args([
                "--allow-work-requests",
                "qa",
                "--allow-reviews",
                "different"
            ])
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[test]
#[cfg(unix)]
fn accepting_a_visual_journey_requires_a_decodable_workspace_capture() {
    use cellix_render::{Grid, Rasterizer, SoftwareRasterizer};
    use serde_json::{Value, json};
    let project = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let root = project.path();
    let proposal = cellix::harness::preview("Review the To-dos page", &["ui"], &[], None).unwrap();
    let visual = proposal.contract.rendered_gates();
    assert_eq!(visual.len(), 1);
    cellix::harness::save(root, &proposal).unwrap();
    let open = |args: &[&str]| Screen::start_with(root, args, &[("HOME", home.path())]);
    let read = |args: &[&str]| {
        let o = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(args)
            .env("HOME", home.path())
            .current_dir(root)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        serde_json::from_slice::<Value>(&o.stdout).unwrap()
    };
    let mut approve = open(&["harness", "approve"]);
    approve.wait_for("Type approve");
    approve.send(b"approve\r");
    approve.wait_exit();
    let head = read(&["harness", "revisions"]);
    let id = cellix_review::todos::add(
        root,
        "Inspect the narrow To-dos view",
        "developer",
        "developer",
        None,
        "",
    )
    .unwrap();
    read(&["harness", "pin", &id, head["head"].as_str().unwrap()]);
    let mut checklist = read(&["harness", "acceptance", "checklist", &id]);
    for row in checklist["criteria"].as_array_mut().unwrap() {
        let capture = visual.contains(row["requirement"].as_str().unwrap());
        row["artifact"] = json!(if capture {
            "journey.png"
        } else {
            "observation.txt"
        });
        row["explanation"] = json!(if capture {
            "Opened To-dos on a narrow grid and captured its rendered state."
        } else {
            "Fixture operator recorded the journey observation."
        });
    }
    std::fs::write(
        root.join("evidence.json"),
        serde_json::to_vec(&checklist).unwrap(),
    )
    .unwrap();
    std::fs::write(
        root.join("observation.txt"),
        "To-dos was opened on the narrow grid.",
    )
    .unwrap();
    cellix_review::todos::set(root, &id, cellix_review::todos::State::Done).unwrap();
    let path = root.join("journey.png");
    let accept = ["harness", "accept", &id, "--evidence", "evidence.json"];
    std::fs::write(&path, "Agent reports the view looks good").unwrap();
    assert!(!open(&accept).wait_end().success());
    // Exercise the same App, Grid and software rasterizer as harness/x snapshot.
    let mut app = cellix::App::new(root.to_owned(), (64, 18));
    app.run(cellix_input::Command::ShowTodos);
    let mut grid = Grid::new(64, 18, app.background());
    app.draw(&mut grid);
    let mut rasterizer = SoftwareRasterizer::new(9, 18).unwrap();
    let pixels = (0..grid.height())
        .flat_map(|row| rasterizer.row(&grid, row).rgb)
        .collect::<Vec<_>>();
    image::save_buffer(&path, &pixels, 64 * 9, 18 * 18, image::ColorType::Rgb8).unwrap();
    let mut confirm = open(&accept);
    confirm.wait_for("Type accept");
    confirm.send(b"accept\r");
    confirm.wait_exit();
    let status = ["harness", "acceptance", "show", &id];
    assert_eq!(read(&status)["status"], "accepted");
    let bytes = std::fs::read(&path).unwrap();
    std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
    assert_eq!(read(&status)["status"], "needs_revalidation");
}

#[test]
#[cfg(unix)]
fn reported_exhaustion_uses_only_an_approved_available_fallback_and_never_redispatches_work() {
    use serde_json::{Value, json};
    let project = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let root = project.path();
    let open = |args: &[&str]| Screen::start_with(root, args, &[("HOME", home.path())]);
    let read = |key: Option<&str>| {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"));
        cmd.current_dir(root)
            .env("HOME", home.path())
            .args(["harness", "leadership"]);
        if let Some(key) = key {
            cmd.arg(key);
        }
        let output = cmd.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let p = cellix::harness::preview(
        "Continue existing evidence collection",
        &[],
        &[],
        Some("claude"),
    )
    .unwrap();
    let mut document = serde_json::to_value(p).unwrap();
    document["strategy"]["fallback_leads"] = json!(["future", "codex", "claude"]);
    let proposal = cellix::harness::parse(&serde_json::to_vec(&document).unwrap()).unwrap();
    cellix::harness::save(root, &proposal).unwrap();
    let mut approve = open(&["harness", "approve"]);
    approve.wait_for("Type approve");
    approve.send(b"approve\r");
    approve.wait_exit();
    let initial = read(None);
    let revision = initial["approved_revision"].as_str().unwrap();
    let task =
        cellix_review::todos::add(root, "Record held-out measurements", "you", "you", None, "")
            .unwrap();
    let notify = |op, sequence, key, provider, detail: &[&str]| {
        let mut args = vec!["harness", op, sequence, revision, key, provider];
        args.extend_from_slice(detail);
        let mut s = open(&args);
        s.wait_for("Type confirm");
        s.send(b"confirm\r");
        s.wait_exit();
    };
    notify("transfer", "0", "start", "claude", &["Project lead"]);
    notify(
        "availability",
        "1",
        "codex-ready",
        "codex",
        &["available", "Operator observed session"],
    );
    notify(
        "incident",
        "2",
        "model-window",
        "claude",
        &["model-limit", "One model reports a limit"],
    );
    assert_eq!(read(None)["coordination"]["lead"], "claude");
    notify(
        "incident",
        "3",
        "delivery",
        "claude",
        &["unknown-execution", "Worker delivery unclear"],
    );
    assert!(read(Some("delivery"))["handoff"].is_null());
    let observe_limit = || {
        notify(
            "incident",
            "4",
            "capacity",
            "claude",
            &[
                "subscription-exhausted",
                "Simulated full subscription exhaustion",
            ],
        )
    };
    observe_limit();
    let receipt = read(Some("capacity"));
    assert_eq!(receipt["automatic_successor"], "codex");
    assert_eq!(receipt["handoff"]["work"][0]["id"], task);
    assert_eq!(receipt["dispatch_allowed"], false);
    assert_eq!(
        read(None)["coordination"]["availability"]["claude"],
        "unavailable"
    );
    observe_limit();
    assert_eq!(read(Some("capacity")), receipt);
    assert_eq!(read(None)["coordination"]["sequence"], 5);
    notify(
        "availability",
        "5",
        "claude-back",
        "claude",
        &["available", "Subscription window reset"],
    );
    assert_eq!(read(None)["coordination"]["lead"], "codex");
    notify(
        "incident",
        "6",
        "codex-out",
        "codex",
        &["provider-outage", "Simulated confirmed outage"],
    );
    assert_eq!(read(Some("codex-out"))["automatic_successor"], "claude");
    assert_eq!(cellix_review::todos::list(root).len(), 1);
    document["strategy"]["fallback_leads"] = json!(["claude", "claude"]);
    assert!(cellix::harness::parse(&serde_json::to_vec(&document).unwrap()).is_err());
}

/// Real held PTYs, broker and operator terminals. The programs in the two PTYs
/// are deterministic shell fixtures standing in for already-running providers.
#[test]
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn native_workers_pull_pinned_work_in_both_directions_without_replaying_a_lost_offer() {
    use cellix::hold::{self, Held, Job, Member};
    use serde_json::Value;
    use std::io::Write;
    use std::process::{Child, Command, Stdio};
    struct Broker(Child);
    impl Drop for Broker {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    struct Worker(Held);
    impl Drop for Worker {
        fn drop(&mut self) {
            self.0.kill();
        }
    }
    let project = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(project.path()).unwrap();
    let home = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let env = [("HOME", home.path()), ("XDG_CACHE_HOME", cache.path())];
    let bin = env!("CARGO_BIN_EXE_cellix");
    let launch = || {
        Broker(
            Command::new(bin)
                .arg("workspace-broker")
                .arg(&root)
                .envs(env)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        )
    };
    let cli = |args: &[&str]| {
        Command::new(bin)
            .arg("harness")
            .args(args)
            .envs(env)
            .env("CELLIX_NAME", "fake-codex")
            .current_dir(&root)
            .output()
            .unwrap()
    };
    let json = |args: &[&str]| {
        let out = cli(args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let confirm = |args: &[&str], word: &str| {
        let mut words = vec!["harness"];
        words.extend_from_slice(args);
        let mut screen = Screen::start_with(&root, &words, &env);
        screen.wait_for(&format!("Type {word}"));
        screen.send(format!("{word}\r").as_bytes());
        screen.wait_exit();
    };
    let proposal =
        cellix::harness::preview("Measure the baseline", &[], &["Measured run"], None).unwrap();
    cellix::harness::save(&root, &proposal).unwrap();
    confirm(&["approve"], "approve");
    let history = json(&["revisions"]);
    let rev = history["head"].as_str().unwrap();
    let start = |kind: &str| {
        let name = format!("fake-{kind}");
        let cache_dir = cache
            .path()
            .join("cellix/sessions")
            .join(hold::folder_of(&root).file_name().unwrap());
        // Write the result atomically so the observer never reads a partial reply.
        let script = r#"while read -r action task tag; do
          if [ "$action" = inbox ]; then set -- inbox; else set -- "$action" "$task" 1; fi
          if [ "$action" = finish ] && [ "$received" = "$task" ]; then
              awk '{hits += $1} END {printf "hits=%d total=%d rate=%.2f", hits, NR, hits/NR}' fixture-judgements.txt > "baseline-$task.txt"
              set -- "$@" --summary "Measured held-out baseline" --artifact "baseline-$task.txt"
          fi
          "$CELLIX_FIXTURE_PROGRAM" harness native "$@" > "$tag.tmp" 2> "$tag.err"
          status=$?
          if [ "$action" = pull ] && [ "$status" = 0 ] && grep -q '"handoff"' "$tag.tmp"; then received=$task; fi
          echo "$status" > "$tag.code"
          mv "$tag.tmp" "$tag.json"
        done"#;
        Worker(
            hold::start(
                Path::new(bin),
                &cache_dir,
                &Job {
                    name: name.clone(),
                    argv: vec!["/bin/sh".into(), "-c".into(), script.into()],
                    env: vec![
                        format!("HOME={}", home.path().display()),
                        format!("XDG_CACHE_HOME={}", cache.path().display()),
                        format!("CELLIX_FIXTURE_PROGRAM={bin}"),
                        "LC_ALL=C".into(),
                    ],
                    folder: root.clone(),
                    size: (80, 24),
                    pixels: (0, 0),
                    member: Some(Member {
                        name,
                        kind: kind.into(),
                        parent: None,
                        outlive: true,
                        away: None,
                        role: None,
                        parent_key: None,
                        formerly: Vec::new(),
                        under: None,
                        lead: Default::default(),
                    }),
                },
            )
            .unwrap(),
        )
    };
    std::fs::write(root.join("fixture-judgements.txt"), b"1\n1\n0\n1\n").unwrap();
    let claude = start("claude");
    let codex = start("codex");
    let mut broker = launch();
    let wait = || {
        let deadline = Instant::now() + WAIT;
        while !cli(&["leadership", "--broker"]).status.success() {
            assert!(Instant::now() < deadline, "workspace broker did not start");
            std::thread::sleep(Duration::from_millis(25));
        }
    };
    wait();
    let action = |worker: &Worker, op: &str, task: &str, tag: &str, expected: bool| {
        writeln!(worker.0.keys().unwrap(), "{op} {task} {tag}").unwrap();
        let reply = root.join(format!("{tag}.json"));
        let deadline = Instant::now() + WAIT;
        while !reply.is_file() {
            assert!(Instant::now() < deadline, "{tag} did not return");
            std::thread::sleep(Duration::from_millis(30));
        }
        let err = std::fs::read_to_string(root.join(format!("{tag}.err"))).unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join(format!("{tag}.code")))
                .unwrap()
                .trim()
                == "0",
            expected,
            "{err}"
        );
        if expected {
            serde_json::from_slice::<Value>(&std::fs::read(reply).unwrap()).unwrap()
        } else {
            Value::Null
        }
    };
    for (seq, lead, worker, leader_session, worker_session) in [
        ("0", "claude", "codex", &claude, &codex),
        ("1", "codex", "claude", &codex, &claude),
    ] {
        let task = if seq == "0" {
            "brief-baseline".to_owned()
        } else {
            // The native To-do ID of a scoped external request can exceed
            // the maximum length of an individual provider registry ID.
            format!("mcp.{}.{}", "a".repeat(64), "b".repeat(64))
        };
        let other =
            cellix_review::todos::add(&root, "Another work package", "you", "you", None, "")
                .unwrap();
        cellix_review::todos::add_as(
            &root,
            &task,
            cellix_review::todos::New {
                text: "Measure the held-out baseline",
                owner: "you",
                source: "you",
                parent: None,
                active: "",
                description: "Use recorded data",
                comment: None,
                priority: cellix_review::todos::Priority::default(),
            },
        )
        .unwrap();
        json(&["pin", &task, rev]);
        json(&["pin", &other, rev]);
        confirm(
            &[
                "transfer",
                seq,
                rev,
                &format!("move-{seq}"),
                lead,
                "Operator selected the live session",
            ],
            "confirm",
        );
        let leader = format!("fake-{lead}");
        let worker = format!("fake-{worker}");
        let bind = [
            "native",
            "bind",
            &task,
            &leader,
            &worker,
            "--requires",
            "coding",
            "--capable",
            "coding",
        ];
        // No named capability or current acceptance for the claimed dependency.
        for flags in [["--requires", "gpu"], ["--depends", &other]] {
            let denied = cli(&[
                "native", "bind", &task, &leader, &worker, flags[0], flags[1],
            ]);
            assert!(!denied.status.success());
            let err = String::from_utf8_lossy(&denied.stderr);
            assert!(
                err.contains("capability") || err.contains("dependency"),
                "{err}"
            );
        }
        confirm(&bind, "confirm");
        confirm(&bind, "confirm");
        assert!(!cli(&["native", "inbox"]).status.success());
        let next = action(
            leader_session,
            "inbox",
            "unused",
            &format!("lead-inbox-{seq}"),
            true,
        );
        assert_eq!(next["tasks"][0]["next"], "delegate");
        assert_eq!(next["tasks"][0]["task"], task);
        assert_eq!(next["tasks"][0]["attempt"], 1);
        assert!(next["tasks"][0].get("handoff").is_none());
        let stored = json(&["native", "show", &task]);
        assert_eq!(stored["attempt"], 1);
        assert_eq!(
            stored["worker"]["provider"],
            worker.trim_start_matches("fake-")
        );
        assert!(
            !cli(&["native", "pull", &task, "1"]).status.success(),
            "an unbound process claimed native identity"
        );
        let mut competing = Screen::start_with(
            &root,
            &["harness", "native", "bind", &other, &leader, &worker],
            &env,
        );
        competing.wait_for("Type confirm");
        competing.send(b"confirm\r");
        assert!(!competing.wait_end().success());
        action(
            worker_session,
            "delegate",
            &task,
            &format!("wrong-{seq}"),
            false,
        );
        action(
            leader_session,
            "delegate",
            &task,
            &format!("delegated-{seq}"),
            true,
        );
        let pause = |phase: &str| {
            let id = format!("pause-{phase}-{seq}");
            json(&["pause", &id, "Operator is checking the work"]);
            id
        };
        let resume = |id: &str| {
            let mut screen = Screen::start_with(
                &root,
                &[
                    "harness",
                    "resume",
                    id,
                    &format!("resume-{id}"),
                    "Operator checked the work",
                ],
                &env,
            );
            screen.wait_exit();
        };
        let next = action(
            worker_session,
            "inbox",
            "unused",
            &format!("worker-inbox-{seq}"),
            true,
        );
        assert_eq!(next["tasks"][0]["next"], "pull");
        let first_pause = pause("delegated");
        action(
            worker_session,
            "pull",
            &task,
            &format!("paused-{seq}"),
            false,
        );
        assert_eq!(json(&["native", "show", &task])["state"], "delegated");
        resume(&first_pause);
        let received = action(worker_session, "pull", &task, &format!("first-{seq}"), true);
        assert_eq!(received["handoff"]["task"], task);
        assert_eq!(received["handoff"]["revision"], rev);
        assert_eq!(
            received["handoff"]["outcome"],
            "Measure the held-out baseline"
        );
        drop(broker);
        broker = launch();
        wait();
        let second_pause = pause("offered");
        let retry = action(worker_session, "pull", &task, &format!("retry-{seq}"), true);
        assert_eq!(retry["delivery"], "offered");
        assert!(retry.get("handoff").is_none());
        action(worker_session, "ack", &task, &format!("ack-{seq}"), true);
        let report = action(
            worker_session,
            "finish",
            &task,
            &format!("finish-{seq}"),
            true,
        );
        assert_eq!(report["todo_update"], "leaf_completion_recorded");
        assert_eq!(
            cellix_review::todos::find(&cellix_review::todos::list(&root), &task)
                .unwrap()
                .state,
            cellix_review::todos::State::Done
        );
        assert_eq!(json(&["native", "show", &task])["state"], "reported");
        assert_eq!(json(&["acceptance", "show", &task])["status"], "unverified");
        resume(&second_pause);
        let artifact = format!("baseline-{task}.txt");
        assert_eq!(
            std::fs::read_to_string(root.join(&artifact)).unwrap(),
            "hits=3 total=4 rate=0.75"
        );
        let mut rows = json(&["acceptance", "checklist", &task]);
        for row in rows["criteria"].as_array_mut().unwrap() {
            row["artifact"] = serde_json::json!(artifact);
            row["explanation"] = serde_json::json!("Checked measured fixture output.");
        }
        if seq == "1" {
            // Previous acceptance becomes stale on reopening the same native
            // work item. A second attempt still needs explicit reconciliation.
            std::fs::write(
                root.join("measured.json"),
                serde_json::to_vec(&rows).unwrap(),
            )
            .unwrap();
            confirm(&["accept", &task, "--evidence", "measured.json"], "accept");
            assert_eq!(json(&["acceptance", "show", &task])["status"], "accepted");
            let dependent = [
                "native",
                "bind",
                &other,
                &leader,
                &worker,
                "--depends",
                &task,
            ];
            confirm(&dependent, "confirm");
            std::fs::write(root.join(&artifact), "changed evidence").unwrap();
            assert!(
                json(&["native", "show", &other])["blocker"]
                    .as_str()
                    .unwrap()
                    .contains("dependency")
            );
            confirm(
                &[
                    "native",
                    "reconcile",
                    &other,
                    "Evidence changed before delegation",
                ],
                "confirm",
            );
        }
        cellix_review::todos::set(&root, &task, cellix_review::todos::State::Doing).unwrap();
        assert_eq!(
            json(&["native", "sync-todo", &task, "1"])["todo_update"],
            "leaf_completion_recorded"
        );
        assert_eq!(
            cellix_review::todos::find(&cellix_review::todos::list(&root), &task)
                .unwrap()
                .state,
            cellix_review::todos::State::Doing
        );
        confirm(
            &[
                "native",
                "reconcile",
                &task,
                "Operator inspected checkout and requested another measurement",
            ],
            "confirm",
        );
        let retired = json(&["native", "show", &task]);
        assert!(
            retired["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["state"] == "reported")
        );
        confirm(&bind, "confirm");
        assert_eq!(json(&["native", "show", &task])["attempt"], 2);
        action(
            worker_session,
            "pull",
            &task,
            &format!("stale-{seq}"),
            false,
        );
        confirm(
            &[
                "native",
                "reconcile",
                &task,
                "Owner confirmed no delivery on this attempt",
            ],
            "confirm",
        );
    }
    // A configured stdio lead can delegate through precisely the same binding to
    // the real held native worker process. The provider itself is a stand-in.
    confirm(
        &[
            "external",
            "authorize",
            "stdio-lead",
            "desktop",
            "codex",
            "lead",
        ],
        "confirm",
    );
    let credential = std::fs::read_dir(home.path().join(".config/cellix/harness-revisions"))
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|p| p.extension().is_some_and(|x| x == "key"))
        .unwrap();
    let mut desktop = AssignedClient::start(
        &root,
        home.path(),
        &dunce::canonicalize(credential).unwrap(),
    );
    let mixed =
        cellix_review::todos::add(&root, "Score the held-out baseline", "you", "you", None, "")
            .unwrap();
    json(&["pin", &mixed, rev]);
    confirm(
        &[
            "assignment",
            "bind",
            &mixed,
            "grant:stdio-lead",
            "fake-claude",
        ],
        "confirm",
    );
    let next = desktop.call(serde_json::json!({"operation":"inbox"}));
    assert_eq!(next["structuredContent"]["tasks"][0]["task"], mixed);
    let delivered = desktop
        .call(serde_json::json!({"operation":"step","action":"delegate","task":mixed,"attempt":1}));
    assert_eq!(delivered["structuredContent"]["delivery"], "delegated");
    assert_eq!(
        action(&claude, "pull", &mixed, "mixed-pull", true)["handoff"]["task"],
        mixed
    );
    action(&claude, "ack", &mixed, "mixed-ack", true);
    let child = cellix_review::todos::add(
        &root,
        "Independent child task",
        "you",
        "you",
        Some(&mixed),
        "",
    )
    .unwrap();
    let reported = action(&claude, "finish", &mixed, "mixed-finish", true);
    assert_eq!(reported["todo_update"], "group_has_children");
    assert_eq!(
        cellix_review::todos::find(&cellix_review::todos::list(&root), &child)
            .unwrap()
            .state,
        cellix_review::todos::State::Todo
    );
    let result = desktop.call(serde_json::json!({"operation":"status","task":mixed,"attempt":1}));
    assert_eq!(
        result["structuredContent"]["worker_report"]["artifacts"][0],
        format!("baseline-{mixed}.txt")
    );
    assert_eq!(result["structuredContent"]["acceptance_revalidated"], false);
    assert_eq!(
        std::fs::read_to_string(root.join(format!("baseline-{mixed}.txt"))).unwrap(),
        "hits=3 total=4 rate=0.75"
    );
    assert_eq!(json(&["native", "show", &mixed])["state"], "reported");
    let single = cellix_review::todos::add(
        &root,
        "Measure the held-out baseline",
        "you",
        "you",
        None,
        "",
    )
    .unwrap();
    json(&["pin", &single, rev]);
    confirm(
        &["native", "bind", &single, "fake-codex", "fake-codex"],
        "confirm",
    );
    let inbox = action(&codex, "inbox", "unused", "single-inbox", true);
    assert_eq!(inbox["tasks"][0]["leader"], true);
    assert_eq!(inbox["tasks"][0]["worker"], true);
    action(&codex, "delegate", &single, "single-delegate", true);
    action(&codex, "pull", &single, "single-pull", true);
    // Even the same broker name after a provider restart represents a new
    // process generation. A received-but-unacknowledged offer stays fenced.
    drop(codex);
    let replacement = start("codex");
    let next = action(&replacement, "inbox", "unused", "replaced-inbox", true);
    assert!(next["tasks"].as_array().unwrap().is_empty());
    action(&replacement, "ack", &single, "replaced-ack", false);
    assert_eq!(json(&["native", "show", &single])["state"], "offered");

    // A real worker report makes independent inspection possible before human
    // acceptance. Closing the checklist on its own does not produce that report.
    confirm(
        &[
            "native",
            "reconcile",
            &single,
            "Operator inspected the old session",
        ],
        "confirm",
    );
    let mut science = cellix::harness::preview(
        "Review the measured retrieval baseline",
        &["science"],
        &[],
        None,
    )
    .unwrap();
    cellix::harness::workflow::select(&mut science, "independent-review").unwrap();
    let mut science = serde_json::to_value(science).unwrap();
    science["strategy"]["workflow"]["stages"].as_array_mut().unwrap().push(serde_json::json!({
        "id":"publish","role":"lead","outcome":"Prepare a release after acceptance","after":["implement"],"max_attempts":1
    }));
    std::fs::create_dir_all(root.join(".cellix")).unwrap();
    std::fs::write(
        root.join(cellix::harness::FILE_NAME),
        serde_json::to_vec(&science).unwrap(),
    )
    .unwrap();
    confirm(&["approve"], "approve");
    let next = json(&["revisions"]);
    let head = next["head"].as_str().unwrap();
    let add = |title: &str| {
        let task = cellix_review::todos::add(&root, title, "you", "you", None, "").unwrap();
        json(&["pin", &task, head]);
        task
    };
    let package = add("Evaluate retrieval on held-out examples");
    let implementation = add("Prepare the baseline run");
    let review = add("Independently inspect the baseline");
    for (stage, task) in [("implement", &implementation), ("review", &review)] {
        confirm(&["workflow", "link", &package, stage, task], "link");
    }
    let stage = |id: &str| {
        json(&["workflow", "show", &package])["stages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["stage"] == id)
            .unwrap()
            .clone()
    };
    cellix_review::todos::set(&root, &implementation, cellix_review::todos::State::Done).unwrap();
    assert_eq!(stage("review")["state"], "waiting_for_dependency");
    cellix_review::todos::set(&root, &implementation, cellix_review::todos::State::Doing).unwrap();
    confirm(
        &[
            "native",
            "bind",
            &implementation,
            "fake-codex",
            "fake-codex",
        ],
        "confirm",
    );
    for op in ["delegate", "pull", "ack", "finish"] {
        action(
            &replacement,
            op,
            &implementation,
            &format!("stage-{op}"),
            true,
        );
    }
    assert_eq!(stage("implement")["state"], "reported");
    assert_eq!(stage("implement")["source"], "worker_report");
    assert_eq!(stage("review")["state"], "ready");
    assert_eq!(stage("publish")["state"], "waiting_for_dependency");
    assert_eq!(
        json(&["acceptance", "show", &implementation])["status"],
        "unverified"
    );
    confirm(
        &["native", "bind", &review, "fake-codex", "fake-claude"],
        "confirm",
    );
    action(&replacement, "delegate", &review, "review-delegated", true);
    let received = action(&claude, "pull", &review, "review-received", true);
    assert_eq!(received["handoff"]["stage"]["role"], "reviewer");
    cellix_review::todos::set(&root, &implementation, cellix_review::todos::State::Done).unwrap();
    assert_eq!(stage("implement")["state"], "reported");
    cellix_review::todos::set(&root, &implementation, cellix_review::todos::State::Doing).unwrap();
    assert_eq!(stage("review")["state"], "waiting_for_dependency");
}

#[test]
#[cfg(unix)]
fn durable_pause_survives_restart_and_a_stale_resume_cannot_clear_a_new_pause() {
    use serde_json::Value;
    let root = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let path = root.path();
    let p = cellix::harness::preview("Validate the release", &[], &[], None).unwrap();
    cellix::harness::save(path, &p).unwrap();
    let run = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .arg("harness")
            .args(args)
            .current_dir(path)
            .env("HOME", home.path())
            .output()
            .unwrap()
    };
    let open = |args: &[&str]| {
        let mut words = vec!["harness"];
        words.extend_from_slice(args);
        Screen::start_with(path, &words, &[("HOME", home.path())])
    };
    let mut approve = open(&["approve"]);
    approve.wait_for("Type approve");
    approve.send(b"approve\r");
    approve.wait_exit();
    let pause = ["pause", "r1", "Inspect a failed check"];
    assert!(run(&pause).status.success());
    assert!(run(&pause).status.success());
    assert!(!run(&["pause", "r1", "Unrelated reason"]).status.success());
    let control = || serde_json::from_slice::<Value>(&run(&["control"]).stdout).unwrap();
    assert_eq!(control()["active_pause"]["id"], "r1");
    assert_eq!(control()["history"].as_array().unwrap().len(), 1);
    let resume = ["resume", "r1", "r2", "Validated the correction"];
    assert!(!run(&resume).status.success());
    open(&resume).wait_exit();
    assert!(control()["active_pause"].is_null());
    assert!(
        run(&["pause", "r3", "Recheck new findings"])
            .status
            .success()
    );
    open(&resume).wait_exit(); // exact prior receipt
    assert!(
        !open(&["resume", "r1", "r4", "Old ticket"])
            .wait_end()
            .success()
    );
    assert_eq!(control()["active_pause"]["id"], "r3");
}

/// The broker holds actual idle processes. The test only binds the sessions and
/// inspects receipts, so the two providers need no account or model turn.
#[test]
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn parallel_stage_assignments_respect_the_contract_and_own_separate_git_checkouts() {
    use cellix::hold::{self, Job, Member};
    use serde_json::Value;
    use std::process::{Command, Stdio};
    let project = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(project.path()).unwrap();
    let home = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let env = [("HOME", home.path()), ("XDG_CACHE_HOME", cache.path())];
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(&root)
            .envs(env)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-q"]);
    git(&[
        "-c",
        "user.name=Cellix",
        "-c",
        "user.email=fixture@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "Fixture",
    ]);
    let second_home = tempfile::tempdir().unwrap();
    let second = second_home.path().join("worker");
    git(&[
        "worktree",
        "add",
        "--detach",
        second.to_str().unwrap(),
        "HEAD",
    ]);
    let bin = env!("CARGO_BIN_EXE_cellix");
    let cli = |args: &[&str]| {
        Command::new(bin)
            .arg("harness")
            .args(args)
            .envs(env)
            .current_dir(&root)
            .output()
            .unwrap()
    };
    let json = |args: &[&str]| {
        let out = cli(args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let confirm = |args: &[&str], word: &str| {
        let mut words = vec!["harness"];
        words.extend_from_slice(args);
        let mut screen = Screen::start_with(&root, &words, &env);
        screen.wait_for(&format!("Type {word}"));
        screen.send(format!("{word}\r").as_bytes());
        screen.wait_end().success()
    };
    let mut proposal = json(&[
        "preview",
        "--objective",
        "Test two independent layouts",
        "--strategy",
        "independent-review",
        "--max-workers",
        "2",
    ]);
    proposal["strategy"]["workflow"]["max_parallel"] = 2.into();
    let stages = proposal["strategy"]["workflow"]["stages"]
        .as_array_mut()
        .unwrap();
    stages[1]["after"] = serde_json::json!([]);
    stages[1].as_object_mut().unwrap().remove("when");
    let roles = proposal["strategy"]["workflow"]["roles"]
        .as_array_mut()
        .unwrap();
    roles[1]["required_capabilities"] = serde_json::json!(["layout"]);
    std::fs::create_dir_all(root.join(".cellix")).unwrap();
    std::fs::write(
        root.join(cellix::harness::FILE_NAME),
        serde_json::to_vec(&proposal).unwrap(),
    )
    .unwrap();
    assert!(confirm(&["approve"], "approve"));
    let history = json(&["revisions"]);
    let rev = history["head"].as_str().unwrap();
    assert!(confirm(
        &[
            "transfer",
            "0",
            rev,
            "lead",
            "codex",
            "Select the local lead"
        ],
        "confirm"
    ));
    let task = |title| {
        let id = cellix_review::todos::add(&root, title, "you", "you", None, "").unwrap();
        json(&["pin", &id, rev]);
        id
    };
    let parent = task("Validate the layouts");
    let implementation = task("Exercise first layout");
    let review = task("Measure second layout");
    let extra = task("Additional work");
    assert!(confirm(
        &["workflow", "link", &parent, "implement", &implementation],
        "link"
    ));
    assert!(confirm(
        &["workflow", "link", &parent, "review", &review],
        "link"
    ));
    let directory = cache
        .path()
        .join("cellix/sessions")
        .join(hold::folder_of(&root).file_name().unwrap());
    struct Worker(hold::Held);
    impl Drop for Worker {
        fn drop(&mut self) {
            self.0.kill();
        }
    }
    let start = |name: &str, provider: &str, path: &Path| {
        Worker(
            hold::start(
                Path::new(bin),
                &directory,
                &Job {
                    name: name.into(),
                    argv: vec!["/bin/cat".into()],
                    env: vec![],
                    folder: path.into(),
                    size: (80, 24),
                    pixels: (0, 0),
                    member: Some(Member {
                        name: name.into(),
                        kind: provider.into(),
                        parent: None,
                        outlive: true,
                        away: None,
                        role: None,
                        parent_key: None,
                        formerly: Vec::new(),
                        under: None,
                        lead: Default::default(),
                    }),
                },
            )
            .unwrap(),
        )
    };
    let _lead = start("lead", "codex", &root);
    let _reviewer = start("reviewer", "claude", &second);
    struct Broker(std::process::Child);
    impl Drop for Broker {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let _broker = Broker(
        Command::new(bin)
            .arg("workspace-broker")
            .arg(&root)
            .envs(env)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + WAIT;
    while !cli(&["leadership", "--broker"]).status.success() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(25));
    }
    let denied = |args: &[&str], why: &str| {
        let out = cli(args);
        assert!(
            !out.status.success() && String::from_utf8_lossy(&out.stderr).contains(why),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    denied(
        &["native", "bind", &implementation, "lead", "reviewer"],
        "project lead",
    );
    denied(
        &["native", "bind", &review, "lead", "reviewer"],
        "capability",
    );
    denied(
        &[
            "native",
            "bind",
            &review,
            "lead",
            "lead",
            "--capable",
            "layout",
        ],
        "separate worker",
    );
    assert!(confirm(
        &["native", "bind", &implementation, "lead", "lead"],
        "confirm"
    ));
    assert!(confirm(
        &[
            "native",
            "bind",
            &review,
            "lead",
            "reviewer",
            "--capable",
            "layout"
        ],
        "confirm"
    ));
    assert!(!confirm(
        &["native", "bind", &extra, "lead", "reviewer"],
        "confirm"
    ));
    assert_eq!(json(&["native", "show", &implementation])["state"], "bound");
    assert_eq!(json(&["native", "show", &review])["state"], "bound");
    assert!(json(&["native", "show", &extra]).is_null());
    assert!(confirm(
        &[
            "native",
            "reconcile",
            &review,
            "Inspector verified the worker is idle"
        ],
        "confirm"
    ));
    denied(
        &[
            "native",
            "bind",
            &review,
            "lead",
            "reviewer",
            "--capable",
            "layout",
        ],
        "attempt limit",
    );
}

#[cfg(unix)]
#[path = "pty/compass_operator.rs"]
mod compass_operator;

#[cfg(unix)]
#[path = "pty/handoff.rs"]
mod handoff;

#[cfg(unix)]
#[path = "pty/moves.rs"]
mod moves;

#[test]
#[cfg(unix)]
fn requesting_compass_recommendations_pins_the_displayed_criteria_without_duplicate_work() {
    use serde_json::Value;
    let project = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(project.path()).unwrap();
    let home = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let env = [("HOME", home.path()), ("XDG_CACHE_HOME", cache.path())];
    let proposal = cellix::harness::preview(
        "Validate the dashboard at target scale",
        &["ui", "production"],
        &[],
        None,
    )
    .unwrap();
    cellix::harness::save(&root, &proposal).unwrap();
    let cli = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(args)
            .current_dir(&root)
            .envs(env)
            .output()
            .unwrap()
    };
    let json = |args: &[&str]| {
        let out = cli(args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let mut approve = Screen::start_with(&root, &["harness", "approve"], &env);
    approve.wait_for("Type approve");
    approve.send(b"approve\r");
    approve.wait_exit();
    assert!(cli(&["harness", "track"]).status.success());
    let history = json(&["harness", "revisions"]);
    let head = history["head"].as_str().unwrap();
    let brief = json(&["compass", "brief", ".", "--json"]);
    let recs = brief["brief"]["recommendations"].as_array().unwrap();
    assert!(recs.len() >= 2, "{brief}");
    let ids = [
        recs[0]["id"].as_str().unwrap(),
        recs[1]["id"].as_str().unwrap(),
    ];
    assert!(
        !cli(&["harness", "request", "stale", ids[0], ids[1]])
            .status
            .success()
    );
    assert!(cellix_review::todos::list(&root).is_empty());
    let request = ["harness", "request", head, ids[0], ids[1]];
    json(&request);
    json(&request);
    let tasks = cellix_review::todos::list(&root);
    assert_eq!(tasks.len(), 2);
    for rec in &recs[..2] {
        let id = format!("brief-{}", rec["id"].as_str().unwrap());
        let pinned = json(&["harness", "acceptance", "checklist", &id]);
        assert_eq!(pinned["revision"], head);
        for criterion in rec["acceptance"].as_array().unwrap() {
            assert!(
                pinned["criteria"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|row| row["requirement"] == *criterion)
            );
        }
        assert!(json(&["harness", "native", "show", &id]).is_null());
        let status = json(&["harness", "acceptance", "show", &id]);
        assert_eq!(status["status"], "unverified");
    }
}

#[cfg(unix)]
struct AssignedClient {
    process: std::process::Child,
    input: std::process::ChildStdin,
    output: std::io::BufReader<std::process::ChildStdout>,
}

#[cfg(unix)]
impl AssignedClient {
    fn start(root: &Path, home: &Path, key: &Path) -> Self {
        use serde_json::json;
        use std::process::{Command, Stdio};
        let mut process = Command::new(env!("CARGO_BIN_EXE_cellix"))
            .env("HOME", home)
            .args(["mcp", "serve", "--workspace"])
            .arg(root)
            .arg("--worker-grant-file")
            .arg(key)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = process.stdin.take().unwrap();
        let output = std::io::BufReader::new(process.stdout.take().unwrap());
        let mut client = Self {
            process,
            input,
            output,
        };
        let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"fixture","version":"1"}}});
        writeln!(client.input, "{init}").unwrap();
        assert_eq!(client.reply()["id"], 1);
        let ready = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
        writeln!(client.input, "{ready}").unwrap();
        client
    }

    fn reply(&mut self) -> serde_json::Value {
        use std::io::BufRead;
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn call(&mut self, args: serde_json::Value) -> serde_json::Value {
        let msg = serde_json::json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"assigned_work","arguments":args}});
        writeln!(self.input, "{msg}").unwrap();
        self.reply()["result"].clone()
    }
}

#[cfg(unix)]
impl Drop for AssignedClient {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// Operator approvals use a real PTY. Each MCP call starts a fresh local stdio
/// server to exercise restart, workspace selection and ambiguous delivery.
#[cfg(unix)]
#[test]
fn external_participants_share_pinned_assignments_without_replay_or_privilege_escalation() {
    use serde_json::{Value, json};
    use std::os::unix::fs::MetadataExt;
    use std::process::Command;
    let project = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(project.path()).unwrap();
    let home = tempfile::tempdir().unwrap();
    let env = [("HOME", home.path())];
    let bin = env!("CARGO_BIN_EXE_cellix");
    let cli = |args: &[&str]| {
        Command::new(bin)
            .envs(env)
            .current_dir(&root)
            .args(args)
            .output()
            .unwrap()
    };
    let get = |args: &[&str]| {
        let out = cli(args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let confirm = |args: &[&str], word: &str| {
        let mut screen = Screen::start_with(&root, args, &env);
        screen.wait_for(&format!("Type {word}"));
        screen.send(format!("{word}\r").as_bytes());
        screen.wait_exit();
    };
    let rpc = |key: &Path, args: Value| AssignedClient::start(&root, home.path(), key).call(args);
    let proposal =
        cellix::harness::preview("Measure the baseline", &[], &["Measured run"], None).unwrap();
    cellix::harness::save(&root, &proposal).unwrap();
    confirm(&["harness", "approve"], "approve");
    let h = get(&["harness", "revisions"]);
    let rev = h["head"].as_str().unwrap();
    confirm(
        &[
            "harness",
            "transfer",
            "0",
            rev,
            "set-lead",
            "claude",
            "Operator selected external lead",
        ],
        "confirm",
    );
    for (id, name, provider, role) in [
        ("lead-1", "desktop", "claude", "lead"),
        ("worker-1", "external", "codex", "worker"),
        ("worker-2", "external", "codex", "worker"),
    ] {
        confirm(
            &[
                "harness",
                "external",
                "authorize",
                id,
                name,
                provider,
                role,
                "--capability",
                "coding",
            ],
            "confirm",
        );
    }
    let dir = home.path().join(".config/cellix/harness-revisions");
    let mut keys = std::collections::BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "key") {
            let key: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert_eq!(std::fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
            keys.insert(
                key["id"].as_str().unwrap().to_string(),
                dunce::canonicalize(path).unwrap(),
            );
        }
    }
    let lead = &keys["lead-1"];
    let worker = &keys["worker-1"];
    let shadow = &keys["worker-2"];
    let cfg = tempfile::tempdir().unwrap();
    let client = cfg.path().join("desktop.json");
    std::fs::write(&client, r#"{"mcpServers":{"other":{"command":"keep"}}}"#).unwrap();
    let root_arg = root.to_str().unwrap();
    let key_arg = worker.to_str().unwrap();
    let manage = |verb: &str| {
        cli(&[
            "mcp",
            verb,
            "scoped",
            "--client-config",
            client.to_str().unwrap(),
            "--workspace",
            root_arg,
            "--worker-grant-file",
            key_arg,
        ])
    };
    assert!(manage("install").status.success());
    let config = std::fs::read_to_string(&client).unwrap();
    let key: Value = serde_json::from_slice(&std::fs::read(worker).unwrap()).unwrap();
    assert!(config.contains(key_arg));
    assert!(!config.contains(key["secret"].as_str().unwrap()));
    let mut scoped = AssignedClient::start(&root, home.path(), worker);
    let list = json!({"jsonrpc":"2.0","id":3,"method":"tools/list"});
    writeln!(scoped.input, "{list}").unwrap();
    let listed = scoped.reply();
    let exposed = listed["result"]["tools"].as_array().unwrap();
    assert_eq!(exposed.len(), 1);
    assert_eq!(exposed[0]["name"], "assigned_work");
    drop(scoped);
    let linked = cfg.path().join("credential-copy");
    std::fs::hard_link(worker, &linked).unwrap();
    assert!(
        !cli(&[
            "mcp",
            "serve",
            "--workspace",
            root_arg,
            "--worker-grant-file",
            key_arg
        ])
        .status
        .success()
    );
    std::fs::remove_file(linked).unwrap();
    let foreign = tempfile::tempdir().unwrap();
    assert!(
        !cli(&[
            "mcp",
            "serve",
            "--workspace",
            foreign.path().to_str().unwrap(),
            "--worker-grant-file",
            key_arg
        ])
        .status
        .success()
    );
    assert!(
        !cli(&[
            "mcp",
            "serve",
            "--workspace",
            root_arg,
            "--worker-grant-file",
            key_arg,
            "--allow-reviews",
            "third-party"
        ])
        .status
        .success()
    );
    let forged = rpc(worker, json!({"operation":"inbox","participant":"desktop"}));
    assert_eq!(forged["isError"], true);
    let bind = |outcome: &str| {
        let task = cellix_review::todos::add(&root, outcome, "you", "you", None, "").unwrap();
        get(&["harness", "pin", &task, rev]);
        let common = [
            "harness",
            "assignment",
            "bind",
            &task,
            "grant:lead-1",
            "grant:worker-1",
        ];
        let mut denied = common.to_vec();
        denied.extend(["--requires", "gpu", "--capable", "gpu"]);
        assert!(String::from_utf8_lossy(&cli(&denied).stderr).contains("capability"));
        let mut allowed = common.to_vec();
        allowed.extend(["--requires", "coding"]);
        confirm(&allowed, "confirm");
        task
    };
    let step = |actor: &Path, task: &str, action: &str| {
        rpc(
            actor,
            json!({"operation":"step","task":task,"action":action,"attempt":1}),
        )
    };
    for round in [1, 2] {
        let task = bind(&format!("Measure holdout {round}"));
        assert_eq!(
            rpc(lead, json!({"operation":"inbox"}))["structuredContent"]["tasks"][0]["task"],
            task
        );
        assert_eq!(
            rpc(shadow, json!({"operation":"inbox"}))["structuredContent"]["tasks"],
            json!([])
        );
        assert_eq!(
            step(shadow, &task, "pull"),
            step(shadow, "other-unassigned", "pull")
        );
        assert_eq!(
            step(lead, &task, "delegate")["structuredContent"]["delivery"],
            "delegated"
        );
        let offered = step(worker, &task, "pull");
        assert_eq!(offered["structuredContent"]["handoff"]["revision"], rev);
        assert_eq!(offered["structuredContent"]["handoff"]["task"], task);
        assert!(
            step(worker, &task, "pull")["structuredContent"]
                .get("handoff")
                .is_none()
        );
        assert_eq!(
            get(&["harness", "native", "show", &task])["state"],
            "offered"
        );
        if round == 1 {
            assert_eq!(
                step(worker, &task, "acknowledge")["structuredContent"]["delivery"],
                "acknowledged"
            );
            let submit = |summary: &str, path: &str| {
                rpc(
                    worker,
                    json!({"operation":"step","task":task,"attempt":1,"action":"finish","report":{"summary":summary,"artifacts":[path]}}),
                )
            };
            assert_eq!(submit("Scored baseline", "../outside")["isError"], true);
            let report = submit("Scored baseline", "measurements.txt");
            assert_eq!(
                submit("Different account", "measurements.txt")["isError"],
                true
            );
            let result = rpc(lead, json!({"operation":"status","task":task,"attempt":1}));
            assert_eq!(
                result["structuredContent"]["worker_report"]["summary"],
                "Scored baseline"
            );
            assert_eq!(
                result["structuredContent"]["worker_report"]["artifacts"][0],
                "measurements.txt"
            );
            assert_eq!(
                rpc(
                    shadow,
                    json!({"operation":"status","task":task,"attempt":1})
                )["isError"],
                true
            );
            assert_eq!(report["structuredContent"]["delivery"], "reported");
            assert_eq!(
                report["structuredContent"]["outcome_status"],
                "not_evaluated"
            );
        } else {
            let mut retained = AssignedClient::start(&root, home.path(), worker);
            assert_eq!(
                retained.call(json!({"operation":"inbox"}))["structuredContent"]["tasks"][0]["task"],
                task
            );
            get(&["harness", "external", "revoke", "worker-1"]);
            assert_eq!(
                retained.call(
                    json!({"operation":"step","task":task,"attempt":1,"action":"acknowledge"})
                )["isError"],
                true
            );
            assert!(
                !cli(&[
                    "mcp",
                    "serve",
                    "--workspace",
                    root_arg,
                    "--worker-grant-file",
                    key_arg
                ])
                .status
                .success()
            );
            assert_eq!(step(shadow, &task, "acknowledge")["isError"], true);
            assert_eq!(
                get(&["harness", "native", "show", &task])["state"],
                "offered"
            );
        }
    }
    let mut changed = proposal;
    changed.strategy.preferred_lead = Some("claude".into());
    std::fs::create_dir_all(root.join(".cellix")).unwrap();
    std::fs::write(
        root.join(cellix::harness::FILE_NAME),
        serde_json::to_vec(&changed).unwrap(),
    )
    .unwrap();
    confirm(&["harness", "approve"], "approve");
    let new = get(&["harness", "revisions"]);
    let next_rev = new["head"].as_str().unwrap();
    assert_ne!(next_rev, rev);
    let next_task =
        cellix_review::todos::add(&root, "New revision", "you", "you", None, "").unwrap();
    get(&["harness", "pin", &next_task, next_rev]);
    let denied = cli(&[
        "harness",
        "assignment",
        "bind",
        &next_task,
        "grant:lead-1",
        "grant:worker-2",
    ]);
    assert!(!denied.status.success());
    assert!(String::from_utf8_lossy(&denied.stderr).contains("pinned revision"));
    assert!(manage("disconnect").status.success());
    let config: Value = serde_json::from_slice(&std::fs::read(client).unwrap()).unwrap();
    assert_eq!(config, json!({"mcpServers":{"other":{"command":"keep"}}}));
}

#[test]
#[cfg(unix)]
fn survey_opens_one_subscription_lead_with_its_role_as_its_first_turn() {
    use std::fs;
    let project = project();
    let home = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(project.path()).unwrap();
    let tools = home.path().join("tools");
    fs::create_dir(&tools).unwrap();
    // Both the metadata command and the interactive executable are this fake. No
    // personal installation or account is consulted, including when a probe fails.
    let program = tools.join("claude");
    crate::test_program::write_program(&program, r##"#!/bin/sh
if [ "$1" = auth ] && [ "$2" = status ]; then
  if [ -e "$HOME/subscribed" ]; then
    printf '%s\n' '{"loggedIn":true,"authMethod":"claude.ai"}'
  else
    printf '%s\n' '{"loggedIn":true,"authMethod":"api_key"}'
  fi
  exit 0
fi
{
  printf '%s\n' OPEN "$PWD" "$CELLIX_NAME" "$CELLIX_HARNESS_REVISION" "$@"
} >> "$HOME/opened"
printf '{"cwd":"%s","session_id":"fixture-session"}\n' "$PWD" | cellix hook --agent 'Claude Code' session-start > "$HOME/lead-context"
n=0
while [ ! -e "$HOME/stop" ] && [ "$n" -lt 100 ]; do sleep 0.1; n=$((n + 1)); done
"##).unwrap();
    let search =
        std::env::join_paths([tools.as_path(), Path::new("/usr/bin"), Path::new("/bin")]).unwrap();
    let env = [
        ("HOME", home.path()),
        ("XDG_CONFIG_HOME", home.path()),
        ("CLAUDE_CONFIG_DIR", Path::new("")),
        ("ANTHROPIC_API_KEY", Path::new("")),
        ("ANTHROPIC_AUTH_TOKEN", Path::new("")),
        ("ANTHROPIC_BASE_URL", Path::new("")),
        ("ANTHROPIC_CUSTOM_HEADERS", Path::new("")),
        ("CLAUDE_CODE_OAUTH_TOKEN", Path::new("")),
        ("CLAUDE_CODE_USE_BEDROCK", Path::new("")),
        ("CLAUDE_CODE_USE_VERTEX", Path::new("")),
        ("CLAUDE_CODE_USE_FOUNDRY", Path::new("")),
        ("CLAUDE_CODE_USE_GATEWAY", Path::new("")),
        ("CLAUDE_CODE_USE_MANTLE", Path::new("")),
        ("ANTHROPIC_BEDROCK_BASE_URL", Path::new("")),
        ("ANTHROPIC_VERTEX_BASE_URL", Path::new("")),
        ("ANTHROPIC_FOUNDRY_BASE_URL", Path::new("")),
        ("PATH", Path::new(&search)),
    ];
    let proposal =
        cellix::harness::preview("Inspect pressure data", &[], &[], Some("claude")).unwrap();
    cellix::harness::save(&root, &proposal).unwrap();
    let choose = |choice: &[u8], result: &str, success: bool| {
        let mut setup = Screen::start_with(&root, &["harness", "setup"], &env);
        reach_activation(&mut setup);
        setup.send(choice);
        setup.wait_for(result);
        assert_eq!(setup.wait_end().success(), success);
    };
    choose(b"start claude\r", "workspace broker is unavailable", false);
    assert!(!home.path().join("opened").exists());
    let read = |args: &[&str]| {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(args)
            .env("HOME", home.path())
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let coordination = read(&["harness", "leadership"]);
    assert_eq!(coordination["coordination"]["lead"], "claude");
    let revision = coordination["approved_revision"].as_str().unwrap();
    let seq = coordination["coordination"]["sequence"].as_u64().unwrap();
    let availability = |seq: u64, id: &str, state: &str| {
        let mut report = Screen::start_with(
            &root,
            &[
                "harness",
                "availability",
                &seq.to_string(),
                revision,
                id,
                "claude",
                state,
                "Fixture provider observation",
            ],
            &env,
        );
        report.wait_for("Type confirm");
        report.send(b"confirm\r");
        report.wait_exit();
    };
    availability(seq, "offline", "unavailable");
    choose(
        b"start claude\r",
        "native provider is marked unavailable",
        false,
    );
    availability(seq + 1, "online", "available");
    read(&["harness", "pause", "hold", "Await permission"]);
    choose(b"start claude\r", "harness paused by hold", false);
    let mut resume = Screen::start_with(
        &root,
        &["harness", "resume", "hold", "continue", "Ready to start"],
        &env,
    );
    resume.wait_exit();
    let mut window = Screen::start_with(&root, &["hello.txt"], &env);
    window.wait_for("hello from a file");
    let until = Instant::now() + WAIT;
    while !cellix_agent::socket_path(&root).exists() {
        assert!(Instant::now() < until, "workspace broker missing");
        std::thread::sleep(Duration::from_millis(20));
    }
    choose(
        b"start codex\r",
        "differs from the current project lead",
        false,
    );
    choose(
        b"start claude\r",
        "native subscription login was not confirmed",
        false,
    );
    assert!(!home.path().join("opened").exists());
    fs::write(home.path().join("subscribed"), "").unwrap();
    choose(b"start claude\r", "Opened harness-lead-", true);
    choose(b"start claude\r", "broker recorded opening", true);
    let result = fs::read_to_string(home.path().join("opened")).unwrap();
    let args: Vec<_> = result.lines().collect();
    assert_eq!(args[0], "OPEN");
    assert_eq!(Path::new(args[1]), root);
    assert_eq!(args[3].len(), 64);
    assert_eq!(args[2], format!("harness-lead-{}", &args[3][..12]));
    // The native login's settings, then its first turn: its role, one line of `opened` to
    // each of the turn's lines.
    let settings = args
        .iter()
        .position(|a| *a == r#"{"forceLoginMethod":"claudeai"}"#)
        .expect("the native login's settings");
    assert!(
        matches!(
            &args[4..=settings],
            ["--settings", _] | ["--plugin-dir", _, "--settings", _]
        ),
        "{args:?}"
    );
    let turn = args[settings + 1..].join("\n");
    assert!(
        turn.starts_with("You are the project lead") && turn.contains(args[3]),
        "{turn}"
    );
    // Work starts two ways: typed to it, or a to-do assigned (13 December 2026: the lead
    // pinned work and waited for it to be assigned).
    assert!(
        turn.contains("they type it to you here, or they assign you a to-do"),
        "{turn}"
    );
    assert!(!turn.contains("Take no work that isn't assigned"), "{turn}");
    assert!(
        turn.ends_with("they can tell you here, or assign you a to-do in Manage harness."),
        "{turn}"
    );
    // Its role, never the work: that comes through its inbox.
    assert!(!result.contains("Inspect pressure data"));
    let until = Instant::now() + WAIT;
    let context = loop {
        if let Ok(bytes) = fs::read(home.path().join("lead-context"))
            && let Ok(payload) = serde_json::from_slice::<serde_json::Value>(&bytes)
        {
            break payload["hookSpecificOutput"]["additionalContext"]
                .as_str()
                .unwrap()
                .to_owned();
        }
        assert!(Instant::now() < until, "missing native hook output");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(context.contains(args[3]) && context.contains("Inspect pressure data"));
    choose(
        b"restart claude\r",
        "previous lead termination is unconfirmed",
        false,
    );
    fs::write(home.path().join("stop"), "").unwrap();
    let until = Instant::now() + WAIT;
    loop {
        let status = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(["harness", "lead-start-status"])
            .env("HOME", home.path())
            .current_dir(&root)
            .output()
            .unwrap();
        let status: serde_json::Value = serde_json::from_slice(&status.stdout).unwrap();
        if status["launch"]["termination_confirmed"] == true {
            break;
        }
        assert!(Instant::now() < until, "{status}");
        std::thread::sleep(Duration::from_millis(50));
    }
    fs::remove_file(home.path().join("stop")).unwrap();
    choose(b"restart claude\r", "Opened harness-lead-", true);
    let mut takeover = Screen::start_with(
        &root,
        &[
            "harness",
            "transfer",
            &(seq + 2).to_string(),
            revision,
            "switch-lead",
            "codex",
            "Review the next package in Codex",
        ],
        &env,
    );
    takeover.wait_for("Type confirm");
    takeover.send(b"confirm\r");
    takeover.wait_exit();
    choose(b"start codex\r", "existing launch is for claude", false);
    fs::write(home.path().join("stop"), "").unwrap();
    assert_eq!(
        fs::read_to_string(home.path().join("opened"))
            .unwrap()
            .lines()
            .filter(|v| *v == "OPEN")
            .count(),
        2
    );
    window.close();
    window.wait_exit();
}

#[test]
#[cfg(unix)]
fn codex_lead_uses_the_native_login_and_rejects_an_inherited_endpoint() {
    use std::fs;
    let home = tempfile::tempdir().unwrap();
    let tools = home.path().join("bin");
    fs::create_dir(&tools).unwrap();
    let fake = tools.join("codex");
    crate::test_program::write_program(
        &fake,
        r##"#!/usr/bin/env python3
import json, os, sys, time
if sys.argv[1:] == ['app-server', '--listen', 'stdio://']:
    for line in sys.stdin:
        req = json.loads(line)
        method = req['method']
        if method == 'initialize': result = {'userAgent':'fixture'}
        elif method == 'initialized': continue
        elif method == 'account/read':
            # Take longer than a hook reply. The broker must still open just once.
            time.sleep(6)
            assert req['params'] == {'refreshToken':False}
            result = {'account':{'type':'chatgpt'}}
        else: raise RuntimeError('unexpected model or metadata call')
        print(json.dumps({'id':req['id'], 'result':result}),flush=True)
else:
    args = os.path.join(os.environ['HOME'],'args')
    with open(args + '.part', 'x') as out:
        json.dump(sys.argv[1:],out)
    os.link(args + '.part', args)
    for _ in range(100):
        if os.path.exists(os.path.join(os.environ['HOME'],'end')): break
        time.sleep(0.1)
"##,
    )
    .unwrap();
    let search =
        std::env::join_paths([tools.as_path(), Path::new("/usr/bin"), Path::new("/bin")]).unwrap();
    for endpoint in ["https://gateway.invalid", ""] {
        let dir = project();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let proposal =
            cellix::harness::preview("Inspect the status", &[], &[], Some("codex")).unwrap();
        cellix::harness::save(&root, &proposal).unwrap();
        let env = [
            ("HOME", home.path()),
            ("XDG_CONFIG_HOME", home.path()),
            ("CODEX_HOME", Path::new("")),
            ("PATH", Path::new(&search)),
            ("OPENAI_BASE_URL", Path::new(endpoint)),
            ("OPENAI_API_KEY", Path::new("")),
            ("CODEX_API_KEY", Path::new("")),
            ("OPENAI_API_BASE", Path::new("")),
            ("AZURE_OPENAI_ENDPOINT", Path::new("")),
            ("CHATGPT_BASE_URL", Path::new("")),
        ];
        let mut window = Screen::start_with(&root, &["hello.txt"], &env);
        window.wait_for("hello from a file");
        let until = Instant::now() + WAIT;
        while !cellix_agent::socket_path(&root).exists() {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(20));
        }
        let invalid = cellix_agent::request(
            &root,
            &format!("harness-start {} {}", "0".repeat(64), "f".repeat(64)),
        )
        .unwrap();
        assert!(invalid.contains("no matching unused operator grant"));
        let mut setup = Screen::start_with(&root, &["harness", "setup"], &env);
        reach_activation(&mut setup);
        setup.send(b"start codex\r");
        let args = home.path().join("args");
        if endpoint.is_empty() {
            setup.wait_for("Opened harness-lead-");
            let until = Instant::now() + WAIT;
            while !args.is_file() {
                assert!(Instant::now() < until);
                std::thread::sleep(Duration::from_millis(10));
            }
            let observed: Vec<String> = serde_json::from_slice(&fs::read(args).unwrap()).unwrap();
            assert_eq!(
                observed[..4],
                [
                    "-c",
                    r#"forced_login_method="chatgpt""#,
                    "-c",
                    r#"model_provider="openai""#
                ]
            );
            // Then its first turn, its role, and nothing after it.
            assert_eq!(observed.len(), 5, "{observed:?}");
            assert!(
                observed[4].starts_with("You are the project lead"),
                "{observed:?}"
            );
            let mut again = Screen::start_with(&root, &["harness", "setup"], &env);
            reach_activation(&mut again);
            again.send(b"start codex\r");
            again.wait_for("broker recorded opening");
            again.wait_exit();
            fs::write(home.path().join("end"), "").unwrap();
        } else {
            setup.wait_for("override conflicts with subscription-only launch");
            assert!(!args.exists());
        }
        assert_eq!(setup.wait_end().success(), endpoint.is_empty());
        window.close();
        window.wait_exit();
    }
}

/// A real local PTY approves the schedule and a held worker pulls its own
/// structured assignment. The shell represents an already-open provider turn.
#[test]
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn a_scheduled_brief_recommendation_reaches_its_bound_session_with_its_criteria() {
    use cellix::hold::{self, Job, Member};
    use serde_json::Value;
    use std::io::Write;
    use std::process::{Command, Stdio};
    let project = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(project.path()).unwrap();
    let home = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let env = [("HOME", home.path()), ("XDG_CACHE_HOME", cache.path())];
    let bin = env!("CARGO_BIN_EXE_cellix");
    let cli = |args: &[&str]| {
        Command::new(bin)
            .args(args)
            .envs(env)
            .current_dir(&root)
            .output()
            .unwrap()
    };
    let json = |args: &[&str]| {
        let out = cli(args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let confirm = |args: &[&str], word: &str| {
        let mut screen = Screen::start_with(&root, args, &env);
        screen.wait_for(&format!("Type {word}"));
        screen.send(format!("{word}\r").as_bytes());
        screen.wait_exit();
    };
    let proposal = cellix::harness::preview("Check the baseline", &[], &[], None).unwrap();
    cellix::harness::save(&root, &proposal).unwrap();
    confirm(&["harness", "approve"], "approve");
    assert!(cli(&["harness", "track"]).status.success());
    let history = json(&["harness", "revisions"]);
    let rev = history["head"].as_str().unwrap();
    confirm(
        &[
            "harness",
            "transfer",
            "0",
            rev,
            "set-lead",
            "codex",
            "Continue current work",
        ],
        "confirm",
    );
    let report = json(&["compass", "brief", ".", "--json"]);
    let rec = &report["brief"]["recommendations"][0];
    let id = rec["id"].as_str().unwrap();
    let task = format!("brief-{id}");
    let directory = cache
        .path()
        .join("cellix/sessions")
        .join(hold::folder_of(&root).file_name().unwrap());
    struct Worker(hold::Held);
    impl Drop for Worker {
        fn drop(&mut self) {
            self.0.kill();
        }
    }
    let script = r#"read -r task; "$PROG" harness native pull "$task" 1 > response.tmp && mv response.tmp response.json; cat"#;
    let worker = Worker(
        hold::start(
            Path::new(bin),
            &directory,
            &Job {
                name: "fixture-lead".into(),
                argv: vec!["/bin/sh".into(), "-c".into(), script.into()],
                env: vec![
                    format!("HOME={}", home.path().display()),
                    format!("XDG_CACHE_HOME={}", cache.path().display()),
                    format!("PROG={bin}"),
                ],
                folder: root.clone(),
                size: (80, 24),
                pixels: (0, 0),
                member: Some(Member {
                    name: "fixture-lead".into(),
                    kind: "codex".into(),
                    parent: None,
                    outlive: true,
                    away: None,
                    role: None,
                    parent_key: None,
                    formerly: Vec::new(),
                    under: None,
                    lead: Default::default(),
                }),
            },
        )
        .unwrap(),
    );
    struct Broker(std::process::Child);
    impl Drop for Broker {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let _broker = Broker(
        Command::new(bin)
            .arg("workspace-broker")
            .arg(&root)
            .envs(env)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + WAIT;
    while !cli(&["harness", "leadership", "--broker"]).status.success() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(25));
    }
    let args = ["harness", "schedule-brief", rev, id];
    assert!(!cli(&args).status.success());
    assert!(cellix_review::todos::list(&root).is_empty());
    confirm(&args, "confirm");
    assert_eq!(
        json(&["compass", "brief", ".", "--json"])["recommendation_states"][id],
        "scheduled"
    );
    let binding = json(&["harness", "native", "show", &task]);
    assert!(binding["operator_scheduled_at"].is_number());
    assert_eq!(binding["state"], "delegated");
    writeln!(worker.0.keys().unwrap(), "{task}").unwrap();
    let deadline = Instant::now() + WAIT;
    let response = root.join("response.json");
    while !response.exists() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(25));
    }
    let received: Value = serde_json::from_slice(&std::fs::read(response).unwrap()).unwrap();
    assert_eq!(received["handoff"]["task"], task);
    let criteria = received["handoff"]["checklist"]["criteria"]
        .as_array()
        .unwrap();
    assert!(
        criteria
            .iter()
            .any(|c| c["requirement"] == rec["acceptance"][0])
    );
    confirm(&args, "confirm");
    assert_eq!(
        json(&["harness", "native", "show", &task])["state"],
        "offered"
    );
    assert_eq!(
        json(&["harness", "acceptance", "show", &task])["status"],
        "unverified"
    );
}

#[test]
#[cfg(unix)]
fn managing_the_project_uses_its_approved_head_for_pause_resume_and_leadership() {
    use serde_json::Value;
    let project = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(project.path()).unwrap();
    let home = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let env = [("HOME", home.path()), ("XDG_CACHE_HOME", cache.path())];
    let proposal = cellix::harness::preview("Validate the import", &[], &[], None).unwrap();
    cellix::harness::save(&root, &proposal).unwrap();
    let mut approve = Screen::start_with(&root, &["harness", "approve"], &env);
    approve.wait_for("Type approve");
    approve.send(b"approve\r");
    approve.wait_exit();
    let json = |op| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(["harness", op])
            .envs(env)
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(out.status.success());
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let act = |choice: &str, provider: Option<&str>, reason: &str| {
        let mut screen = Screen::start_with(&root, &["harness", "manage"], &env);
        screen.wait_for("Approved revision");
        screen.send(format!("{choice}\r").as_bytes());
        if let Some(name) = provider {
            screen.wait_for("Provider ID");
            screen.send(format!("{name}\r").as_bytes());
        }
        screen.wait_for("Reason for");
        screen.send(format!("{reason}\r").as_bytes());
        if provider.is_some() {
            screen.wait_for("Type confirm");
            screen.send(b"confirm\r");
        }
        screen.wait_exit();
    };
    act("pause", None, "Inspect pending work");
    assert_eq!(
        json("control")["active_pause"]["reason"],
        "Inspect pending work"
    );
    act("resume", None, "Review complete");
    assert!(json("control")["active_pause"].is_null());
    act("transfer", Some("claude"), "Review the design");
    act("transfer", Some("codex"), "Hand off the implementation");
    act("available", Some("claude"), "Capacity restored");
    assert_eq!(json("leadership")["coordination"]["lead"], "codex");
    assert_eq!(
        json("leadership")["coordination"]["availability"]["claude"],
        "available"
    );
}

/// Setup shows the harness in plain words, not its JSON, and each numbered change works
/// before anything is saved: the objective, a criterion, the lead, the workflow and a role's
/// agent. Run again, the saved draft reopens where it was left, and Enter leaves it as it
/// was; an approved harness opens Manage instead; and `--from` opens a proposal written
/// elsewhere in the same review, refusing one that isn't valid.
#[test]
#[cfg(unix)]
fn setup_reviews_and_changes_a_proposal_before_saving() {
    let project = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(project.path()).unwrap();
    let home = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let env = [("HOME", home.path()), ("XDG_CACHE_HOME", cache.path())];
    let file = root.join(cellix::harness::FILE_NAME);
    let mut setup = Screen::start_with(&root, &["harness", "setup"], &env);
    setup.wait_for("What outcome");
    setup.send(b"Import supplier invoices\r");
    setup.wait_for("Which kinds");
    setup.send(b"engineering\r");
    setup.wait_for("What measurable");
    setup.send(b"Every invoice reconciles\r");
    setup.wait_for("Save this proposal");
    let shown = setup.contents();
    assert!(!shown.contains("schema_version"), "no JSON:\n{shown}");
    assert!(shown.contains("Roles it adds"), "{shown}");
    assert!(!file.exists());
    let step = |screen: &mut Screen, keys: &[(&[u8], &str)]| {
        for (send, then) in keys {
            screen.send(send);
            screen.wait_for(then);
        }
    };
    step(
        &mut setup,
        &[
            (b"4\r", "Lead: claude, codex"),
            (b"codex\r", "Lead changed."),
            (b"5\r", "Workflow:"),
            (b"2\r", "Workflow changed."),
            (b"6\r", "Which role?"),
            (b"1\r", "Its agent"),
            (b"claude\r", "Reviewer changed."),
            (b"2\r", "Type a criterion"),
            (b"Mismatches name their line\r", "Criterion added."),
            (b"1\r", "New objective"),
            (
                b"Import and reconcile supplier invoices\r",
                "Objective changed.",
            ),
            (b"7\r", "isn't one of the changes"),
            (b"yes\r", "Saved .cellix/harness.json"),
        ],
    );
    setup.send(b"\r");
    setup.wait_exit();
    let saved = cellix::harness::read_file(&file).unwrap();
    assert_eq!(
        saved.contract.objective,
        "Import and reconcile supplier invoices"
    );
    assert_eq!(
        saved.contract.acceptance_criteria,
        ["Every invoice reconciles", "Mismatches name their line"]
    );
    assert_eq!(saved.strategy.preferred_lead.as_deref(), Some("codex"));
    let flow = saved.strategy.workflow.as_ref().unwrap();
    assert_eq!(flow.id, "independent-review");
    let reviewer = flow.roles.iter().find(|r| r.id == "reviewer").unwrap();
    assert_eq!(reviewer.preferred_providers, ["claude"]);
    // The draft reopens; Enter leaves it byte for byte.
    let bytes = std::fs::read(&file).unwrap();
    let mut again = Screen::start_with(&root, &["harness", "setup"], &env);
    again.wait_for("Draft saved, not approved");
    again.send(b"\r");
    again.wait_for("as it was");
    again.wait_exit();
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    // Approved as it is, setup goes straight to its last step, where the lead starts.
    let mut approve = Screen::start_with(&root, &["harness", "approve"], &env);
    approve.wait_for("Type approve");
    approve.send(b"approve\r");
    approve.wait_exit();
    let mut approved = Screen::start_with(&root, &["harness", "setup"], &env);
    approved.wait_for("Type activate");
    assert!(!approved.contents().contains("Draft saved"));
    approved.send(b"\r");
    approved.wait_exit();
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    // A proposal written elsewhere opens in the same review.
    let other = tempfile::tempdir().unwrap();
    let other_root = dunce::canonicalize(other.path()).unwrap();
    let draft = other_root.join("draft.json");
    let proposal =
        cellix::harness::preview("Reproduce the baseline", &["science"], &[], None).unwrap();
    std::fs::write(&draft, serde_json::to_vec(&proposal).unwrap()).unwrap();
    std::fs::write(
        other_root.join("draft.reasons.json"),
        r#"{"objective":"From PLAN.md.","lead":"A guess: recent commits came from Codex."}"#,
    )
    .unwrap();
    let mut from = Screen::start_with(
        &other_root,
        &["harness", "setup", "--from", "draft.json"],
        &env,
    );
    from.wait_for("Proposed, not saved yet");
    // The proposer's reasons stand under what they're for.
    let shown = from.contents();
    assert!(shown.contains("why: From PLAN.md."), "{shown}");
    assert!(
        shown.contains("why: A guess: recent commits came from Codex."),
        "{shown}"
    );
    from.send(b"yes\r");
    from.wait_for("Saved .cellix/harness.json");
    from.send(b"\r");
    from.wait_exit();
    let saved = cellix::harness::read_file(&other_root.join(cellix::harness::FILE_NAME)).unwrap();
    assert_eq!(saved.contract.objective, "Reproduce the baseline");
    std::fs::write(&draft, "{\"not\":\"a proposal\"}").unwrap();
    let mut bad = Screen::start_with(
        &other_root,
        &["harness", "setup", "--from", "draft.json"],
        &env,
    );
    bad.wait_for("isn't a proposal Cellix accepts");
    assert!(!bad.wait_end().success());
}

/// `cellix harness offer`, as the Harness Architect runs it: the running Cellix opens the
/// proposal in setup's review in its side pane, for the person to change and save. One
/// outside the workspace, or not a valid proposal, is refused and nothing opens.
#[test]
#[cfg(unix)]
fn an_offered_proposal_opens_in_setup_in_the_running_cellix() {
    use std::process::{Command, Stdio};
    let dir = project();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join(".cellix")).unwrap();
    let proposal =
        cellix::harness::preview("Reconcile invoices", &["engineering"], &[], None).unwrap();
    std::fs::write(
        root.join(".cellix/harness-draft.json"),
        serde_json::to_vec(&proposal).unwrap(),
    )
    .unwrap();
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let mut screen = Screen::start_with(&root, &[], &[("XDG_CACHE_HOME", cache.path())]);
    screen.wait_for("hello.txt");
    let offer = |file: &str| {
        Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(["harness", "offer", file])
            .current_dir(&root)
            .env("XDG_CACHE_HOME", cache.path())
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    let elsewhere = tempfile::tempdir().unwrap();
    let outside = elsewhere.path().join("draft.json");
    std::fs::write(&outside, serde_json::to_vec(&proposal).unwrap()).unwrap();
    let refused = offer(outside.to_str().unwrap());
    let said = String::from_utf8_lossy(&refused.stderr).into_owned();
    assert!(!refused.status.success(), "{said}");
    assert!(said.contains("in this workspace"), "{said}");
    std::fs::write(root.join("bad.json"), "{}").unwrap();
    let bad = offer("bad.json");
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("isn't a proposal"));
    let opened = offer(".cellix/harness-draft.json");
    let said = String::from_utf8_lossy(&opened.stdout).into_owned();
    assert!(
        opened.status.success(),
        "{}",
        String::from_utf8_lossy(&opened.stderr)
    );
    assert!(said.contains("Opened the proposal"), "{said}");
    screen.wait_for("Proposed by Harness Architect");
    screen.wait_for("Reconcile invoices");
    drop(screen);
    let _ = Command::new("pkill")
        .args(["-f", &cache.path().display().to_string()])
        .status();
}

/// Takes setup to its last step, "Type activate": a saved draft that isn't approved opens
/// for review first, and is kept as it is.
#[cfg(unix)]
fn reach_activation(setup: &mut Screen) {
    let deadline = Instant::now() + WAIT;
    loop {
        let shown = setup.contents();
        if shown.contains("Type activate") {
            return;
        }
        if shown.contains("Type yes to save") {
            setup.send(b"yes\r");
            setup.wait_for("Type activate");
            return;
        }
        assert!(
            Instant::now() < deadline,
            "setup never reached activation:\n{shown}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Manage harness gives a pinned to-do to the lead, as `cellix harness native schedule` does
/// once it's confirmed, without a terminal's prompt. The to-do is one the lead made and pinned,
/// as its role tells it to, so its owner is the lead's agent. Team opens a role in a Claude Code
/// session the broker's host holds, To assign's Give asks who takes it, and its button records
/// the assignment the lead's inbox then shows, and Now says what's being done. The agents are
/// stand-ins that only sleep.
#[test]
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn a_pinned_to_do_is_given_to_the_lead_from_manage_harness() {
    use serde_json::Value;
    use std::process::Command;
    let project = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(project.path()).unwrap();
    std::fs::write(root.join("README.md"), "# Scale\n").unwrap();
    let home = tempfile::tempdir().unwrap();
    // Short, for the hosts' sockets.
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let tools = tempfile::tempdir().unwrap();
    // Claude Code keeps what's typed into it, to see the lead told of its work.
    for (program, does) in [
        ("claude", "exec cat >> \"$HOME/typed\""),
        ("codex", "exec sleep 300"),
    ] {
        let file = tools.path().join(program);
        crate::test_program::write_program(&file, format!("#!/bin/sh\n{does}\n")).unwrap();
    }
    let bin = env!("CARGO_BIN_EXE_cellix");
    let cellix = Path::new(bin).parent().unwrap();
    let path = std::env::join_paths([
        tools.path(),
        cellix,
        Path::new("/usr/bin"),
        Path::new("/bin"),
    ])
    .unwrap();
    let path = std::path::PathBuf::from(path);
    let env = [
        ("HOME", home.path()),
        ("PATH", path.as_path()),
        ("XDG_CACHE_HOME", cache.path()),
    ];
    let cli = |args: &[&str]| {
        Command::new(bin)
            .arg("harness")
            .args(args)
            .envs(env)
            .current_dir(&root)
            .output()
            .unwrap()
    };
    let json = |args: &[&str]| {
        let out = cli(args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let confirm = |args: &[&str], word: &str| {
        let mut words = vec!["harness"];
        words.extend_from_slice(args);
        let mut screen = Screen::start_with(&root, &words, &env);
        screen.wait_for(&format!("Type {word}"));
        screen.send(format!("{word}\r").as_bytes());
        screen.wait_end().success()
    };
    let proposal = json(&[
        "preview",
        "--objective",
        "Check the scale",
        "--module",
        "engineering",
        "--lead",
        "claude",
    ]);
    std::fs::create_dir_all(root.join(".cellix")).unwrap();
    std::fs::write(
        root.join(cellix::harness::FILE_NAME),
        serde_json::to_vec(&proposal).unwrap(),
    )
    .unwrap();
    assert!(confirm(&["approve"], "approve"));
    let revision = json(&["revisions"])["head"].as_str().unwrap().to_string();
    assert!(confirm(
        &[
            "transfer",
            "0",
            &revision,
            "lead",
            "claude",
            "Select the local lead"
        ],
        "confirm"
    ));
    // Its lead and reviewer run on after it.
    let _stop = StopServer::new(&root, &env);
    let mut screen = Screen::start_with(&root, &[], &env);
    screen.wait_for("README.md");
    // The to-do as the lead makes it from its tab, as its role says, with Cellix open on the
    // project: `cellix todo add`, which names its agent the owner, then pinned. Assign
    // refused it as having another owner.
    let added = Command::new(bin)
        .args(["todo", "add", "Calibrate the scale"])
        .envs(env)
        .env("CELLIX_AGENT", "Claude Code")
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(
        added.status.success(),
        "{}",
        String::from_utf8_lossy(&added.stderr)
    );
    let number = String::from_utf8_lossy(&added.stdout).trim().to_string();
    let pinned = json(&["pin", &number, &revision]);
    let task = pinned["todo_id"].as_str().unwrap().to_string();
    let owner = cellix_review::todos::list(&root)
        .into_iter()
        .find(|item| item.id == task)
        .map(|item| item.owner);
    assert_eq!(owner.as_deref(), Some("Claude Code"));

    screen.send(b"\x1b[112;6u");
    screen.wait_for("Type to search");
    screen.send(b"Manage project");
    screen.wait_for("Harness: Manage project");
    std::thread::sleep(Duration::from_millis(200));
    screen.send(b"\r");
    screen.wait_for("TO ASSIGN");
    // A Claude Code session, the lead's agent, opened from Team: the first role of the
    // person's own, the Reviewer.
    screen.wait_for("[Open in Claude Code]");
    click_on(&mut screen, "[Open in Claude Code]");
    screen.wait_for("Opened Reviewer in Claude Code.");
    click_on(&mut screen, "[Give to");
    screen.wait_for("Give “Calibrate the scale” to the Reviewer");
    // Run as a team, picked in the question beside Subagents: the lead is told so.
    screen.wait_for("Subagents");
    let contents = screen.contents();
    let (x, y) = contents
        .lines()
        .enumerate()
        .find_map(|(row, line)| {
            let from = line.find("Subagents")?;
            let at = from + line[from..].find("Team")?;
            Some((line[..at].chars().count(), row))
        })
        .unwrap_or_else(|| panic!("no Team beside Subagents:\n{contents}"));
    let (x, y) = (x + 2, y + 1);
    screen.send(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
    // What it changes, said over the rows the narrow foot wraps it to.
    let until = Instant::now() + WAIT;
    loop {
        let words = screen
            .contents()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if words.contains("As a team: the roles open here message each other directly.") {
            break;
        }
        assert!(
            Instant::now() < until,
            "Team wasn't picked:\n{}",
            screen.contents()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    click_on(&mut screen, "[Give]");
    screen.wait_for("Gave “Calibrate the scale”");
    let shown = json(&["native", "show", &task]);
    assert_eq!(shown["state"], "delegated", "{shown}");
    assert_eq!(shown["leader"]["provider"], "claude", "{shown}");
    assert_eq!(
        shown["leader"], shown["worker"],
        "the lead does it: {shown}"
    );
    // The lead's tab is told at once what the work is, rather than finding it the next time
    // it looks, with its pace and the one command that reports it done: no inbox to read
    // first (17 December 2026).
    let typed = home.path().join("typed");
    let until = Instant::now() + WAIT;
    loop {
        let text = std::fs::read_to_string(&typed).unwrap_or_default();
        if text.contains("The person assigned you #")
            && text.contains("“Calibrate the scale”, in the harness.")
            && text.contains("Pace: the person asks you to take the time the work needs.")
            && text.contains("cellix harness done ")
            && text.contains("The person chose a team for it:")
            && !text.contains("cellix harness native inbox")
        {
            break;
        }
        assert!(Instant::now() < until, "the lead wasn't told: {text:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
    // And the page says it was told, under To assign: a tell that never reached the tab was
    // dropped unseen, and the work sat in the inbox (13 December 2026).
    screen.wait_for("Told");
    // And Now says what is being worked on, from the work given out.
    screen.wait_for("Doing");
    // A second to-do can't go out to the same session beside the first, which this harness
    // allows one at a time: said under To assign in plain words, naming what's out and what
    // to do instead (the scheduler's "native concurrency limit" at the page's top read as
    // Assign doing nothing, 13 December 2026).
    let added = Command::new(bin)
        .args(["todo", "add", "Weigh the sample"])
        .envs(env)
        .env("CELLIX_AGENT", "Claude Code")
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(added.status.success());
    let number = String::from_utf8_lossy(&added.stdout).trim().to_string();
    json(&["pin", &number, &revision]);
    screen.wait_for(&format!("#{number} Weigh the sample"));
    click_on(&mut screen, "[Give to");
    screen.wait_for("Give “Weigh the sample” to the Reviewer");
    click_on(&mut screen, "[Give]");
    // Scrolled into view under the rows, in this short window too.
    screen.wait_for("Not assigned: #1 “Calibrate the scale” is out");
    screen.wait_for("takes no more at once");
}

/// Now's Start the lead starts the lead first. Here Claude Code isn't signed in with a
/// subscription, so the lead doesn't start: Now says so, with why and what to do and Retry,
/// and the reviewer isn't opened beside a lead that isn't there (the person, 13
/// December 2026: the lead failed with an error, the reviewer started, and the lead they
/// started by hand couldn't get reviews to it). Signed in, the same press again starts the
/// lead and then the reviewer, and the lead's review reaches the harness's reviewer: its
/// implementation, assigned in To assign, is pulled and finished from the lead's own process,
/// and the review stage then given out goes to the reviewer through the lead, in the
/// reviewer's inbox. The agents are stand-ins that run what the test gives them.
#[test]
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn a_lead_that_failed_to_start_is_retried_and_its_review_reaches_the_reviewer() {
    use serde_json::Value;
    use std::process::Command;
    let project = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(project.path()).unwrap();
    std::fs::write(root.join("README.md"), "# Scale\n").unwrap();
    let home = tempfile::tempdir().unwrap();
    // Short, for the hosts' sockets.
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let tools = tempfile::tempdir().unwrap();
    // Each stand-in says it opened, then runs the script the test leaves for it, from its own
    // process, as an agent runs `cellix` from its tab.
    let runs = |who: &str| {
        format!(
            "echo \"$CELLIX_NAME\" >> \"$HOME/{who}-opened\"\n\
             while :; do\n\
               if [ -e \"$HOME/{who}.sh\" ]; then\n\
                 mv \"$HOME/{who}.sh\" \"$HOME/{who}.run\"\n\
                 sh \"$HOME/{who}.run\" > \"$HOME/{who}.tmp\" 2>&1\n\
                 echo \"exit=$?\" >> \"$HOME/{who}.tmp\"\n\
                 mv \"$HOME/{who}.tmp\" \"$HOME/{who}.out\"\n\
               fi\n\
               sleep 0.1\n\
             done\n"
        )
    };
    let claude = format!(
        "#!/bin/sh\n\
         if [ \"$1\" = auth ] && [ \"$2\" = status ]; then\n\
           if [ -e \"$HOME/subscribed\" ]; then\n\
             printf '%s\\n' '{{\"loggedIn\":true,\"authMethod\":\"claude.ai\"}}'\n\
           else\n\
             printf '%s\\n' '{{\"loggedIn\":true,\"authMethod\":\"api_key\"}}'\n\
           fi\n\
           exit 0\n\
         fi\n{}",
        runs("lead")
    );
    let codex = format!("#!/bin/sh\n{}", runs("reviewer"));
    for (program, script) in [("claude", claude), ("codex", codex)] {
        let file = tools.path().join(program);
        crate::test_program::write_program(&file, script).unwrap();
    }
    let bin = env!("CARGO_BIN_EXE_cellix");
    let cellix = Path::new(bin).parent().unwrap();
    let path = std::env::join_paths([
        tools.path(),
        cellix,
        Path::new("/usr/bin"),
        Path::new("/bin"),
    ])
    .unwrap();
    let path = std::path::PathBuf::from(path);
    let mut env = vec![
        ("HOME", home.path()),
        ("PATH", path.as_path()),
        ("XDG_CACHE_HOME", cache.path()),
        ("XDG_CONFIG_HOME", home.path()),
        ("CELLIX_NAME", Path::new("")),
        ("CELLIX_AGENT", Path::new("")),
        ("CELLIX_HELD", Path::new("")),
        ("CLAUDE_CONFIG_DIR", Path::new("")),
    ];
    // Nothing of the machine's own sign-in reaches the lead's check.
    for key in [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "ANTHROPIC_BASE_URL",
        "ANTHROPIC_CUSTOM_HEADERS",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "CLAUDE_CODE_USE_BEDROCK",
        "CLAUDE_CODE_USE_VERTEX",
        "CLAUDE_CODE_USE_FOUNDRY",
        "CLAUDE_CODE_USE_GATEWAY",
        "CLAUDE_CODE_USE_MANTLE",
        "ANTHROPIC_BEDROCK_BASE_URL",
        "ANTHROPIC_VERTEX_BASE_URL",
        "ANTHROPIC_FOUNDRY_BASE_URL",
    ] {
        env.push((key, Path::new("")));
    }
    let cli = |args: &[&str]| {
        let mut command = Command::new(bin);
        command.arg("harness").args(args).current_dir(&root);
        for (key, value) in &env {
            if value.as_os_str().is_empty() {
                command.env_remove(key);
            } else {
                command.env(key, value);
            }
        }
        command.output().unwrap()
    };
    let json = |args: &[&str]| {
        let out = cli(args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let confirm = |args: &[&str], word: &str| {
        let mut words = vec!["harness"];
        words.extend_from_slice(args);
        let mut screen = Screen::start_with(&root, &words, &env);
        screen.wait_for(&format!("Type {word}"));
        screen.send(format!("{word}\r").as_bytes());
        assert!(screen.wait_end().success(), "{words:?}");
    };
    // A lead in Claude Code and a reviewer in Codex, as its role prefers.
    let mut proposal =
        cellix::harness::preview("Check the scale", &["engineering"], &[], Some("claude")).unwrap();
    cellix::harness_setup::apply(
        &mut proposal,
        cellix::harness_setup::Change::Workflow("independent-review".into()),
    )
    .unwrap();
    let workflow = proposal.strategy.workflow.as_mut().unwrap();
    let reviewer = workflow.roles.iter_mut().find(|r| r.id == "reviewer");
    reviewer.unwrap().preferred_providers = vec!["codex".into()];
    cellix::harness::save(&root, &proposal).unwrap();
    confirm(&["approve"], "approve");
    let revision = json(&["revisions"])["head"].as_str().unwrap().to_string();

    // Its lead and reviewer run on after it.
    let _stop = StopServer::new(&root, &env);
    let mut screen = Screen::start_at(
        &root,
        &[],
        &env,
        (Colour::default(), Answers::default()),
        (110, 52),
    );
    screen.wait_for("README.md");
    screen.send(b"\x1b[112;6u");
    screen.wait_for("Type to search");
    screen.send(b"Manage project");
    screen.wait_for("Harness: Manage project");
    std::thread::sleep(Duration::from_millis(200));
    screen.send(b"\r");
    screen.wait_for("TEAM");
    screen.wait_for("opens once the lead starts");
    let opened = |who: &str| std::fs::read_to_string(home.path().join(format!("{who}-opened")));

    // Not signed in with a subscription: the lead doesn't start, and nor does the reviewer.
    click_on(&mut screen, "[Start the lead]");
    screen.wait_for("failed to start");
    screen.wait_for("signed in with a subscription");
    assert!(opened("lead").is_err(), "no lead");
    assert!(opened("reviewer").is_err(), "no reviewer without its lead");
    screen.wait_for("[Retry]");

    // Signed in, Retry starts the lead, then the reviewer.
    std::fs::write(home.path().join("subscribed"), "").unwrap();
    click_on(&mut screen, "[Retry]");
    screen.wait_for("Started the lead.");
    screen.wait_for("Opened Reviewer in Codex.");
    let until = Instant::now() + WAIT;
    let (lead, reviewer) = loop {
        // Its whole line: the shell makes the file a moment before it writes the name in it.
        if let (Ok(lead), Ok(reviewer)) = (opened("lead"), opened("reviewer"))
            && lead.ends_with('\n')
            && reviewer.ends_with('\n')
        {
            break (lead.trim().to_string(), reviewer.trim().to_string());
        }
        assert!(Instant::now() < until, "the lead and reviewer never ran");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(lead, format!("harness-lead-{}", &revision[..12]));
    assert!(reviewer.starts_with("codex"), "{reviewer}");

    // A work package with its implementation and its review, pinned and linked as the lead
    // and the person set them up.
    let todo = |text: &str| {
        let id = cellix_review::todos::add(&root, text, "you", "you", None, "").unwrap();
        json(&["pin", &id, &revision]);
        id
    };
    let parent = todo("Calibrate the scale");
    let implement = todo("Implement the calibration");
    let review = todo("Review the calibration");
    for (stage, task) in [("implement", &implement), ("review", &review)] {
        confirm(&["workflow", "link", &parent, stage, task], "link");
    }
    // Clicks `words` on the row that shows `row`.
    let click_in_row = |screen: &mut Screen, row: &str, words: &str| {
        let deadline = Instant::now() + WAIT;
        let (x, y) = loop {
            let contents = screen.contents();
            let found = contents.lines().enumerate().find_map(|(y, line)| {
                line.contains(row)
                    .then(|| line.find(words).map(|at| (line[..at].chars().count(), y)))
                    .flatten()
            });
            if let Some(found) = found {
                break found;
            }
            assert!(
                Instant::now() < deadline,
                "{words:?} by {row:?}:\n{contents}"
            );
            std::thread::sleep(Duration::from_millis(50));
        };
        let (x, y) = (x + 2, y + 1);
        screen.send(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
    };
    // The lead's implementation, given to it.
    click_in_row(&mut screen, "Implement the calibration", "[Give to");
    screen.wait_for("[Give]");
    click_on(&mut screen, "[Give]");
    screen.wait_for("Gave “Implement the calibration”");
    // The lead pulls it and finishes it, from its own process.
    let run = |who: &str, script: &str| -> String {
        let out = home.path().join(format!("{who}.out"));
        let _ = std::fs::remove_file(&out);
        std::fs::write(home.path().join(format!("{who}.sh")), script).unwrap();
        let until = Instant::now() + WAIT;
        loop {
            if let Ok(text) = std::fs::read_to_string(&out) {
                return text;
            }
            assert!(Instant::now() < until, "{who} never ran {script}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    std::fs::write(root.join("calibration.txt"), "offset 0.2\n").unwrap();
    let did = run(
        "lead",
        &format!(
            "set -e\ncellix harness native pull {implement} 1\n\
             cellix harness native ack {implement} 1\n\
             cellix harness native finish {implement} 1 --summary 'Calibrated' \
             --artifact calibration.txt\n"
        ),
    );
    assert!(did.ends_with("exit=0\n"), "{did}");
    assert_eq!(json(&["native", "show", &implement])["state"], "reported");

    // The review is ready, and goes to the reviewer through the lead.
    // Its number before it leaves the title cut short at this width.
    click_in_row(&mut screen, "#3 Review the calib", "[Give to");
    screen.wait_for("[Give]");
    click_on(&mut screen, "[Give]");
    screen.wait_for("Gave “Review the calibration”");
    let shown = json(&["native", "show", &review]);
    assert_eq!(shown["leader"]["name"], lead.as_str(), "{shown}");
    assert_eq!(shown["worker"]["name"], reviewer.as_str(), "{shown}");
    assert_eq!(shown["worker"]["provider"], "codex", "{shown}");
    assert_eq!(shown["state"], "delegated", "{shown}");
    // In the reviewer's inbox, for it to pull.
    let inbox = run("reviewer", "cellix harness native inbox\n");
    assert!(inbox.ends_with("exit=0\n"), "{inbox}");
    assert!(inbox.contains(&review), "{inbox}");
    assert!(
        inbox.contains("\"next\":\"pull\"") || inbox.contains("\"next\": \"pull\""),
        "{inbox}"
    );
    // The reviewer reports it done in one command, by the to-do's number, from its own
    // process: Cellix pulls, acknowledges and finishes it as the five commands did.
    let did = run(
        "reviewer",
        "cellix harness done 3 --summary 'The offset holds' --artifact calibration.txt\n",
    );
    assert!(did.ends_with("exit=0\n"), "{did}");
    assert!(did.contains("#3 is reported done"), "{did}");
    assert_eq!(json(&["native", "show", &review])["state"], "reported");
    // What stops an agent reaches the person in Manage harness, under Now, until cleared.
    let did = run(
        "reviewer",
        "cellix harness report 'The scale fixture is missing' --task 3\n",
    );
    assert!(did.ends_with("exit=0\n"), "{did}");
    screen.wait_for("REPORTED BY AGENTS");
    screen.wait_for("The scale fixture is missing");
    click_in_row(&mut screen, "· about #3", "[Clear");
    let until = Instant::now() + WAIT;
    while screen.contents().contains("The scale fixture is missing") {
        assert!(
            Instant::now() < until,
            "not cleared:\n{}",
            screen.contents()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The Brief's Give, to the harness's lead from its ▾, makes the recommendation a to-do pinned
/// to the approved revision and opens Manage harness on it under To assign, to give out with
/// a press: no terminal tab asks to type confirm, as `cellix harness schedule-brief` does.
#[test]
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn scheduling_brief_work_in_the_app_pins_it_and_opens_manage_harness() {
    use serde_json::Value;
    use std::process::Command;
    let project = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(project.path()).unwrap();
    std::fs::write(root.join("README.md"), "# Baseline\n").unwrap();
    let home = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let env = [("HOME", home.path()), ("XDG_CACHE_HOME", cache.path())];
    let bin = env!("CARGO_BIN_EXE_cellix");
    let cli = |args: &[&str]| {
        Command::new(bin)
            .args(args)
            .envs(env)
            .current_dir(&root)
            .output()
            .unwrap()
    };
    let json = |args: &[&str]| {
        let out = cli(args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let proposal = cellix::harness::preview("Check the baseline", &[], &[], None).unwrap();
    cellix::harness::save(&root, &proposal).unwrap();
    let mut approve = Screen::start_with(&root, &["harness", "approve"], &env);
    approve.wait_for("Type approve");
    approve.send(b"approve\r");
    approve.wait_exit();
    assert!(cli(&["harness", "track"]).status.success());
    let revision = json(&["harness", "revisions"])["head"]
        .as_str()
        .unwrap()
        .to_string();

    let mut screen = Screen::start_with(&root, &[], &env);
    screen.wait_for("README.md");
    screen.send(b"\x1b[112;6u");
    screen.wait_for("Type to search");
    screen.send(b"Track this workspace");
    screen.wait_for("Compass: Track this workspace");
    std::thread::sleep(Duration::from_millis(200));
    screen.send(b"\r");
    screen.wait_for("THIS PROJECT");
    click_on(&mut screen, "Brief");
    screen.wait_for("Findings");
    // The recommendations are under the fold of a 30-row terminal, below Ask Compass and
    // the findings: the wheel brings them up.
    let (x, y) = place_of(&screen, "Findings");
    for _ in 0..20 {
        screen.send(format!("\x1b[<65;{};{}M", x + 2, y + 1).as_bytes());
        std::thread::sleep(Duration::from_millis(30));
    }
    screen.wait_for("[Give to");
    click_on(&mut screen, "v]");
    screen.wait_for("picks the role");
    click_on(&mut screen, "picks the role");
    screen.wait_for("TO ASSIGN");
    // Nobody leads yet, which is said where it was pressed.
    screen.wait_for("Start the lead first");
    let text = screen.contents();
    assert!(text.contains("[Give to"), "{text}");
    assert!(!text.contains("Type confirm"), "no terminal asks: {text}");
    let report = json(&["compass", "brief", ".", "--json"]);
    let states = report["recommendation_states"].as_object().unwrap();
    assert_eq!(states.len(), 1, "{report}");
    let (id, _) = states.iter().next().unwrap();
    let history = json(&["harness", "revisions"]);
    assert_eq!(
        history["head"].as_str(),
        Some(revision.as_str()),
        "{history}"
    );
    let pinned = cli(&["harness", "native", "show", &format!("brief-{id}")]);
    assert!(
        pinned.status.success(),
        "{}",
        String::from_utf8_lossy(&pinned.stderr)
    );
}

#[cfg(unix)]
fn desktop_sessions(dir: &Path) -> Vec<(String, String)> {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
        .env("XDG_CACHE_HOME", test_cache(dir))
        .arg("--desktop-sessions")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
#[cfg(unix)]
fn desktop_picker_opens_only_the_chosen_folder() {
    for create in [false, true] {
        let home = project();
        let base = home.path().canonicalize().unwrap();
        let folder = base.join("projects").join("café tools");
        std::fs::create_dir(base.join("projects")).unwrap();
        if !create {
            std::fs::create_dir(&folder).unwrap();
            std::fs::write(folder.join("picked.txt"), "already here").unwrap();
        }
        let mut screen =
            Screen::start_with(&base, &["--desktop-pick", "dark", "."], &[("HOME", &base)]);
        let picker = "\x1b]777;cellix;1;picker\x1b\\";
        wait_written(&mut screen, picker.as_bytes());
        screen.wait_for("Folder or path to open or create");
        screen.wait_for("~/projects");
        assert!(!cellix_agent::socket_path(&base).exists());
        assert!(desktop_sessions(&base).is_empty());
        screen.send(b"proj\t");
        screen.wait_for("~/projects/");
        if create {
            screen.send("café tools".as_bytes());
            screen.wait_for("Create folder ~/projects/café tools and open it");
            assert!(!folder.exists());
            screen.send(b"\r");
        } else {
            click_on(&mut screen, "~/projects/café tools");
        }
        let ready = "\x1b]777;cellix;1;ready;";
        wait_written(&mut screen, ready.as_bytes());
        let bytes = screen.all.lock().unwrap().clone();
        let wire = String::from_utf8_lossy(&bytes);
        let mut path = String::new();
        for byte in folder.to_str().unwrap().bytes() {
            use std::fmt::Write;
            write!(path, "{byte:02x}").unwrap();
        }
        let report = format!("\x1b]777;cellix;1;folder;{path}\x1b\\");
        let at = wire.find(&report).unwrap();
        assert!(wire.find(picker).unwrap() < at && at < wire.find(ready).unwrap());
        assert_eq!(wire.matches("\x1b[?1049h").count(), 1);
        assert!(folder.is_dir());
        assert!(!folder.join(".git").exists());
        assert!(!cellix_agent::socket_path(&base).exists());
        let sessions = desktop_sessions(&base);
        assert_eq!(sessions.len(), 1);
        assert_eq!(Path::new(&sessions[0].0), folder);
        if !create {
            screen.wait_for("picked.txt");
        }
        desktop_quit(&mut screen, b"\x1b[113;8u");
    }
}

#[test]
#[cfg(unix)]
fn desktop_picker_lists_live_folders_once_and_cancels_without_opening_home() {
    let home = project();
    let base = home.path().canonicalize().unwrap();
    let existing = base.join("active");
    std::fs::create_dir(&existing).unwrap();
    let mut editor =
        Screen::start_with(&base, &["--desktop", "light", "active"], &[("HOME", &base)]);
    wait_written(&mut editor, b"777;cellix;1;ready;");
    let before = desktop_sessions(&base);
    assert_eq!(before.len(), 1);
    let mut screen =
        Screen::start_with(&base, &["--desktop-pick", "auto", "."], &[("HOME", &base)]);
    wait_written(&mut screen, b"\x1b]777;cellix;1;picker\x1b\\");
    screen.wait_for("running");
    assert_eq!(screen.contents().matches("~/active").count(), 1);
    screen.send(b"~/cancelled");
    screen.wait_for("Create folder ~/cancelled and open it");
    screen.send(b"\x1b");
    wait_written(&mut screen, b"\x1b]777;cellix;1;cancelled\x1b\\");
    screen.wait_exit();
    let bytes = screen.all.lock().unwrap().clone();
    let wire = String::from_utf8_lossy(&bytes);
    assert!(!wire.contains("777;cellix;1;folder;"));
    assert!(!wire.contains("777;cellix;1;ready;"));
    assert!(!base.join("cancelled").exists());
    assert!(!base.join(".cellix").exists());
    assert!(!cellix_agent::socket_path(&base).exists());
    assert_eq!(desktop_sessions(&base), before);
    editor.send(b"\x1b[44;5u");
    editor.wait_for("Appearance");
}

#[test]
#[cfg(unix)]
fn desktop_discovery_finds_a_terminal_editor_without_starting_or_replacing_it() {
    let dir = project();
    assert!(desktop_sessions(dir.path()).is_empty());
    let mut terminal = Screen::start(dir.path(), &["hello.txt"]);
    terminal.wait_for("hello from a file");
    let sessions = desktop_sessions(dir.path());
    assert_eq!(sessions.len(), 1);
    let (path, runtime) = &sessions[0];
    assert_eq!(Path::new(path), dir.path().canonicalize().unwrap());
    assert_eq!(desktop_sessions(dir.path()), sessions);
    // A forged marker in another cache folder must never produce a second row.
    let forged = Path::new(&test_cache(dir.path())).join("cellix/sessions/forged");
    std::fs::create_dir_all(&forged).unwrap();
    std::fs::write(forged.join("project"), path).unwrap();
    assert_eq!(desktop_sessions(dir.path()), sessions);
    let mut desktop = Screen::start(dir.path(), &["--desktop-attach", runtime, "auto", path]);
    wait_written(
        &mut desktop,
        format!("777;cellix;1;ready;{runtime}").as_bytes(),
    );
}

#[test]
#[cfg(unix)]
fn desktop_reports_a_lost_broker_after_a_successful_attachment() {
    use std::process::{Command, Stdio};
    let dir = project();
    let root = dir.path().canonicalize().unwrap();
    let mut broker = Command::new(env!("CARGO_BIN_EXE_cellix"))
        .arg("workspace-broker")
        .arg(&root)
        .env("XDG_CACHE_HOME", test_cache(dir.path()))
        // The home Screen gives the Cellix it serves, never the person's own.
        .env("HOME", {
            let home = format!("{}/home", test_cache(dir.path()));
            let _ = std::fs::create_dir_all(&home);
            home
        })
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + WAIT;
    while !cellix_agent::socket_path(&root).exists() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut desktop = Screen::start(dir.path(), &["--desktop", "dark", "."]);
    wait_written(&mut desktop, b"777;cellix;1;ready;");
    broker.kill().unwrap();
    broker.wait().unwrap();
    assert_eq!(desktop.wait_end().exit_code(), 78);
}

#[test]
#[cfg(unix)]
fn desktop_takes_input_after_the_original_terminal_hangs_up() {
    let dir = project();
    let mut original = Screen::start(dir.path(), &["hello.txt"]);
    original.wait_for("hello from a file");
    // Match Desktop discovery, then require this exact broker on attachment.
    use std::io::{BufRead, BufReader};
    let root = dir.path().canonicalize().unwrap();
    let mut stream =
        std::os::unix::net::UnixStream::connect(cellix_agent::socket_path(&root)).unwrap();
    stream.set_read_timeout(Some(WAIT)).unwrap();
    writeln!(
        stream,
        "attach {{\"protocol\":1,\"version\":\"{}\",\"passive\":true}}",
        env!("CARGO_PKG_VERSION")
    )
    .unwrap();
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).unwrap();
    let welcome: serde_json::Value = serde_json::from_str(&line).unwrap();
    let token = welcome["runtime"].as_str().unwrap();
    let mut desktop = Screen::start(dir.path(), &["--desktop-attach", token, "dark", "."]);
    wait_written(
        &mut desktop,
        format!("777;cellix;1;ready;{token}").as_bytes(),
    );
    original.close();
    original.wait_exit();
    desktop.send(b"\x1b[44;5u");
    desktop.wait_for("Appearance");
    desktop.send(b"\x1b[44;5u");
    desktop.wait_gone("Appearance");
}

/// The incident of 13 December 2026: Codex ran mid-turn in the side pane of a Cellix in
/// Ghostty, the person opened the folder in Desktop, then Ghostty was force-quit, which took
/// Codex's host with it. Desktop's Retry found the tab stopped and could only start a blank
/// Codex, though the conversation went on in Codex's own server.
///
/// Here Desktop opens the folder while the terminal's Cellix still runs it, and joins the same
/// Codex process, starting none of its own; the terminal's Cellix is then ended as a quitting
/// terminal ends it, and that process runs on in Desktop. Its host is then killed outright, as
/// the force quit killed it, and Desktop opened again offers the stopped tab back to resume:
/// the stand-in never ran Cellix's hooks, as Codex without Cellix's plugin doesn't, and Cellix
/// finds its conversation where Codex keeps it and starts `codex resume <id>`.
#[test]
#[cfg(unix)]
fn desktop_takes_over_a_terminals_codex_and_resumes_its_conversation_once_its_host_is_lost() {
    let dir = project();
    let root = dir.path().canonicalize().unwrap();
    let home = tempfile::tempdir().unwrap();
    let codex_home = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    let pids = bin.path().join("pids");
    let args = bin.path().join("args");
    // Starts a conversation as Codex does, with no word to Cellix, and says its process.
    let script = format!(
        "#!/bin/sh\necho \"codex $*\" >> '{args}'\necho $$ >> '{pids}'\n\
         if [ \"$1\" != resume ]; then\n\
         day=\"$CODEX_HOME/sessions/2026/12/13\"; mkdir -p \"$day\"\n\
         printf '{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"conv-pty\",\"cwd\":\"%s\",\
         \"thread_source\":\"user\"}}}}\\n' \"$PWD\" > \"$day/rollout-2026-12-13T08-59-36-conv-pty.jsonl\"\n\
         fi\necho \"stand-in codex $* pid $$\"\nexec sleep 600\n",
        args = args.display(),
        pids = pids.display()
    );
    let program = bin.path().join("codex");
    crate::test_program::write_program(&program, script).unwrap();
    let cellix = Path::new(env!("CARGO_BIN_EXE_cellix")).parent().unwrap();
    let path = std::env::join_paths([bin.path(), cellix, Path::new("/usr/bin"), Path::new("/bin")])
        .unwrap();
    let path = std::path::PathBuf::from(path);
    // Short, since a socket's path has to fit in about a hundred bytes.
    let cache = tempfile::Builder::new()
        .prefix("cxh")
        .tempdir_in("/tmp")
        .unwrap();
    let env = [
        ("HOME", home.path()),
        ("XDG_CACHE_HOME", cache.path()),
        ("CODEX_HOME", codex_home.path()),
        ("TMUX", Path::new("")),
        ("PATH", path.as_path()),
    ];
    let started = || -> Vec<i32> {
        let text = std::fs::read_to_string(&pids).unwrap_or_default();
        text.lines()
            .map(|line| line.trim().parse().unwrap())
            .collect()
    };
    // SAFETY: a signal of 0 sends nothing; it only asks whether the process is there.
    let alive = |pid: i32| unsafe { libc::kill(pid, 0) } == 0;
    let press = |screen: &mut Screen, words: &str| {
        let (x, y) = cell_of(screen, words).unwrap_or_else(|| panic!("no {words}"));
        let x = x + 1;
        screen.send(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
    };

    let mut terminal = Screen::start_with(&root, &["hello.txt"], &env);
    terminal.wait_for("hello from a file");
    terminal.send(b"\x1b[112;6u");
    terminal.wait_for("Type to search");
    terminal.send(b"Open Codex");
    terminal.wait_for("Agent: Open Codex");
    std::thread::sleep(Duration::from_millis(200));
    terminal.send(b"\r");
    terminal.wait_for("stand-in codex");
    let codex = started()[0];

    // Desktop opens the folder as it opens any, with the terminal's Cellix still on it.
    let mut desktop = Screen::start_with(&root, &["--desktop", "light", "."], &env);
    wait_written(&mut desktop, b"777;cellix;1;ready;");
    desktop.wait_for(&format!("pid {codex}"));
    assert_eq!(started(), [codex], "Desktop started a Codex of its own");

    // The terminal's Cellix is ended; the Codex it showed runs on, in Desktop.
    terminal.signal(libc::SIGTERM);
    terminal.wait_exit();
    std::thread::sleep(Duration::from_millis(500));
    assert!(alive(codex), "Codex went with the terminal");
    assert!(
        desktop.child.try_wait().unwrap().is_none(),
        "Desktop's Cellix ended"
    );
    desktop.wait_for(&format!("pid {codex}"));

    // Its host is killed outright, and Codex with it.
    let hosts = format!("session-host {}", cache.path().display());
    let _ = std::process::Command::new("pkill")
        .args(["-9", "-f", &hosts])
        .status();
    let deadline = Instant::now() + WAIT;
    while alive(codex) {
        assert!(Instant::now() < deadline, "Codex outlived its host");
        std::thread::sleep(Duration::from_millis(50));
    }
    desktop.close();
    let _ = desktop.wait_end();

    // Desktop's Retry: Cellix opened again finds the tab stopped and resumes its conversation.
    let mut retry = Screen::start_with(&root, &["--desktop", "light", "."], &env);
    wait_written(&mut retry, b"777;cellix;1;ready;");
    retry.wait_for("The conversation is saved");
    press(&mut retry, "Resume");
    retry.wait_for("stand-in codex resume conv-pty");
    let said = std::fs::read_to_string(&args).unwrap();
    assert_eq!(said.lines().last(), Some("codex resume conv-pty"), "{said}");

    let _ = std::process::Command::new("pkill")
        .args(["-f", &cache.path().display().to_string()])
        .status();
    retry.close();
    let _ = retry.wait_end();
}

/// Quitting a terminal's Cellix while Desktop shows the same workspace says so, and its first
/// choice closes the terminal's window only: the agent runs on, the same process, on screen in
/// Desktop. Stopping it everywhere is still offered, but never first. On 13 December 2026 the
/// person quit the terminal's Cellix with Stop while Desktop showed its Codex, and lost it.
#[test]
#[cfg(unix)]
fn quitting_a_terminal_while_desktop_shows_the_workspace_leaves_its_agents_running() {
    let dir = project();
    let root = dir.path().canonicalize().unwrap();
    let home = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    let pids = bin.path().join("pids");
    let script = format!(
        "#!/bin/sh\necho $$ >> '{}'\necho \"stand-in codex pid $$\"\nexec sleep 600\n",
        pids.display()
    );
    let program = bin.path().join("codex");
    crate::test_program::write_program(&program, script).unwrap();
    let cellix = Path::new(env!("CARGO_BIN_EXE_cellix")).parent().unwrap();
    let path = std::env::join_paths([bin.path(), cellix, Path::new("/usr/bin"), Path::new("/bin")])
        .unwrap();
    let path = std::path::PathBuf::from(path);
    // Short, since a socket's path has to fit in about a hundred bytes.
    let cache = tempfile::Builder::new()
        .prefix("cxs")
        .tempdir_in("/tmp")
        .unwrap();
    let env = [
        ("HOME", home.path()),
        ("XDG_CACHE_HOME", cache.path()),
        ("TMUX", Path::new("")),
        ("PATH", path.as_path()),
    ];
    // SAFETY: a signal of 0 sends nothing; it only asks whether the process is there.
    let alive = |pid: i32| unsafe { libc::kill(pid, 0) } == 0;

    let mut terminal = Screen::start_with(&root, &["hello.txt"], &env);
    terminal.wait_for("hello from a file");
    terminal.send(b"\x1b[112;6u");
    terminal.wait_for("Type to search");
    terminal.send(b"Open Codex");
    terminal.wait_for("Agent: Open Codex");
    std::thread::sleep(Duration::from_millis(200));
    terminal.send(b"\r");
    terminal.wait_for("stand-in codex");
    let codex: i32 = std::fs::read_to_string(&pids)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let mut desktop = Screen::start_with(&root, &["--desktop", "light", "."], &env);
    wait_written(&mut desktop, b"777;cellix;1;ready;");
    desktop.wait_for(&format!("pid {codex}"));

    // Quitting the terminal's Cellix says Desktop shows the workspace too, and Enter takes
    // the first choice, which closes this window only.
    terminal.send(b"\x11");
    terminal.wait_for("Cellix Desktop is also showing this workspace");
    terminal.wait_for("Close Here Only");
    terminal.wait_for("Stop Everywhere");
    terminal.send(b"\r");
    terminal.wait_exit();
    std::thread::sleep(Duration::from_millis(3500));
    assert!(alive(codex), "the agent Desktop showed was stopped");
    assert!(
        desktop.child.try_wait().unwrap().is_none(),
        "Desktop's Cellix ended"
    );
    desktop.wait_for(&format!("pid {codex}"));

    let _ = std::process::Command::new("pkill")
        .args(["-f", &cache.path().display().to_string()])
        .status();
    desktop.close();
    let _ = desktop.wait_end();
}

#[test]
#[cfg(unix)]
fn desktop_announces_identity_after_paint_and_rejects_a_different_runtime() {
    let dir = project();
    let mut screen = Screen::start(dir.path(), &["--desktop", "light", "."]);
    let ready = b"\x1b]777;cellix;1;ready;";
    wait_written(&mut screen, ready);
    let bytes = screen.all.lock().unwrap().clone();
    let at = bytes.windows(ready.len()).position(|w| w == ready).unwrap();
    let token = std::str::from_utf8(&bytes[at + ready.len()..at + ready.len() + 32]).unwrap();
    assert!(token.bytes().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(
        desktop_sessions(dir.path()),
        [(
            dir.path().canonicalize().unwrap().display().to_string(),
            token.to_owned()
        )]
    );
    let mut other = Screen::start(
        dir.path(),
        &["--desktop-attach", &"f".repeat(32), "auto", "."],
    );
    wait_written(&mut other, b"777;cellix;1;mismatch");
    assert_eq!(other.wait_end().exit_code(), 78);
    let mut restored = Screen::start(dir.path(), &["--desktop-attach", token, "dark", "."]);
    wait_written(
        &mut restored,
        format!("777;cellix;1;ready;{token}").as_bytes(),
    );
}

/// A Desktop window quit as its broker answers late, as one on a loaded machine can: the first
/// look at the windows elsewhere gets no answer in time and the next one does, so the Stop it
/// agreed to can't be told to stand, and nothing quits. The window says so, and a quit given
/// again, as a person would, ends it well.
#[test]
#[cfg(unix)]
fn a_desktop_quit_refused_as_the_windows_elsewhere_went_unchecked_is_quit_again() {
    let dir = project();
    let late = dir.path().join("late");
    std::fs::write(&late, "0").unwrap();
    let mut screen = Screen::start_with(
        dir.path(),
        &["--desktop", "dark", "."],
        &[("CELLIX_WINDOWS_LATE_FOR_TEST", &late)],
    );
    wait_written(&mut screen, b"\x1b]777;cellix;1;ready;");
    // Both tries of the first look come too late; the second look is answered.
    std::fs::write(&late, "2").unwrap();
    let quit = b"\x1b[113;8u";
    assert!(
        desktop_quit_refused(&mut screen, quit),
        "the first quit wasn't refused:\n{}",
        screen.story()
    );
    let left = std::fs::read_to_string(&late).unwrap();
    assert_eq!(
        left.trim(),
        "0",
        "the late answers weren't the first quit's"
    );
    // None is made late from here, but the machine can be late by itself, as GitHub's Mac was
    // once: a quit refused for that, and said to be, is given once more (#325).
    desktop_quit_within(&mut screen, quit, 2);
}

/// Desktop's quit, `key`, given as a person gives it, and Cellix required to end with 0. A quit
/// refused because the windows showing the workspace elsewhere couldn't be checked, as where a
/// loaded machine's broker doesn't answer in time, is given again, three in all at most, where
/// the screen says exactly that; one refused for any other reason fails.
#[cfg(unix)]
fn desktop_quit(screen: &mut Screen, key: &[u8]) {
    desktop_quit_within(screen, key, 3);
}

/// `desktop_quit`, in `most` quits at most.
#[cfg(unix)]
fn desktop_quit_within(screen: &mut Screen, key: &[u8], most: usize) {
    for _ in 0..most {
        if !desktop_quit_refused(screen, key) {
            return;
        }
    }
    let story = screen.story();
    panic!("cellix refused every quit:\n{}\n{story}", screen.contents());
}

/// One of `desktop_quit`'s quits: whether it was refused as the windows elsewhere couldn't be
/// checked, or Cellix ended with 0. The notice of a quit refused before is taken away first, so
/// the one the screen must show is this quit's own: Desktop's quit isn't a key to the workspace,
/// so the old notice stayed through it, and stood for a refusal that said nothing.
#[cfg(unix)]
fn desktop_quit_refused(screen: &mut Screen, key: &[u8]) -> bool {
    const UNCHECKED: &str =
        "The other windows showing this workspace couldn't be checked: nothing was stopped";
    const REFUSED: &[u8] = b"\"quit_result\":\"cancelled\"";
    if screen.contents().contains(UNCHECKED) {
        // Any key to the workspace takes it away: the left arrow, which changes nothing here.
        screen.send(b"\x1b[D");
        screen.wait_gone(UNCHECKED);
    }
    let from = screen.all.lock().unwrap().len();
    screen.send(key);
    let deadline = Instant::now() + WAIT;
    loop {
        if screen.child.try_wait().unwrap().is_some() {
            screen.wait_exit();
            return false;
        }
        let refused =
            (screen.all.lock().unwrap()[from..].windows(REFUSED.len())).any(|w| w == REFUSED);
        if refused {
            break;
        }
        if Instant::now() > deadline {
            let story = screen.story();
            panic!(
                "cellix neither quit nor refused:\n{}\n{story}",
                screen.contents()
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    screen.wait_for(UNCHECKED);
    true
}

#[test]
#[cfg(unix)]
fn desktop_quit_flushes_the_result_before_the_pty_closes() {
    for (key, result) in [("\x1b[113;8u", "stopped"), ("\x1b[107;8u", "kept")] {
        let dir = project();
        let mut screen = Screen::start(dir.path(), &["--desktop", "dark", "."]);
        wait_written(&mut screen, b"\x1b]777;cellix;1;state;");
        desktop_quit(&mut screen, key.as_bytes());
        wait_written(
            &mut screen,
            format!("\"quit_result\":\"{result}\"}}\x1b\\").as_bytes(),
        );
    }
}

/// Two windows on one folder share one terminal-browser socket path, and the newer takes it.
/// When the newer closes it takes the file away, and the older, still running, must have it
/// back within moments: a `hello` on it is answered. Run in a temp folder of its own, so the
/// person's sockets aren't touched.
#[test]
#[cfg(unix)]
fn pty_an_older_window_takes_the_browser_socket_back_when_the_newer_one_closes() {
    browser_in_two_windows("local", false);
}

#[test]
#[cfg(unix)]
fn pty_an_older_window_recovers_the_browser_socket_after_an_abrupt_quit() {
    browser_in_two_windows("local", true);
}

#[test]
#[cfg(unix)]
fn pty_two_clients_share_the_same_browser_socket_until_both_leave() {
    browser_in_two_windows("process", false);
}

#[cfg(unix)]
fn browser_in_two_windows(mode: &str, abrupt: bool) {
    use std::io::{BufRead, BufReader};
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::os::unix::net::UnixStream;
    let dir = project();
    let temp = tempfile::Builder::new()
        .prefix("cxb")
        .tempdir_in("/tmp")
        .unwrap();
    let own = temp.path().join("tmp");
    std::fs::create_dir(&own).unwrap();
    std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o700)).unwrap();
    let env = [
        ("TMPDIR", own.as_path()),
        ("CELLIX_APART", Path::new("session")),
        ("CELLIX_SERVER", Path::new(mode)),
    ];
    // The socket's file, once there: the only `*.browser.sock` in this run's temp folder.
    let socket = || -> Option<std::path::PathBuf> {
        let folder = std::fs::read_dir(&own)
            .ok()?
            .flatten()
            .find(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                name.starts_with("cellix-") && !name.contains("tiles")
            })?
            .path();
        std::fs::read_dir(folder)
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .find(|path| path.to_string_lossy().ends_with(".browser.sock"))
    };
    let wait = |what: &str, done: &dyn Fn() -> bool| {
        let until = Instant::now() + WAIT;
        while !done() {
            assert!(Instant::now() < until, "timed out: {what}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let hello = |path: &Path| -> bool {
        let Ok(mut stream) = UnixStream::connect(path) else {
            return false;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        if writeln!(stream, r#"{{"id":1,"method":"hello"}}"#).is_err() {
            return false;
        }
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).is_ok() && line.contains("cellix")
    };
    let inode = |path: &Path| std::fs::symlink_metadata(path).map(|meta| meta.ino()).ok();

    let mut first = Screen::start_with(dir.path(), &["hello.txt"], &env);
    first.wait_for("hello from a file");
    wait("the first window's socket", &|| socket().is_some());
    let path = socket().unwrap();
    let firsts = inode(&path).unwrap();
    assert!(hello(&path), "the first window answers");

    let mut second = Screen::start_with(dir.path(), &["hello.txt"], &env);
    second.wait_for("hello from a file");
    if mode == "process" {
        assert_eq!(inode(&path), Some(firsts));
    } else {
        wait("the second window to take the socket", &|| {
            inode(&path).is_some_and(|ino| ino != firsts)
        });
    }
    assert!(hello(&path), "the second window answers");

    if abrupt {
        assert!(signal::to_child(&mut *second.child, libc::SIGKILL));
        assert!(!second.wait_end().success());
    } else {
        second.send(b"\x11"); // Ctrl+Q
        second.wait_exit();
    }
    if mode == "process" {
        assert_eq!(inode(&path), Some(firsts));
    }
    // A local window takes its socket back. A server keeps answering throughout.
    let started = Instant::now();
    wait("the first window to take its socket back", &|| hello(&path));
    eprintln!("socket back after {:?}", started.elapsed());
    assert!(started.elapsed() < Duration::from_secs(10));
    first.send(b"\x11");
    first.wait_exit();
}

/// An agent that speaks the Agent Client Protocol, added by its command line in the person's
/// settings, started from the side pane's + menu of the real binary, asked something, its
/// permission answered with a press on the card's Allow, and its edit landing through Cellix.
/// The agent is a stand-in speaking JSON-RPC over its standard input and output.
#[test]
#[cfg(unix)]
fn pty_an_acp_agent_is_started_asked_and_allowed_in_its_tab() {
    let dir = project();
    std::fs::write(dir.path().join("notes.txt"), "remember the milk\n").unwrap();
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join(".config");
    std::fs::create_dir_all(config.join("cellix")).unwrap();
    let fake = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/fake_acp.py");
    let settings = serde_json::json!({"agents": [{
        "name": "Fake ACP",
        "command": format!("python3 -I {fake}"),
        "like": "acp",
    }]});
    std::fs::write(config.join("cellix/settings.json"), settings.to_string()).unwrap();
    let env = [("HOME", home.path()), ("XDG_CONFIG_HOME", config.as_path())];
    // Its server runs the ACP agent, and the side pane's shell.
    let _stop = StopServer::new(dir.path(), &env);
    let mut screen = Screen::start_with(dir.path(), &["notes.txt"], &env);
    screen.wait_for("remember the milk");
    screen.send(b"\x0a"); // Ctrl+J, a terminal in the side pane, with its + after the tab
    let deadline = Instant::now() + WAIT;
    let top = |screen: &Screen| screen.contents().lines().next().unwrap_or("").to_string();
    while !top(&screen).contains(" + ") {
        assert!(Instant::now() < deadline, "no +: {}", screen.contents());
        std::thread::sleep(Duration::from_millis(50));
    }
    let line = top(&screen);
    let column = line[..line.rfind(" + ").unwrap()].chars().count() + 2;
    screen.send(format!("\x1b[<0;{column};1M\x1b[<0;{column};1m").as_bytes());
    click_on(&mut screen, "Fake ACP");
    screen.wait_for("Enter to send");
    screen.send(b"please edit the notes\r");
    screen.wait_for("asks to edit a file");
    // A card takes no press in its first 300 ms (0.39.2); its rows read in that time light
    // Allow, which then stands lit as long again (#185).
    std::thread::sleep(READ);
    let deadline = Instant::now() + WAIT;
    while screen.contents().contains(" to allow") {
        assert!(
            Instant::now() < deadline,
            "its rows never read: {}",
            screen.contents()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(READ);
    let contents = screen.contents();
    let (row, line) = contents
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains("Deny"))
        .unwrap_or_else(|| panic!("no Deny:\n{contents}"));
    let x = line[..line.rfind("Allow").unwrap()].chars().count() + 2;
    let y = row + 1;
    screen.send(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
    screen.wait_for("Done.");
    let deadline = Instant::now() + WAIT;
    let notes = || std::fs::read_to_string(dir.path().join("notes.txt")).unwrap();
    while !notes().contains("edited by the fake agent") {
        assert!(Instant::now() < deadline, "the edit never landed");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(screen.contents().contains("Edit notes.txt"));
    // The editor took the agent's write in, as it takes any agent's.
    screen.wait_for("edited by the fake agent");
    screen.close();
    let _ = screen.wait_end();
}

/// The terminal's word that it went behind another window, cut in two and more than a second
/// late, still counts: a card that comes meanwhile hasn't been seen, so the press that brings
/// the window back doesn't allow it, however long it stood (codex-review on a262b2b98, 2).
#[test]
#[cfg(unix)]
fn a_card_that_came_behind_isnt_allowed_by_the_press_that_comes_back() {
    card_that_comes_behind(|screen, trace| {
        // It goes behind, half said, and the rest late.
        screen.send(b"\x1b[<35;40;15M\x1b[");
        let deadline = Instant::now() + WAIT;
        while !std::fs::read_to_string(trace).is_ok_and(|t| t.contains("gives up on")) {
            assert!(Instant::now() < deadline, "never gave up on it");
            std::thread::sleep(Duration::from_millis(20));
        }
        screen.send(b"O");
    });
}

/// Nor where the window goes behind again while Cellix asks the terminal its colour, as it does
/// on coming back: that question's wait read the word of it, and lost it (to-do #314).
#[test]
#[cfg(unix)]
fn a_window_that_goes_behind_as_the_colour_is_asked_is_behind() {
    card_that_comes_behind(|screen, _| {
        come_back_asked(screen, b"\x1b[I");
        screen.send(b"\x1b[O");
    });
}

/// A card that comes once `leave` has the window go behind, and the press that brings it back.
#[cfg(unix)]
fn card_that_comes_behind(leave: impl FnOnce(&mut Screen, &Path)) {
    let dir = project();
    let file = dir.path().join("notes.txt");
    std::fs::write(&file, "remember the milk\n").unwrap();
    std::fs::write(dir.path().join("fake_acp_plan.json"), r#"{"after": 4}"#).unwrap();
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join(".config");
    std::fs::create_dir_all(config.join("cellix")).unwrap();
    let fake = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/fake_acp.py");
    let settings = serde_json::json!({"agents": [{
        "name": "Fake ACP",
        "command": format!("python3 -I {fake}"),
        "like": "acp",
    }]});
    std::fs::write(config.join("cellix/settings.json"), settings.to_string()).unwrap();
    let trace = home.path().join("trace.txt");
    let env = [
        ("HOME", home.path()),
        ("XDG_CONFIG_HOME", config.as_path()),
        ("CELLIX_INPUT_TRACE", trace.as_path()),
    ];
    let _stop = StopServer::new(dir.path(), &env);
    let mut screen = Screen::start_with(dir.path(), &["notes.txt"], &env);
    screen.wait_for("remember the milk");
    screen.send(b"\x0a"); // Ctrl+J, a terminal in the side pane, with its + after the tab
    let deadline = Instant::now() + WAIT;
    let top = |screen: &Screen| screen.contents().lines().next().unwrap_or("").to_string();
    while !top(&screen).contains(" + ") {
        assert!(Instant::now() < deadline, "no +: {}", screen.contents());
        std::thread::sleep(Duration::from_millis(50));
    }
    let line = top(&screen);
    let column = line[..line.rfind(" + ").unwrap()].chars().count() + 2;
    screen.send(format!("\x1b[<0;{column};1M\x1b[<0;{column};1m").as_bytes());
    click_on(&mut screen, "Fake ACP");
    screen.wait_for("Enter to send");
    screen.send(b"please edit the notes\r");
    std::thread::sleep(READ);
    // Then the agent asks.
    leave(&mut screen, &trace);
    assert!(
        !screen.contents().contains("asks to edit a file"),
        "too early"
    );
    screen.wait_for("asks to edit a file");
    std::thread::sleep(READ * 5);
    let allow = |screen: &Screen| {
        let contents = screen.contents();
        let (row, line) = (contents.lines().enumerate())
            .find(|(_, line)| line.contains("Deny"))
            .unwrap_or_else(|| panic!("no Deny:\n{contents}"));
        let column = line[..line.rfind("Allow").unwrap()].chars().count() + 2;
        format!("\x1b[<0;{column};{0}M\x1b[<0;{column};{0}m", row + 1)
    };
    let press = allow(&screen);
    screen.send(format!("\x1b[I{press}").as_bytes());
    std::thread::sleep(READ * 3);
    let notes = || std::fs::read_to_string(&file).unwrap();
    let shown = screen.contents();
    assert_eq!(notes(), "remember the milk\n", "allowed unseen:\n{shown}");
    assert!(!shown.contains("Done."), "allowed unseen:\n{shown}");
    assert!(shown.contains("Nothing was done"), "not said:\n{shown}");
    // Its rows are looked at twice a second: once they've stood 300 ms in front, Allow is lit,
    // and that stands as long again before it takes a press.
    let deadline = Instant::now() + WAIT;
    while screen.contents().contains(" to allow") {
        let shown = screen.contents();
        assert!(Instant::now() < deadline, "its rows never read:\n{shown}");
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(READ);
    assert_eq!(notes(), "remember the milk\n", "allowed by no press");
    // In front and read, it's allowed.
    let press = allow(&screen);
    screen.send(press.as_bytes());
    screen.wait_for("Done.");
    screen.close();
    let _ = screen.wait_end();
}

/// The real binary as 0.40 ships it, with a real ACP agent, in each server mode: the agent's
/// command, asked in its tab, takes Deny and Go to Tab on its Notifications row, never Allow,
/// and the row doesn't name the command (#172; `ROW_ALLOWS` off, claude-1). Deny pressed in
/// the read that brings it under the pointer does nothing and says so; pressed once it has
/// stood, it reaches the agent, which leaves its file.
#[test]
#[cfg(unix)]
fn pty_deny_on_the_layer_answers_a_real_agent_through_the_server() {
    layer_answers_an_agent("");
}

#[test]
#[cfg(unix)]
fn pty_deny_on_the_layer_answers_a_real_agent_in_its_own_process() {
    layer_answers_an_agent("local");
}

#[cfg(unix)]
fn layer_answers_an_agent(mode: &str) {
    let dir = project();
    let notes = dir.path().join("notes.txt");
    std::fs::write(&notes, "remember the milk\n").unwrap();
    let plan = r#"{"call": {"kind": "execute", "title": "Run the cleanup",
        "rawInput": {"command": "make clean"}, "locations": []}}"#;
    std::fs::write(dir.path().join("fake_acp_plan.json"), plan).unwrap();
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join(".config");
    std::fs::create_dir_all(config.join("cellix")).unwrap();
    let fake = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/fake_acp.py");
    let settings = serde_json::json!({"agents": [{
        "name": "Fake ACP",
        "command": format!("python3 -I {fake}"),
        "like": "acp",
    }]});
    std::fs::write(config.join("cellix/settings.json"), settings.to_string()).unwrap();
    let env = [
        ("HOME", home.path()),
        ("XDG_CONFIG_HOME", config.as_path()),
        ("CELLIX_SERVER", Path::new(mode)),
    ];
    let _stop = StopServer::new(dir.path(), &env);
    let mut screen = Screen::start_with(dir.path(), &["notes.txt"], &env);
    screen.wait_for("remember the milk");
    screen.send(b"\x0a"); // Ctrl+J, a terminal in the side pane, with its + after the tab
    let deadline = Instant::now() + WAIT;
    let top = |screen: &Screen| screen.contents().lines().next().unwrap_or("").to_string();
    while !top(&screen).contains(" + ") {
        assert!(Instant::now() < deadline, "no +: {}", screen.contents());
        std::thread::sleep(Duration::from_millis(50));
    }
    let line = top(&screen);
    let column = line[..line.rfind(" + ").unwrap()].chars().count() + 2;
    screen.send(format!("\x1b[<0;{column};1M\x1b[<0;{column};1m").as_bytes());
    click_on(&mut screen, "Fake ACP");
    screen.wait_for("Enter to send");
    screen.send(b"please edit the notes\r");
    screen.wait_for("Run the cleanup");
    screen.send(b"\x1b[112;6u");
    screen.wait_for("Type to search");
    screen.send(b"Show Notifications");
    screen.wait_for("Show Notifications");
    std::thread::sleep(Duration::from_millis(200));
    screen.send(b"\r");
    screen.wait_gone("Type to search");
    // Its row, found by the pointer: the line that shows Go to Tab under it.
    let hover = |screen: &mut Screen, (x, y): (usize, usize)| {
        screen.send(format!("\x1b[<35;{x};{y}M").as_bytes());
    };
    let deadline = Instant::now() + WAIT;
    let (deny, row) = loop {
        assert!(
            Instant::now() < deadline,
            "no Go to Tab:\n{}",
            screen.contents()
        );
        let contents = screen.contents();
        if let Some((row, line)) = (contents.lines().enumerate())
            .find(|(_, line)| line.contains("Go to Tab") && line.contains("Deny"))
        {
            assert!(
                !line.contains("Allow"),
                "no Allow from the list:\n{contents}"
            );
            let under = contents.lines().nth(row + 1).unwrap_or("");
            assert!(
                !under.contains("make clean"),
                "no command named:\n{contents}"
            );
            let x = line[..line.find("Deny").unwrap()].chars().count() + 2;
            break ((x, row + 1), row);
        }
        let places: Vec<(usize, usize)> = (contents.lines().enumerate())
            .filter_map(|(row, line)| {
                let at = line.find("Fake ACP")?;
                Some((line[..at].chars().count() + 2, row + 1))
            })
            .collect();
        for place in places {
            hover(&mut screen, place);
            std::thread::sleep(Duration::from_millis(150));
        }
    };
    // Away, so it goes, and back with the press in the same read: it stood no time at all.
    hover(&mut screen, (1, 1));
    let deadline = Instant::now() + WAIT;
    while screen
        .contents()
        .lines()
        .nth(row)
        .is_some_and(|l| l.contains("Go to Tab"))
    {
        assert!(Instant::now() < deadline, "its buttons stayed");
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(READ);
    let (x, y) = deny;
    screen.send(format!("\x1b[<35;{x};{y}M\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
    screen.wait_for("Nothing was done");
    std::thread::sleep(READ);
    assert!(
        !screen.contents().contains("Not allowed"),
        "too soon: nothing reached the agent"
    );
    // Rested on, past its time: the agent has its answer, and leaves the file.
    std::thread::sleep(READ);
    screen.send(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
    screen.send(b"\x1b");
    screen.wait_for("Not allowed, so I left it.");
    assert_eq!(
        std::fs::read_to_string(&notes).unwrap(),
        "remember the milk\n",
        "Deny: the file as it was"
    );
    screen.close();
    let _ = screen.wait_end();
}

/// A stand-in for Codex that says it has started through Cellix's real hook, run as an agent
/// runs its hooks, from the folder it was started in, and waits.
#[cfg(unix)]
const WORKTREE_CODEX: &str = r#"#!/bin/sh
printf 'fn tax() {}\n' > tax.rs
printf '{"session_id":"cx1","cwd":"%s"}' "$PWD" | cellix hook --agent Codex session-start > /dev/null 2>&1
printf 'stand-in codex up\n'
exec sleep 120
"#;

/// The real binary, with the project's box ticked: Codex started from the Agents tab works
/// in a worktree of its own beside the project, on `agent/codex`, its tab says so, and its
/// hooks, run from that worktree where no Cellix serves, still reach this window, which lists
/// it. The project's own files stay as they were.
#[test]
#[cfg(unix)]
fn pty_an_agent_in_its_own_worktree_reports_to_the_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("shop");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("hello.txt"), "hello from a file\n").unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.email", "t@example.com"]);
    git(&["config", "user.name", "T"]);
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "First"]);
    std::fs::create_dir(root.join(".cellix")).unwrap();
    std::fs::write(
        root.join(".cellix/worktrees.json"),
        r#"{"own_worktree": true, "agents": []}"#,
    )
    .unwrap();
    let home = tempfile::tempdir().unwrap();
    let cache = tempfile::Builder::new()
        .prefix("cxw")
        .tempdir_in("/tmp")
        .unwrap();
    let bin = tempfile::tempdir().unwrap();
    let codex = bin.path().join("codex");
    crate::test_program::write_program(&codex, WORKTREE_CODEX).unwrap();
    let cellix = Path::new(env!("CARGO_BIN_EXE_cellix")).parent().unwrap();
    let path = std::env::join_paths([bin.path(), cellix, Path::new("/usr/bin"), Path::new("/bin")])
        .unwrap();
    let path = std::path::PathBuf::from(path);
    let mut screen = Screen::start_at(
        &root,
        &["hello.txt"],
        &[
            ("XDG_CACHE_HOME", cache.path()),
            ("HOME", home.path()),
            ("XDG_CONFIG_HOME", &home.path().join(".config")),
            ("TMUX", Path::new("")),
            ("CELLIX_AGENT", Path::new("")),
            ("CELLIX_NAME", Path::new("")),
            ("CELLIX_WORKSPACE", Path::new("")),
            ("PATH", path.as_path()),
        ],
        (Colour::default(), Answers::default()),
        (140, 40),
    );
    screen.wait_for("hello from a file");
    screen.send(b"\x1b[112;6u");
    screen.wait_for("Type to search");
    screen.send(b"List Agents");
    screen.wait_for("Agent: List Agents");
    std::thread::sleep(Duration::from_millis(200));
    screen.send(b"\r");
    screen.wait_for("Each in its own worktree");
    screen.wait_for("V Each in its own worktree");
    // START's row for Codex: under it, the box.
    let (_, box_row) = place_of(&screen, "Each in its own worktree");
    let contents = screen.contents();
    let row = (contents.lines().take(box_row).enumerate())
        .filter(|(_, line)| line.contains("Codex"))
        .map(|(row, _)| row)
        .last()
        .unwrap_or_else(|| panic!("no Codex over the box:\n{contents}"));
    let line = contents.lines().nth(row).unwrap();
    let x = line[..line.find("Codex").unwrap()].chars().count() + 2;
    let y = row + 1;
    screen.send(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
    screen.wait_for("agent/codex");
    screen.wait_for("stand-in codex up");
    // Its hook, from the worktree, reached this window: the list has it.
    screen.send(b"\x1b[112;6u");
    screen.wait_for("Type to search");
    screen.send(b"List Agents");
    screen.wait_for("Agent: List Agents");
    std::thread::sleep(Duration::from_millis(200));
    screen.send(b"\r");
    screen.wait_for("IDLE");
    let folder = dir
        .path()
        .canonicalize()
        .unwrap()
        .join("shop.worktrees/agent-codex");
    wait_file(&folder.join("tax.rs"), |text| text.contains("tax"));
    assert!(!root.join("tax.rs").exists(), "the project is untouched");
    drop(screen);
    let _ = std::process::Command::new("pkill")
        .args(["-f", &cache.path().display().to_string()])
        .status();
}

/// The real binary with two stand-in agents in its pane: Claude Code's runs a server on a real
/// port, Codex's starts one on the same port, as `--port N`. Cellix's own look finds it, and
/// the bar says so with both names and the port, before Codex's server says anything.
#[test]
#[cfg(unix)]
fn pty_two_agents_on_one_port_are_named_before_it_fails() {
    let dir = project();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let home = tempfile::tempdir().unwrap();
    let cache = tempfile::Builder::new()
        .prefix("cxp")
        .tempdir_in("/tmp")
        .unwrap();
    let bin = tempfile::tempdir().unwrap();
    let serve = format!(
        "#!/bin/sh\npython3 -c 'import socket,time; s=socket.socket(); \
         s.bind((\"127.0.0.1\",{port})); s.listen(); time.sleep(120)' &\n\
         printf 'stand-in claude serving\\n'\nwait\n"
    );
    let wants = format!(
        "#!/bin/sh\npython3 -c 'import time; time.sleep(120)' --port {port} &\n\
         printf 'stand-in codex starting\\n'\nwait\n"
    );
    for (name, script) in [("claude", serve), ("codex", wants)] {
        let path = bin.path().join(name);
        crate::test_program::write_program(&path, script).unwrap();
    }
    let path =
        std::env::join_paths([bin.path(), Path::new("/usr/bin"), Path::new("/bin")]).unwrap();
    let path = std::path::PathBuf::from(path);
    let mut screen = Screen::start_at(
        dir.path(),
        &["hello.txt"],
        &[
            ("XDG_CACHE_HOME", cache.path()),
            ("HOME", home.path()),
            ("XDG_CONFIG_HOME", &home.path().join(".config")),
            ("TMUX", Path::new("")),
            ("CELLIX_AGENT", Path::new("")),
            ("CELLIX_NAME", Path::new("")),
            ("PATH", path.as_path()),
        ],
        (Colour::default(), Answers::default()),
        (140, 40),
    );
    screen.wait_for("hello from a file");
    for (command, said) in [
        ("Open Claude Code", "stand-in claude serving"),
        ("Open Codex", "stand-in codex starting"),
    ] {
        screen.send(b"\x1b[112;6u");
        screen.wait_for("Type to search");
        screen.send(command.as_bytes());
        screen.wait_for(&format!("Agent: {command}"));
        std::thread::sleep(Duration::from_millis(200));
        screen.send(b"\r");
        screen.wait_for(said);
    }
    // Said once on the bar, with both names and the port, which other news can take over, and
    // kept in Notifications. It's news: no agent waits, so the bar doesn't say one needs the
    // person (24 December 2026; it did until then).
    let both = format!("Codex and Claude Code both want port {port}");
    screen.wait_for(&both);
    let said = screen.contents();
    assert!(!said.contains("needs you"), "{said}");
    screen.send(b"\x1b[112;6u");
    screen.wait_for("Type to search");
    screen.send(b"Show Notifications");
    screen.wait_for("Show Notifications");
    std::thread::sleep(Duration::from_millis(200));
    screen.send(b"\r");
    screen.wait_for("will fail to start or reach Claude Code's");
    screen.wait_for(&both);
    let said = screen.contents();
    assert!(!said.contains("An agent needs you"), "{said}");
    drop(screen);
    let _ = std::process::Command::new("pkill")
        .args(["-f", &cache.path().display().to_string()])
        .status();
}

/// Desktop's Cellix started with a thin PATH, as a command run over SSH is (a shell neither
/// a login nor interactive, which reads none of the startup files) and as launchd starts one:
/// it asks the person's login shell for its PATH, from their home folder, and Start lists
/// the agent only that PATH has. A new workspace over SSH listed none where the terminal ran
/// Claude Code and Codex (0.36.0).
#[test]
#[cfg(unix)]
fn desktop_with_a_thin_path_lists_the_agent_the_login_shell_has() {
    let dir = project();
    let scratch = tempfile::tempdir_in("/tmp").unwrap();
    let scratch = scratch.path().canonicalize().unwrap();
    let home = scratch.join("home");
    let agents = scratch.join("nvm/versions/node/v22.3.0/bin");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&agents).unwrap();
    let write = |path: &Path, text: &str| {
        crate::test_program::write_program(path, text).unwrap();
    };
    write(&agents.join("claude"), "#!/bin/sh\nexec sleep 30\n");
    // The person's login shell: its startup files greet, put the agent's folder on PATH as
    // nvm does, and leave word of where it was asked from; then it runs what -c gives it.
    let shell = scratch.join("login-shell");
    write(
        &shell,
        &format!(
            "#!/bin/sh\necho 'Welcome back!'\npwd > '{s}/asked-from'\n\
             PATH='{a}':\"$PATH\"; export PATH\nfor last; do :; done\nexec /bin/sh -c \"$last\"\n",
            s = scratch.display(),
            a = agents.display()
        ),
    );
    let thin = Path::new("/usr/bin:/bin:/usr/sbin:/sbin");
    let env = [
        ("HOME", home.as_path()),
        ("PATH", thin),
        ("SHELL", shell.as_path()),
        // Nothing has asked for it yet.
        ("CELLIX_SHELL_PATH", Path::new("")),
        // Words on cells, to read, not pictures, even when the test runs inside Desktop.
        ("CELLIX_DESKTOP_PIXELS", Path::new("")),
    ];
    let mut desktop = Screen::start_with(dir.path(), &["--desktop", "dark", "."], &env);
    wait_written(&mut desktop, b"777;cellix;1;ready;");
    let asked = std::fs::read_to_string(scratch.join("asked-from")).unwrap();
    assert_eq!(asked.trim(), home.display().to_string(), "asked from home");
    desktop.send(b"\x1b[112;6u");
    desktop.wait_for("Type to search");
    desktop.send(b"List Agents");
    desktop.wait_for("Agent: List Agents");
    std::thread::sleep(Duration::from_millis(200));
    desktop.send(b"\r");
    desktop.wait_for("ROLES");
    let contents = desktop.contents();
    assert!(
        contents
            .lines()
            .any(|line| line.contains("Claude Code") && line.contains("claude")),
        "Claude Code isn't under Start:\n{contents}"
    );
    assert!(!contents.contains("Couldn't read"), "{contents}");
    desktop.close();
    let _ = desktop.wait_end();
}

/// An interactive startup can ask a question or exit when there's no terminal.
/// The login profile alone may still name an agent, and fnm keeps the other
/// under Application Support even when no shell mentions it.
#[cfg(unix)]
#[test]
fn desktop_finds_agents_after_interactive_shell_startup_exits() {
    let dir = project();
    let scratch = tempfile::tempdir().unwrap();
    let home = scratch.path().join("Local User");
    let write = |path: &Path, text: &str| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        crate::test_program::write_program(path, text).unwrap();
    };
    write(
        &home.join("tools/bin/claude"),
        "#!/bin/sh\necho claude-ready\n",
    );
    write(
        &home.join("Library/Application Support/fnm/node-versions/v22.3.0/installation/bin/codex"),
        "#!/bin/sh\necho codex-ready\n",
    );
    let shell = home.join("login-shell");
    write(
        &shell,
        r#"#!/bin/sh
echo "Welcome!"
if [ "$2" = -i ]; then read answer || exit 1; fi
export PATH='~/tools/bin:/usr/bin:/bin'
for last; do :; done
exec /bin/sh -c "$last"
"#,
    );
    let env = [
        ("HOME", home.as_path()),
        ("PATH", Path::new("/usr/bin:/bin:/usr/sbin:/sbin")),
        ("SHELL", shell.as_path()),
        ("CELLIX_SHELL_PATH", Path::new("")),
        ("CELLIX_DESKTOP_PIXELS", Path::new("")),
    ];
    let mut desktop = Screen::start_with(dir.path(), &["--desktop", "dark", "."], &env);
    wait_written(&mut desktop, b"777;cellix;1;ready;");
    desktop.send(b"\x1b[112;6u");
    desktop.wait_for("Type to search");
    desktop.send(b"List Agents");
    desktop.wait_for("Agent: List Agents");
    desktop.send(b"\r");
    desktop.wait_for("ROLES");
    let contents = desktop.contents();
    for (name, command) in [("Claude Code", "claude"), ("Codex", "codex")] {
        assert!(
            contents
                .lines()
                .any(|line| line.contains(name) && line.contains(command)),
            "Missing {name} under Start in {contents}"
        );
    }
    assert!(!contents.contains("Couldn't read"), "{contents}");
    desktop.close();
    let _ = desktop.wait_end();
}

#[cfg(unix)]
fn server_window(dir: &Path, size: (u16, u16)) -> Screen {
    Screen::start_at(
        dir,
        &["hello.txt"],
        &[
            ("CELLIX_APART", Path::new("session")),
            ("CELLIX_SERVER", Path::new("process")),
        ],
        (Colour::default(), Answers::default()),
        size,
    )
}

/// A first open whose server takes a moment to start, as after an update or on a busy machine,
/// says so on the terminal's empty screen rather than leave it blank, and the line goes when
/// the workspace draws (#116).
#[test]
#[cfg(unix)]
fn pty_a_slow_server_start_says_so_until_the_workspace_draws() {
    let dir = project();
    let mut screen = Screen::start_at(
        dir.path(),
        &["hello.txt"],
        &[
            ("CELLIX_APART", Path::new("session")),
            ("CELLIX_SERVER", Path::new("process")),
            ("CELLIX_SERVE_DELAY_FOR_TEST", Path::new("4000")),
        ],
        (Colour::default(), Answers::default()),
        (100, 30),
    );
    screen.wait_for("Starting the workspace server…");
    assert!(
        !screen.contents().contains("hello from a file"),
        "the workspace isn't there yet"
    );
    screen.wait_for("hello from a file");
    assert!(
        !screen.contents().contains("Starting the workspace server"),
        "the line went:\n{}",
        screen.contents()
    );
    screen.close();
    let _ = screen.wait_end();
}

/// Quitting the last terminal window on a folder asks nothing when nothing runs (#107): the
/// window lets the workspace go, the idle server ends by itself, and the next window has the
/// unsaved edit back, with Undo going on past it to what was saved and before.
#[test]
#[cfg(unix)]
fn pty_quitting_the_last_window_keeps_unsaved_edits_and_undo_without_asking() {
    let dir = project();
    let file = dir.path().join("hello.txt");
    let mut screen = server_window(dir.path(), (100, 30));
    screen.wait_for("hello from a file");
    screen.send(b"one ");
    screen.wait_for("one hello from a file");
    screen.send(b"\x13"); // Ctrl+S
    let deadline = Instant::now() + WAIT;
    while std::fs::read_to_string(&file).unwrap() != "one hello from a file\n" {
        assert!(Instant::now() < deadline, "never saved");
        std::thread::sleep(Duration::from_millis(50));
    }
    screen.send(b"two ");
    screen.wait_for("one two hello from a file");
    screen.send(b"\x11"); // Ctrl+Q
    let status = screen.wait_end();
    assert!(status.success(), "{status:?}\n{}", screen.story());
    let story = String::from_utf8_lossy(&screen.raw.lock().unwrap()).into_owned();
    assert!(!story.contains("Save changes"), "asked about saving");
    let cli = |args: &[&str]| {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"));
        command
            .arg("server")
            .args(args)
            .current_dir(dir.path())
            .env("HOME", format!("{}/home", test_cache(dir.path())))
            .env("XDG_CACHE_HOME", test_cache(dir.path()))
            .env("CELLIX_APART", "session")
            .stdin(std::process::Stdio::null());
        command.output().unwrap()
    };
    // The server goes once nothing needs it, its edit kept.
    let deadline = Instant::now() + WAIT;
    loop {
        let listed = cli(&["ls", "--json"]);
        let servers: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
        if servers.as_array().is_some_and(Vec::is_empty) {
            break;
        }
        assert!(Instant::now() < deadline, "the server stayed: {servers}");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "one hello from a file\n"
    );

    let mut again = server_window(dir.path(), (100, 30));
    again.wait_for("one two hello from a file");
    // A space ends a word's typing, so each word typed is two steps of Undo: the space,
    // then the word.
    again.send(b"\x1a\x1a"); // Ctrl+Z twice
    again.wait_gone("two");
    again.wait_for("one hello from a file");
    // On past where it was saved, to what the file held before.
    again.send(b"\x1a\x1a");
    again.wait_gone("one");
    again.wait_for("hello from a file");
    again.close();
    let _ = again.wait_end();
}

/// `cellix server restart` from another terminal: the window on the folder reconnects to the
/// new server by itself, with its unsaved edit, and typing reaches it (#116).
#[test]
#[cfg(unix)]
fn pty_a_window_reconnects_by_itself_after_cellix_server_restart() {
    let dir = project();
    let mut screen = server_window(dir.path(), (100, 30));
    screen.wait_for("hello from a file");
    screen.send(b"kept ");
    screen.wait_for("kept hello from a file");
    let cli = |args: &[&str]| {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"));
        command
            .arg("server")
            .args(args)
            .current_dir(dir.path())
            .env("HOME", format!("{}/home", test_cache(dir.path())))
            .env("XDG_CACHE_HOME", test_cache(dir.path()))
            .env("CELLIX_APART", "session")
            .stdin(std::process::Stdio::null());
        command.output().unwrap()
    };
    let server = || -> serde_json::Value {
        let listed = cli(&["ls", "--json"]);
        let servers: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
        servers[0].clone()
    };
    let before = answered_pid(&server);
    let restarted = cli(&["restart"]);
    assert!(restarted.status.success(), "{restarted:?}");
    // The window pauses typing while it reconnects: it's back once the new server lists it.
    let deadline = Instant::now() + WAIT;
    loop {
        let now = server();
        if now["pid"].as_u64().is_some_and(|p| p != before) && now["windows"].as_u64() >= Some(1) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the window never came back: {now}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    screen.wait_gone("Reconnecting");
    screen.send(b"again ");
    screen.wait_for("kept again hello from a file");
    screen.close();
    let _ = screen.wait_end();
}

/// Server: Restart Workspace Server, from the palette of a window: the server is replaced from
/// the installed Cellix, and the window follows it with its unsaved edit (#116).
#[test]
#[cfg(unix)]
fn pty_the_palette_restarts_the_workspace_server_and_the_window_follows() {
    let dir = project();
    let mut screen = server_window(dir.path(), (100, 30));
    screen.wait_for("hello from a file");
    screen.send(b"kept ");
    screen.wait_for("kept hello from a file");
    let server = || -> serde_json::Value {
        let listed = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(["server", "ls", "--json"])
            .current_dir(dir.path())
            .env("HOME", format!("{}/home", test_cache(dir.path())))
            .env("XDG_CACHE_HOME", test_cache(dir.path()))
            .output()
            .unwrap();
        let servers: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
        servers[0].clone()
    };
    let before = answered_pid(&server);
    screen.send(b"\x1b[112;6u"); // Ctrl+Shift+P
    screen.wait_for("Type to search");
    screen.send(b"Restart Workspace Server");
    screen.wait_for("Server: Restart Workspace Server");
    screen.send(b"\r");
    let deadline = Instant::now() + WAIT;
    loop {
        let now = server();
        if now["pid"].as_u64().is_some_and(|p| p != before) && now["windows"].as_u64() >= Some(1) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the server wasn't replaced: {now}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    screen.wait_gone("Reconnecting");
    screen.send(b"again ");
    screen.wait_for("kept again hello from a file");
    screen.close();
    let _ = screen.wait_end();
}

/// A terminal window on the state route (#115, `CELLIX_STATE=on`) draws the file from the
/// server's data in the real presentation loop, takes typing and a resize, and after `cellix
/// server restart` reconnects on the state route and takes typing again (Codex's batch 1
/// review, 1 and 2).
#[test]
#[cfg(unix)]
fn pty_a_state_window_shows_types_resizes_and_comes_back_after_a_restart() {
    let dir = project();
    let long: String = (1..=80).map(|n| format!("row {n}\n")).collect();
    std::fs::write(dir.path().join("long.txt"), long).unwrap();
    let mut screen = Screen::start_at(
        dir.path(),
        &["long.txt"],
        &[
            ("CELLIX_APART", Path::new("session")),
            ("CELLIX_SERVER", Path::new("process")),
            ("CELLIX_STATE", Path::new("on")),
        ],
        (Colour::default(), Answers::default()),
        (100, 30),
    );
    screen.wait_for("row 1");
    // Down to row 41, so the window is scrolled.
    for _ in 0..40 {
        screen.send(b"\x1b[B");
    }
    screen.wait_for("Ln 41");
    screen.send(b"kept ");
    screen.wait_for("kept row 41");
    screen.resize((70, 20));
    screen.send(b"small ");
    screen.wait_for("kept small row 41");
    let first = |screen: &Screen| screen.contents().lines().nth(1).unwrap_or("").to_string();
    let shown = first(&screen);
    assert!(!shown.contains("row 1 "), "scrolled: {}", screen.contents());
    let cli = |args: &[&str]| {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"));
        command
            .arg("server")
            .args(args)
            .current_dir(dir.path())
            .env("HOME", format!("{}/home", test_cache(dir.path())))
            .env("XDG_CACHE_HOME", test_cache(dir.path()))
            .env("CELLIX_APART", "session")
            .stdin(std::process::Stdio::null());
        command.output().unwrap()
    };
    let server = || -> serde_json::Value {
        let listed = cli(&["ls", "--json"]);
        let servers: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
        servers[0].clone()
    };
    let before = answered_pid(&server);
    let restarted = cli(&["restart"]);
    assert!(restarted.status.success(), "{restarted:?}");
    // Typing waits while the window reconnects: it's back once the new server lists it.
    let deadline = Instant::now() + WAIT;
    loop {
        let now = server();
        if now["pid"].as_u64().is_some_and(|p| p != before) && now["windows"].as_u64() >= Some(1) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the window never came back: {now}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    screen.wait_gone("Reconnecting");
    // The same first line shown, and the caret where it was: typing goes on from it.
    let deadline = Instant::now() + WAIT;
    while first(&screen) != shown {
        assert!(
            Instant::now() < deadline,
            "{shown:?} isn't the first line again:\n{}",
            screen.contents()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    screen.send(b"again ");
    screen.wait_for("kept small again row 41");
    assert_eq!(first(&screen), shown, "{}", screen.contents());
    screen.close();
    let _ = screen.wait_end();
}

#[test]
#[cfg(unix)]
fn pty_two_terminal_clients_show_one_workspace_at_their_own_sizes() {
    let dir = project();
    let mut small = server_window(dir.path(), (100, 30));
    small.wait_for("hello from a file");
    let mut large = server_window(dir.path(), (152, 44));
    large.wait_for("hello from a file");
    small.send(b"shared ");
    for screen in [&mut small, &mut large] {
        screen.wait_for("shared hello from a file");
    }
    // Both show the bar on their own last row. No save or disk watcher
    // carries the edit between the two views.
    assert!(
        small
            .contents()
            .lines()
            .nth(29)
            .is_some_and(|s| !s.trim().is_empty())
    );
    assert!(
        large
            .contents()
            .lines()
            .nth(43)
            .is_some_and(|s| !s.trim().is_empty())
    );
    let file = dir.path().join("hello.txt");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "hello from a file\n"
    );
    small.send(b"\x11");
    small.wait_exit();
    large.send(b"still ");
    large.wait_for("shared still hello from a file");
    large.send(b"\x13");
    large.wait_for("Saved hello.txt");
    large.send(b"\x11");
    large.wait_exit();
    assert_eq!(
        std::fs::read_to_string(file).unwrap(),
        "shared still hello from a file\n"
    );
}

/// Two real terminals on one workspace each say, in the status bar, that the other has it
/// open, and the note goes with the window that quits (#108).
#[test]
#[cfg(unix)]
fn pty_each_window_says_another_has_the_workspace_open() {
    let dir = project();
    let mut first = server_window(dir.path(), (120, 30));
    first.wait_for("hello from a file");
    assert!(!first.contents().contains("Also open in"));
    let mut second = server_window(dir.path(), (120, 30));
    second.wait_for("hello from a file");
    for screen in [&mut first, &mut second] {
        screen.wait_for("Also open in Terminal");
    }
    second.send(b"\x11");
    second.wait_exit();
    first.wait_gone("Also open in");
    first.send(b"\x11");
    first.wait_exit();
}

/// Start the first server separately. The terminal starts its successor from
/// its own environment, without the crash or version override.
#[cfg(unix)]
fn first_server(dir: &Path, name: &str, value: &str) -> std::process::Child {
    use std::process::{Command, Stdio};
    let home = Path::new(&test_cache(dir)).join("home");
    std::fs::create_dir_all(&home).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_cellix"))
        .current_dir(dir)
        .arg("serve")
        .arg(dir)
        .env("XDG_CACHE_HOME", test_cache(dir))
        .env("HOME", home)
        .env("CELLIX_APART", "session")
        .env("SHELL", "/bin/sh")
        .env(name, value)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let socket = cellix_agent::socket_path(&dir.canonicalize().unwrap());
    let deadline = Instant::now() + WAIT;
    while !socket.exists() {
        assert!(
            child.try_wait().unwrap().is_none(),
            "server ended before binding"
        );
        assert!(Instant::now() < deadline, "server never bound {socket:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
    child
}

#[cfg(unix)]
fn wait_for_hello_checkpoint(dir: &Path) {
    let sessions = Path::new(&test_cache(dir)).join("cellix/sessions");
    let deadline = Instant::now() + WAIT;
    while !std::fs::read_dir(&sessions)
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            std::fs::read_to_string(entry.path().join("state.json"))
                .is_ok_and(|state| state.contains("hello.txt"))
        })
    {
        assert!(
            Instant::now() < deadline,
            "no checkpoint under {sessions:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
#[cfg(unix)]
fn pty_a_crashed_server_is_restarted_by_its_client() {
    let dir = project();
    let first = first_server(dir.path(), "CELLIX_SERVER_PANIC_FOR_TEST", "1");
    let mut screen = server_window(dir.path(), (120, 34));
    screen.wait_for("hello from a file");
    // Give the server its first checkpoint. The key that triggers
    // the crash must not be replayed against the replacement.
    wait_for_hello_checkpoint(dir.path());
    screen.send(b"x");
    screen.wait_for("Restarted the workspace server");
    let result = first.wait_with_output().unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("CELLIX_SERVER_PANIC_FOR_TEST"));
    screen.wait_for("hello from a file");
    // A window drawn from the workspace's state stands where the lost letter left it.
    screen.send(b"\x1b[Hready ");
    screen.wait_for("ready hello from a file");
    screen.send(b"\x13");
    screen.wait_for("Saved hello.txt");
    screen.send(b"\x11");
    screen.wait_exit();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("hello.txt")).unwrap(),
        "ready hello from a file\n"
    );
}

/// Delete with a caret at each line's end, the last at the file's, joins the lines, in a window
/// of its own and in a server's: it ended Cellix (#366). Should it again, this says whether what
/// wasn't saved was back in the next, and whether the window ended (alone) or its server.
#[test]
#[cfg(unix)]
fn delete_at_the_files_end_with_several_carets_ends_nothing() {
    for mode in ["local", "process"] {
        let dir = project();
        let path = dir.path().join("hello.txt");
        std::fs::write(&path, "one\ntwo").unwrap();
        let env = [
            ("CELLIX_APART", Path::new("session")),
            ("CELLIX_SERVER", Path::new(mode)),
            ("CELLIX_NO_BROKER", Path::new("")),
        ];
        let start = || Screen::start_with(dir.path(), &["hello.txt"], &env);
        let mut screen = start();
        screen.wait_for("two");
        screen.send(b"unsaved ");
        screen.wait_for("unsaved one");
        // On disk before the press, as the tick keeps it.
        let sessions = Path::new(&test_cache(dir.path())).join("cellix/sessions");
        let kept = || {
            let folders = std::fs::read_dir(&sessions).into_iter().flatten().flatten();
            folders
                .map(|folder| folder.path().join("state.json"))
                .any(|state| std::fs::read_to_string(state).is_ok_and(|s| s.contains("unsaved ")))
        };
        let from = Instant::now();
        while !kept() {
            assert!(from.elapsed() < WAIT, "{mode}: never kept");
            std::thread::sleep(Duration::from_millis(20));
        }
        // End, a caret below, Delete.
        screen.send(b"\x1b[F\x1b[1;7B\x1b[3~");
        let deadline = Instant::now() + WAIT;
        while !screen.contents().contains("unsaved onetwo") {
            let alone = screen.child.try_wait().unwrap().is_some();
            if alone || screen.contents().contains("Restarted the workspace server") {
                if alone {
                    screen = start();
                }
                screen.wait_for("unsaved one");
                panic!("{mode}: it ended, alone: {alone}; what wasn't saved was back in the next");
            }
            let contents = screen.contents();
            assert!(Instant::now() < deadline, "{mode}: not joined:\n{contents}");
            std::thread::sleep(Duration::from_millis(20));
        }
        screen.send(b"x\x13");
        screen.wait_for("Saved hello.txt");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "unsaved onextwox");
        screen.send(b"\x11");
        screen.wait_exit();
    }
}

#[test]
#[cfg(unix)]
fn pty_the_server_status_restarts_after_a_second_stop_and_a_version_refusal() {
    let press = |screen: &mut Screen, label| {
        screen.wait_for(label);
        let (x, y) = cell_of(screen, label).unwrap();
        screen.send(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
    };
    let dir = project();
    let mut first = first_server(dir.path(), "CELLIX_WIRE_MAJOR_FOR_TEST", "0");
    let mut screen = server_window(dir.path(), (120, 34));
    screen.wait_for("Restart Workspace");
    assert!(first.try_wait().unwrap().is_none());
    press(&mut screen, "Restart required");
    screen.wait_for("hello from a file");
    assert!(first.wait().unwrap().success());
    screen.send(b"\x11");
    screen.wait_exit();

    let dir = project();
    let mut screen = Screen::start_at(
        dir.path(),
        &["hello.txt"],
        &[
            ("CELLIX_APART", Path::new("session")),
            ("CELLIX_SERVER", Path::new("process")),
            ("CELLIX_SERVER_PANIC_FOR_TEST", Path::new("1")),
        ],
        (Colour::default(), Answers::default()),
        (150, 44),
    );
    screen.wait_for("hello from a file");
    wait_for_hello_checkpoint(dir.path());
    screen.send(b"x");
    screen.wait_for("Restarted the workspace server");
    screen.send(b"x");
    screen.wait_for("It stopped again");
    assert!(!screen.contents().contains("Restarted the workspace server"));
    press(&mut screen, "Show Log");
    screen.wait_for("Hide Log");
    screen.wait_for("server panicked at server.rs");
    assert!(!screen.contents().contains("CELLIX_SERVER_PANIC_FOR_TEST"));
    press(&mut screen, "Server stopped");
    screen.wait_gone("Server stopped");
    screen.wait_gone("Reconnecting");
    screen.wait_for("hello from a file");
    screen.send(b"\x11");
    screen.wait_exit();
}

#[test]
#[cfg(unix)]
fn a_terminal_waits_for_restart_workspace_before_replacing_an_older_server() {
    let dir = project();
    let mut first = first_server(dir.path(), "CELLIX_WIRE_MAJOR_FOR_TEST", "0");
    let mut screen = server_window(dir.path(), (120, 34));
    screen.wait_for("older than this one");
    screen.wait_for("Restart Workspace");
    assert!(first.try_wait().unwrap().is_none());
    let (x, y) = cell_of(&screen, "Restart Workspace").unwrap();
    let x = x + 1;
    screen.send(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m").as_bytes());
    screen.wait_for("hello from a file");
    // What the old server said as it went, which says why if it didn't go well.
    let went = first.wait_with_output().unwrap();
    assert!(
        went.status.success(),
        "{:?}: {}",
        went.status,
        String::from_utf8_lossy(&went.stderr)
    );
    screen.send(b"\x11");
    screen.wait_exit();
}

/// A workspace server stays for a short time after the last window goes.
/// Its own connection must not keep the folder out of another window's bar.
#[test]
#[cfg(unix)]
fn the_broker_counts_each_view_and_never_its_own_workspace_as_a_window() {
    use cellix_agent::route::{Showing, showing};
    let dir = project();
    let root = dir.path().canonicalize().unwrap();
    let count = |terminal| {
        let deadline = Instant::now() + WAIT;
        let expected = Showing {
            desktop: 0,
            terminal,
        };
        loop {
            let actual = showing(&root);
            if actual == Some(expected) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "wanted {expected:?}, saw {actual:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let mut first = server_window(&root, (100, 30));
    first.wait_for("hello from a file");
    count(1);
    let mut second = server_window(&root, (120, 32));
    second.wait_for("hello from a file");
    count(2);
    first.send(b"\x11");
    first.wait_exit();
    count(1);
    second.close();
    second.wait_exit();
    count(0);
    assert!(cellix_agent::request(&root, "open other.txt").is_err());
}

#[test]
#[cfg(unix)]
fn pty_all_projects_finishes_reading_the_windows_own_tracking_file() {
    let dir = project();
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join(".config/cellix");
    let orchard = home.path().join("orchard");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::create_dir(&orchard).unwrap();
    let orchard = orchard.canonicalize().unwrap();
    let settings = config.join("settings.json");
    let tracking = serde_json::json!({"compass": {
        "tracked":[{"folder":orchard,"kind":"product"}],
        "seen":{(orchard.to_str().unwrap()): 1}
    }});
    std::fs::write(&settings, serde_json::to_vec(&tracking).unwrap()).unwrap();
    let mut screen = Screen::start_at(
        dir.path(),
        &["hello.txt"],
        &[
            ("HOME", home.path()),
            ("CELLIX_APART", Path::new("session")),
        ],
        (Colour::default(), Answers::default()),
        (140, 38),
    );
    screen.wait_for("hello from a file");
    screen.send(b"\x1b[112;6u");
    screen.wait_for("Type to search");
    screen.send(b"Show All Projects\r");
    screen.wait_for("WHERE EACH ONE IS");
    screen.wait_for("orchard");
    let after: serde_json::Value =
        serde_json::from_slice(&std::fs::read(settings).unwrap()).unwrap();
    assert!(
        after["compass"]["seen"][orchard.to_str().unwrap()]
            .as_u64()
            .unwrap()
            > 1
    );
    screen.send(b"\x1b");
    screen.wait_for("hello from a file");
    screen.send(b"\x11");
    screen.wait_exit();
}

/// A terminal inside another terminal can inherit the outer pane's address. Reproduce
/// terminal-browser's embedded launcher (0.16.3 rejects --no-merge there), and a
/// failed runtime. Click the actual globe in the side pane for both attempts.
#[cfg(unix)]
fn click_browser_in_terminal(mode: &str) {
    let dir = project();
    let scratch = tempfile::tempdir_in("/tmp").unwrap();
    let base = scratch.path();
    let launcher = base.join("terminal-browser");
    crate::test_program::write_program(
        &launcher,
        r#"#!/bin/sh
echo "$@" >> "$HOME/launches"
if [ "$2" = "--no-merge" ]; then echo "unknown option --no-merge" >&2; exit 1; fi
if [ "$1 $2" != "open about:blank" ] || [ "$TERMINAL_BROWSER_NO_MERGE" != 1 ] ||
   [ -n "$PIXEL_TTY$PIXEL_EMBED" ] || ! [ -t 0 ]; then echo "wrong pane"; exit 1; fi
if ! [ -e "$HOME/retry" ]; then
    touch "$HOME/retry"
    echo "Missing browser runtime" >&2
    exit 1
fi
printf 'BROWSER CONTENT'
exec sleep 30
"#,
    )
    .unwrap();
    let path = format!("{}:/usr/bin:/bin", base.display());
    let text = base.join("screen");
    let steps = [
        r#"["until", "hello from a file"]"#.into(),
        r#"["click", 155, 0]"#.into(),
        r#"["wait", 0.6]"#.into(),
        r#"["until", "Missing browser runtime", 30]"#.into(),
        r#"["until", "Browser stopped", 30]"#.into(),
        r#"["click", 155, 0]"#.into(),
        r#"["until", "BROWSER CONTENT", 30]"#.into(),
    ];
    headless(
        dir.path(),
        &steps,
        &[
            ("TERM_SIZE", Path::new("170x44")),
            ("CELLIX_SCREEN_TEXT", &text),
            ("CELLIX_SERVER", Path::new(mode)),
            ("CELLIX_APART", Path::new("session")),
            ("CELLIX_SHELL_PATH", Path::new("read")),
            ("PIXEL_EMBED", Path::new("1")),
            ("PIXEL_TTY", Path::new("/dev/outer-pty")),
            ("PATH", Path::new(&path)),
            ("HOME", base),
            ("TMPDIR", base),
            ("XDG_CACHE_HOME", base),
        ],
    );
    assert_eq!(
        std::fs::read_to_string(base.join("launches")).unwrap(),
        "open about:blank\nopen about:blank\n"
    );
}

#[test]
#[cfg(unix)]
fn pty_browser_button_owns_its_terminal_and_retries_locally() {
    click_browser_in_terminal("local");
}

#[test]
#[cfg(unix)]
fn pty_browser_button_owns_its_terminal_and_retries_on_the_server() {
    click_browser_in_terminal("process");
}

/// Start without a browser. Install an older launcher, then exercise
/// renderer failures before and after the splash. Retry each time.
#[test]
#[cfg(unix)]
fn pty_browser_startup_failures_keep_the_reason_and_retry_in_the_pane() {
    for mode in ["local", "process"] {
        let dir = project();
        let scratch = tempfile::tempdir_in("/tmp").unwrap();
        let base = scratch.path();
        let launcher = base.join("launcher");
        crate::test_program::write_program(
            &launcher,
            r#"#!/bin/sh
echo "$@" >> "$HOME/launches"
case $(wc -l < "$HOME/launches" | tr -d ' ') in
  1) echo 'unknown command: open' >&2; exit 2 ;;
  2) echo 'Chromium executable not found' >&2; exit 3 ;;
  3) echo 'Browser profile is locked' >&2; exit 4 ;;
  4) printf '\033_Ga=T,f=24,s=1,v=1,i=1,p=1,C=1,q=2;AQID\033\\'
     echo 'Port 9222 already in use' >&2; exit 5 ;;
  5) exit 6 ;;
  6) printf '\033_Ga=T,f=24,s=1,v=1,i=1,p=1,C=1,q=2;AQID\033\\'
     exit 0 ;;
  *) echo 'ORCHARD BROWSER'; exec sleep 45 ;;
esac
"#,
        )
        .unwrap();
        let path = format!("{}:/usr/bin:/bin", base.display());
        let mut steps = vec![
            r#"["until","hello from a file"]"#.into(),
            r#"["click",155,0]"#.into(),
            r#"["until","Install terminal-browser?", 30]"#.into(),
            r#"["until","not found", 30]"#.into(),
            r#"["run","printf '#!/missing/browser/interpreter\\n' > \"$HOME/terminal-browser\" && chmod +x \"$HOME/terminal-browser\""]"#.into(),
            r#"["click",["Retry",2]]"#.into(),
            r#"["until","Could not start terminal-browser", 30]"#.into(),
            r#"["run","mv \"$HOME/launcher\" \"$HOME/terminal-browser\""]"#.into(),
            r#"["click",["Retry",2]]"#.into(),
        ];
        for (why, guidance) in [
            ("unknown command: open", "rejected the launch command"),
            ("Chromium executable not found", "runtime is missing"),
            (
                "Browser profile is locked",
                "Close the browser using this profile",
            ),
            ("Port 9222 already in use", "port is free"),
            ("exit code 6", "Try starting it again"),
            ("closed during startup", "Try again"),
        ] {
            steps.push(serde_json::json!(["until", why, 30]).to_string());
            steps.push(serde_json::json!(["until", guidance, 30]).to_string());
            steps.push(r#"["until","Browser stopped", 30]"#.into());
            steps.push(r#"["until","Retry", 30]"#.into());
            steps.push(r#"["click",["Retry",2]]"#.into());
        }
        steps.push(r#"["until","ORCHARD BROWSER", 30]"#.into());
        headless(
            dir.path(),
            &steps,
            &[
                ("TERM_SIZE", Path::new("170x44")),
                ("CELLIX_SCREEN_TEXT", &base.join("screen")),
                ("CELLIX_SERVER", Path::new(mode)),
                ("CELLIX_APART", Path::new("session")),
                ("CELLIX_SHELL_PATH", Path::new("read")),
                ("PATH", Path::new(&path)),
                ("HOME", base),
                ("TMPDIR", base),
                ("XDG_CACHE_HOME", base),
            ],
        );
        assert_eq!(
            std::fs::read_to_string(base.join("launches")).unwrap(),
            "open about:blank\n".repeat(7)
        );
    }
}

/// Exercise both ends of a request. No approved URL can be handed to the
/// launcher on refusal, and a slow discovery must leave the person in control.
#[test]
#[cfg(unix)]
fn pty_terminal_browser_refuses_and_cancels_agent_requests() {
    for mode in ["local", "process"] {
        let dir = project();
        let scratch = tempfile::tempdir_in("/tmp").unwrap();
        let base = scratch.path();
        let launcher = base.join("terminal-browser");
        crate::test_program::write_program(
            &launcher,
            r#"#!/bin/sh
echo "$@" >> "$HOME/launches"
if [ "$1" = ls ]; then echo '{"browsers":[]}'; exit 0; fi
echo 'TEST BROWSER'
exec sleep 30
"#,
        )
        .unwrap();
        let path = format!("{}:/usr/bin:/bin", base.display());
        let request = |command: &str, log: &str| {
            serde_json::json!([
                "run",
                format!(r#""$TEST_CLI" {command} >"$HOME/{log}" 2>&1 </dev/null &"#)
            ])
            .to_string()
        };
        let steps = [
            r#"["until","hello from a file"]"#.into(),
            r#"["click",155,0]"#.into(),
            r#"["until","TEST BROWSER"]"#.into(),
            request("browser open https://orchard.example/deny", "refused"),
            r#"["until","Allow browser access?"]"#.into(),
            r#"["until","https://orchard.example"]"#.into(),
            r#"["until","Waiting for site approval"]"#.into(),
            r#"["keys","\r"]"#.into(),
            r#"["gone","Allow browser access?"]"#.into(),
            r#"["gone","Waiting for site approval"]"#.into(),
            r#"["gone","Connecting to the browser"]"#.into(),
            request("open https://orchard.example/slow", "cancelled"),
            r#"["until","Allow browser access?"]"#.into(),
            r#"["click",["Allow once", 4, 0, -1, true]]"#.into(),
            r#"["gone","Allow browser access?"]"#.into(),
            r#"["until","Connecting to the browser"]"#.into(),
            // The status's action is a chip that takes the press, its words none, and it's
            // painted sooner than its cells: found where it's painted (#190).
            r#"["click",["Cancel", 1, 0, -1, true]]"#.into(),
            r#"["until","You control this page"]"#.into(),
            // Waited for, as a refusal comes at once: started behind the presses after it, it
            // could come when agents have the browser again, and wasn't refused.
            r#"["run","\"$TEST_CLI\" browser read >\"$HOME/blocked\" 2>&1 </dev/null"]"#.into(),
            r#"["click",["Site access", 1, 0, -1, true]]"#.into(),
            r#"["until","You control the browser"]"#.into(),
            r#"["click",["Let agent drive", 4, 0, 0, true]]"#.into(),
            r#"["until","Browser control returned to agents"]"#.into(),
        ];
        headless(
            dir.path(),
            &steps,
            &[
                ("TERM_SIZE", Path::new("170x44")),
                ("CELLIX_SCREEN_TEXT", &base.join("screen")),
                ("CELLIX_SERVER", Path::new(mode)),
                ("CELLIX_APART", Path::new("session")),
                ("CELLIX_SHELL_PATH", Path::new("read")),
                ("TEST_CLI", Path::new(env!("CARGO_BIN_EXE_cellix"))),
                ("PATH", Path::new(&path)),
                ("HOME", base),
                ("TMPDIR", base),
                ("XDG_CACHE_HOME", base),
            ],
        );
        let log = |name| std::fs::read_to_string(base.join(name)).unwrap();
        for (file, reason) in [
            ("refused", "declined"),
            ("cancelled", "took over"),
            ("blocked", "took over"),
        ] {
            let said = log(file);
            assert!(said.contains(reason), "{mode} {file}: {said}");
        }
        let launches = log("launches");
        assert_eq!(launches.lines().next(), Some("open about:blank"));
        assert!(
            launches.lines().skip(1).all(|s| s == "ls --json"),
            "{launches}"
        );
    }
}

#[test]
#[cfg(unix)]
fn pty_command_arrows_edit_whole_lines_and_the_document() {
    let dir = project();
    let path = dir.path().join("hello.txt");
    std::fs::write(&path, "first row\n    middle words\nlast row").unwrap();
    let mut screen = Screen::start_with(
        dir.path(),
        &["hello.txt"],
        &[("TERM", Path::new("xterm-ghostty"))],
    );
    screen.wait_for("middle words");
    // Kitty keyboard protocol, Super (9) and Super+Shift (10).
    screen.send(b"\x1b[B\x1b[1;9C!\x1b[1;9D>");
    screen.wait_for(">    middle words!");
    screen.send(b"\x1b[1;10Creplacement");
    screen.wait_for(">replacement");
    // Ghostty's default bindings send Ctrl+A and Ctrl+E.
    screen.send(b"\x01prefix\x05suffix");
    screen.wait_for("prefix>replacementsuffix");
    screen.send(b"\x1b[1;9B\x1b[127;9ufinal");
    screen.wait_for("final");
    screen.send(b"\x1b[1;9A\x1b[1;10Bwhole");
    screen.wait_for("whole");
    screen.send(b"\x13");
    screen.wait_for("Saved hello.txt");
    screen.send(b"\x11");
    screen.wait_exit();
    assert_eq!(std::fs::read_to_string(path).unwrap(), "whole");
}

#[test]
#[cfg(unix)]
fn pty_command_arrows_send_home_and_end_to_the_program_in_the_pane() {
    let dir = project();
    let root = dir.path();
    let heard = root.join("heard");
    let stand_in = r"stty raw -echo
printf '\033[?1049hlistening for keys\r\n'
dd bs=1 count=17 of=heard 2>/dev/null
printf '\033[?1049l'
";
    std::fs::write(root.join("stand-in"), stand_in).unwrap();
    let mut screen = Screen::start_with(root, &["hello.txt"], &[("SHELL", Path::new("/bin/sh"))]);
    screen.wait_for("hello from a file");
    screen.send(b"\x0ash stand-in; exit\r");
    screen.wait_for("listening for keys");
    screen.send(b"\x1b[1;9D\x1b[1;9C\x1b[1;10D\x1b[127;9udone");
    let keys = wait_file(&heard, |s| s.len() >= 17);
    assert_eq!(keys, "\x1b[H\x1b[F\x1b[1;2H\x15done");
    // The shell may still be exiting after it leaves the alternate screen.
    screen.wait_gone("listening for keys");
    screen.close();
    screen.wait_exit();
}

#[test]
#[cfg(unix)]
fn a_fresh_desktop_start_does_not_claim_a_session_ended() {
    let home = tempfile::tempdir().unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
        .env("HOME", home.path())
        .env("SHELL", "/bin/sh")
        .current_dir(home.path())
        .args(["--desktop", "auto", "absent-folder"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(78));
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("777;cellix;1;folder-unavailable"), "{said}");
    assert!(!said.contains("missing"));

    // The project exists, but its broker cannot create the socket directory.
    // The old catch-all told Desktop this meant the session had ended.
    let project = project();
    let blocked = home.path().join("not-a-directory");
    std::fs::write(&blocked, b"").unwrap();
    let mut screen = Screen::start_with(
        project.path(),
        &["--desktop", "auto", "."],
        &[("TMPDIR", &blocked)],
    );
    wait_written(&mut screen, b"777;cellix;1;server-socket");
    assert_eq!(screen.wait_end().exit_code(), 78);
}

/// A full screen program and a running agent, both on their original
/// PTYs. Wait for each SIGWINCH instead of guessing when a repaint ran.
#[cfg(unix)]
#[test]
fn pty_font_interface_size_and_zoom_resize_running_shell_and_agent_tabs() {
    // A repeatable tile width at the one/two-row threshold. With this
    // font the available 82.35 columns fall between the old and new
    // status measures (82 and 83). A random folder name hid the extra resize.
    let parent = project();
    let dir = tempfile::Builder::new()
        .prefix(".tmpiiwwii")
        .rand_bytes(0)
        .tempdir_in(parent.path())
        .unwrap();
    for file in ["hello.txt", "other.txt"] {
        std::fs::copy(parent.path().join(file), dir.path().join(file)).unwrap();
    }
    let scratch = tempfile::tempdir_in("/tmp").unwrap();
    let home = scratch.path();
    let program = r#"#!/usr/bin/env python3
import os, signal, sys
from pathlib import Path
signal.alarm(90)
kind = 'agent' if Path(sys.argv[0]).name == 'claude' else 'shell'
def report(*_):
    cols, rows = os.get_terminal_size(0)
    stage = Path('stage').read_text().strip()
    with open(kind+'.sizes','a') as f:
        print(stage,os.getpid(),cols,rows,file=f)
    print('\033[2J\033[H'+kind+' stand-in',cols,rows,flush=True)
signal.signal(signal.SIGWINCH, report)
print('\033[?1049h',end='')
report()
while True: signal.pause()
"#;
    let claude = home.join("claude");
    crate::test_program::write_program(&claude, program).unwrap();
    std::fs::write(dir.path().join("full.py"), program).unwrap();
    std::fs::write(dir.path().join("stage"), "start").unwrap();
    let path = format!("{}:/usr/bin:/bin", home.display());
    let mut steps = vec![r#"["until","hello from a file"]"#.to_owned()];
    let command = |name: &str| {
        [
            r#"["keys","\\eOP"]"#.into(),
            r#"["until","Type to search"]"#.into(),
            format!(r#"["keys","{name}"]"#),
            format!(r#"["until","{name}"]"#),
            r#"["keys","\r"]"#.into(),
            format!(r#"["gone","{name}"]"#),
        ]
    };
    let changed = |stage: &str| {
        ["shell", "agent"].map(|kind| format!(r#"["until-file","{kind}.sizes","{stage} "]"#))
    };
    steps.extend(command("Open Claude Code"));
    steps.push(r#"["until","agent stand-in"]"#.into());
    steps.extend(command("New Terminal"));
    steps.extend([
        r#"["keys","python3 full.py\r"]"#.into(),
        r#"["until","shell stand-in"]"#.into(),
        r#"["click",["hello from a file"]]"#.into(),
    ]);
    steps.extend(command("Open Settings"));
    steps.extend([
        r#"["until","Font size"]"#.into(),
        r#"["run","echo font >stage"]"#.into(),
        r#"["click",["14 pt"]]"#.into(),
        r#"["until","Font size in points"]"#.into(),
        r#"["keys","18"]"#.into(),
        r#"["keys","\r"]"#.into(),
        r#"["until","18 pt"]"#.into(),
    ]);
    steps.extend(changed("font"));
    // The picker already says "18 pt". Both programs can receive
    // SIGWINCH while the last visible grid still has 19 px columns.
    // Wait for the terminal's new geometry before locating the next target.
    steps.push(format!(
        r#"["until-file","{}/screen.cols","24"]"#,
        home.display()
    ));
    steps.extend([
        r#"["run","echo interface >stage"]"#.into(),
        r#"["click",["125%"]]"#.into(),
    ]);
    steps.extend(changed("interface"));
    steps.extend([
        r#"["keys","\\e"]"#.into(),
        r#"["until","hello from a file"]"#.into(),
        r#"["run","echo zoom >stage"]"#.into(),
        r#"["keys","\\e[61;5u"]"#.into(),
    ]);
    steps.extend(changed("zoom"));
    steps.extend([
        r#"["run","echo reset >stage"]"#.into(),
        r#"["keys","\\e[48;5u"]"#.into(),
    ]);
    steps.extend(changed("reset"));
    let screen_text = home.join("screen");
    let env = [
        ("TERM_SIZE", Path::new("196x56")),
        ("CELLIX_SCREEN_TEXT", &screen_text),
        ("CELLIX_APART", Path::new("session")),
        ("CELLIX_SHELL_PATH", Path::new("read")),
        ("PATH", Path::new(&path)),
        ("HOME", home),
        ("TMPDIR", home),
        ("XDG_CACHE_HOME", home),
    ];
    // Its shell and agent run on after it.
    let _stop = StopServer::new(dir.path(), &env);
    headless(dir.path(), &steps, &env);
    for kind in ["shell", "agent"] {
        let log = std::fs::read_to_string(dir.path().join(format!("{kind}.sizes"))).unwrap();
        // A second SIGWINCH can interrupt the first signal handler.
        // Every report for the new grid must agree, in either order.
        let mut reports = log.lines().filter(|line| line.starts_with("interface "));
        let last = reports.next_back().unwrap();
        assert!(
            reports.all(|line| line == last),
            "{kind} intermediate resize: {log}"
        );
        let size = |stage: &str| {
            let line = log
                .lines()
                .rev()
                .find(|line| line.starts_with(stage))
                .unwrap();
            let mut numbers = line
                .split_whitespace()
                .skip(1)
                .map(|w| w.parse::<u32>().unwrap());
            (
                numbers.next().unwrap(),
                numbers.next().unwrap(),
                numbers.next().unwrap(),
            )
        };
        let sizes = ["start", "font", "interface", "zoom", "reset"].map(size);
        for pair in sizes[..4].windows(2) {
            let [before, after] = pair else {
                unreachable!()
            };
            assert_eq!(before.0, after.0, "{kind} restarted: {log}");
            assert!(
                before.1 > after.1 && before.2 > after.2,
                "{kind} failed to resize: {log}"
            );
        }
        assert_eq!(sizes[2], sizes[4], "{kind} reset: {log}");
    }
}

/// A login check taking longer than the ordinary hook reply is still
/// within the account probe's deadline. No failure should flash before
/// the lead opens, and no retry should be needed to see the running tab.
#[test]
#[cfg(unix)]
fn setup_and_manage_start_one_project_lead_through_a_slow_sign_in() {
    use std::fs;
    for (setup, agent) in [(true, "codex"), (false, "claude")] {
        let project = project();
        let home = tempfile::tempdir_in("/tmp").unwrap();
        let bin = home.path().join("bin");
        fs::create_dir(&bin).unwrap();
        let program = bin.join(agent);
        crate::test_program::write_program(&program, include_str!("fixtures/lead.sh")).unwrap();
        let path = std::env::join_paths([bin.as_path(), Path::new("/usr/bin"), Path::new("/bin")])
            .unwrap();
        let mut env = vec![
            ("HOME", home.path()),
            ("PATH", Path::new(&path)),
            ("XDG_CONFIG_HOME", home.path()),
            ("XDG_CACHE_HOME", home.path()),
            ("CELLIX_SHELL_PATH", Path::new("read")),
        ];
        for name in [
            "CELLIX_NAME",
            "CELLIX_AGENT",
            "CELLIX_HELD",
            "CODEX_HOME",
            "CLAUDE_CONFIG_DIR",
            "OPENAI_API_KEY",
            "OPENAI_BASE_URL",
            "CODEX_API_KEY",
            "OPENAI_API_BASE",
            "AZURE_OPENAI_ENDPOINT",
            "CHATGPT_BASE_URL",
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "ANTHROPIC_BASE_URL",
            "ANTHROPIC_CUSTOM_HEADERS",
            "CLAUDE_CODE_OAUTH_TOKEN",
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_CODE_USE_VERTEX",
            "CLAUDE_CODE_USE_FOUNDRY",
            "CLAUDE_CODE_USE_GATEWAY",
            "CLAUDE_CODE_USE_MANTLE",
            "ANTHROPIC_BEDROCK_BASE_URL",
            "ANTHROPIC_VERTEX_BASE_URL",
            "ANTHROPIC_FOUNDRY_BASE_URL",
        ] {
            env.push((name, Path::new("")));
        }
        fs::write(home.path().join("slow"), "").unwrap();
        let mut screen = Screen::start_at(
            project.path(),
            &[],
            &env,
            (Colour::default(), Answers::default()),
            (146, 60),
        );
        screen.wait_for("other.txt");
        screen.send(b"\x1b[112;6u");
        screen.wait_for("Type to search");
        screen.send(b"Set up project");
        screen.wait_for("Harness: Set up project");
        screen.send(b"\r");
        screen.wait_for("What should this project deliver?");
        screen.send(b"Try the checkout");
        screen.wait_for("Try the checkout");
        click_on(&mut screen, "[Next]");
        screen.wait_for("Who leads the work?");
        click_on(&mut screen, if setup { "Codex" } else { "Claude Code" });
        click_on(&mut screen, "Single lead");
        click_on(&mut screen, "[Next]");
        screen.wait_for("Start the lead");
        if !setup {
            click_on(&mut screen, "Start the lead");
        }
        click_on(&mut screen, "[Approve]");
        if !setup {
            click_on(&mut screen, "[Manage harness]");
            click_on(&mut screen, "[Start the lead]");
        }
        let end = Instant::now() + WAIT;
        loop {
            let frame = screen.contents();
            assert!(
                !frame.contains("didn't start")
                    && !frame.contains("failed to start")
                    && !frame.contains("broker reply"),
                "{frame}"
            );
            if frame.contains(if setup {
                "Opened harness-lead-"
            } else {
                "Started the lead."
            }) {
                break;
            }
            assert!(Instant::now() < end, "{frame}");
            std::thread::sleep(Duration::from_millis(15));
        }
        let launched = home.path().join("leads");
        while !home.path().join("ready").exists() {
            assert!(Instant::now() < end, "{}", screen.contents());
            std::thread::sleep(Duration::from_millis(10));
        }
        let opened = fs::read_to_string(launched).unwrap();
        assert_eq!(opened.lines().count(), 1, "{opened}");
        assert!(
            opened.starts_with(&format!("{agent} harness-lead-")),
            "{opened}"
        );
        fs::write(home.path().join("done"), "").unwrap();
        screen.close();
        screen.wait_exit();
    }
}

/// A Cellix hung up on leaves none of its gits running. Each git it reads with runs in a
/// group of its own, which a terminal's hang-up never reaches: Desktop's second tab, disconnected,
/// left its `git rev-parse` running past `Served`'s 30 s, and the test failed about half the time
/// under load (claude-2, a 0.39 release blocker). With no server, so every git is its own.
#[cfg(unix)]
#[test]
fn a_cellix_hung_up_on_leaves_none_of_its_gits_running() {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    fs::write(root.join("a.txt"), "a\n").unwrap();
    let fake = tempfile::tempdir().unwrap();
    let file = fake.path().join("pids");
    // A git that hangs where the tab's did, saying its pid; any other is the real one.
    let git = fake.path().join("git");
    crate::test_program::write_program(&git, format!(
            "#!/bin/sh\ncase \"$*\" in\n*'rev-parse --verify -q HEAD'*) echo $$ >> '{}'; exec sleep 60 ;;\nesac\nexec /usr/bin/git \"$@\"\n",
            file.display()
        )).unwrap();
    let pids = || -> Vec<i32> {
        (fs::read_to_string(&file).unwrap_or_default().lines())
            .filter_map(|line| line.trim().parse().ok())
            .collect()
    };
    // SAFETY: signal 0 only asks whether the process is there.
    let alive = |pid: i32| unsafe { libc::kill(pid, 0) == 0 };
    // The stand-in's sleeps end by themselves; none is signalled by the number it wrote, which
    // may be another's by then.
    let mut path = vec![fake.path().to_path_buf()];
    path.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    let path = std::env::join_paths(path).unwrap();
    let env = [
        ("PATH", Path::new(&path)),
        ("CELLIX_NO_BROKER", Path::new("1")),
    ];
    let mut screen = Screen::start_with(&root, &[], &env);
    let deadline = Instant::now() + WAIT;
    while pids().is_empty() {
        assert!(
            Instant::now() < deadline,
            "no git asked: {}",
            screen.story()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    screen.close();
    screen.wait_end();
    let deadline = Instant::now() + Duration::from_secs(5);
    while pids().into_iter().any(alive) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    let left: Vec<i32> = pids().into_iter().filter(|&pid| alive(pid)).collect();
    assert!(left.is_empty(), "its gits run on after it: {left:?}");
}

/// A process the tests have already waited for gets no signal from them: by then its number
/// may be one of the person's programs on a shared machine. Each way the tests signal is
/// tried on a process that has ended but isn't reaped yet, where a signal by its number would
/// still land and say it did, and on one still running, which alone is signalled
/// (codex-106's reading of int-040 d605e3ca).
#[test]
#[cfg(unix)]
fn a_process_already_waited_for_gets_no_signal_from_the_tests() {
    /// Waits for `pid` to end, leaving it unreaped.
    fn ended_unreaped(pid: i32) {
        // SAFETY: a zeroed siginfo_t is a valid value for waitid to fill.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        // SAFETY: waits on the test's own child, without reaping it (WNOWAIT).
        let waited = unsafe {
            libc::waitid(
                libc::P_PID,
                pid as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOWAIT,
            )
        };
        assert_eq!(waited, 0, "{}", std::io::Error::last_os_error());
    }
    /// A child of the test's on a terminal of its own, as `Screen` holds one, kept open
    /// beside it.
    fn spawn(
        program: &str,
        args: &[&str],
    ) -> (
        Box<dyn portable_pty::Child + Send + Sync>,
        portable_pty::PtyPair,
    ) {
        let pty = native_pty_system()
            .openpty(PtySize {
                rows: 10,
                cols: 40,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        let mut command = CommandBuilder::new(program);
        command.args(args);
        command.cwd(std::env::temp_dir());
        let child = pty.slave.spawn_command(command).unwrap();
        (child, pty)
    }
    // A child of the test's, as `Screen` holds one: ended, it gets nothing and is reaped;
    // ending it again is a no-op.
    let (mut ended, _pty) = spawn("/usr/bin/true", &[]);
    ended_unreaped(ended.process_id().unwrap() as i32);
    assert!(
        !signal::to_child(&mut *ended, libc::SIGKILL),
        "an ended child was signalled"
    );
    assert!(matches!(ended.try_wait(), Ok(Some(status)) if status.success()));
    signal::end_child(&mut *ended);
    // Running, it gets the signal.
    let (mut running, _pty) = spawn("/bin/sleep", &["60"]);
    assert!(
        signal::to_child(&mut *running, libc::SIGTERM),
        "a running child got nothing"
    );
    let status = running.wait().unwrap();
    assert!(!status.success(), "it ran to its end: {status:?}");
    assert!(
        !signal::to_child(&mut *running, libc::SIGKILL),
        "a reaped child was signalled"
    );
    let (mut ending, _pty) = spawn("/bin/sleep", &["60"]);
    signal::end_child(&mut *ending);
    assert!(
        matches!(ending.try_wait(), Ok(Some(_))),
        "end_child left it running"
    );

    // A child forked by hand: ended, it's reaped rather than signalled; reaped, waitpid can't
    // say what it is, and nothing goes.
    // SAFETY: the child only ends, at once.
    let pid = unsafe { libc::fork() };
    if pid == 0 {
        // SAFETY: ends the forked child, running nothing of the test's.
        unsafe { libc::_exit(0) };
    }
    ended_unreaped(pid);
    let now = signal::to_forked(pid, libc::SIGKILL);
    assert!(matches!(now, signal::Forked::Ended(0)), "{now:?}");
    let after = signal::to_forked(pid, libc::SIGKILL);
    assert!(matches!(after, signal::Forked::Unknown(_)), "{after:?}");

    // A process that isn't the test's child, kept with when it started and what it runs:
    // ended, it's no longer that one, and gets nothing.
    let mut other = std::process::Command::new("sleep")
        .arg("61")
        .spawn()
        .unwrap();
    let kept = signal::Kept::new(other.id(), "sleep 61");
    other.kill().unwrap();
    ended_unreaped(other.id() as i32);
    assert!(
        !kept.signal(libc::SIGKILL),
        "an ended process was signalled: {kept:?}"
    );
    other.wait().unwrap();
}

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../test_env.rs"]
mod test_env;

/// As the person met it (#198): with Manage harness open, they start the lead from the page and
/// ask it to start the whole harness. The lead, through the folder's broker as every agent's
/// call goes, starts a second reviewer with `cellix agent run --role` and links a third it
/// started without a role with `cellix agent role`. Team shows each one as the Reviewer without
/// a click, and still does after the workspace server restarts. The page's Link an agent… and
/// a page reopened were never needed for it. The agents are stand-ins that run what the test
/// gives them.
#[test]
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn pty_roles_the_lead_starts_and_links_show_on_the_open_page_and_after_a_restart() {
    use std::process::Command;
    let project = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(project.path()).unwrap();
    std::fs::write(root.join("README.md"), "# Scale\n").unwrap();
    let home = tempfile::tempdir().unwrap();
    // Short, for the hosts' sockets.
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let tools = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("subscribed"), "").unwrap();
    // The lead runs the script the test leaves for it, from its own process, as an agent runs
    // `cellix` from its tab; a reviewer says it has started through Cellix's real hook, run
    // through a shell as Codex runs its hooks (the hook names its agent as the shell's parent),
    // so a start isn't left waiting a minute for it to be ready, then waits.
    let claude = "#!/bin/sh\n\
         if [ \"$1\" = auth ] && [ \"$2\" = status ]; then\n\
           printf '%s\\n' '{\"loggedIn\":true,\"authMethod\":\"claude.ai\"}'\n\
           exit 0\n\
         fi\n\
         echo \"$CELLIX_NAME\" >> \"$HOME/lead-opened\"\n\
         while :; do\n\
           if [ -e \"$HOME/lead.sh\" ]; then\n\
             mv \"$HOME/lead.sh\" \"$HOME/lead.run\"\n\
             sh \"$HOME/lead.run\" > \"$HOME/lead.tmp\" 2>&1\n\
             echo \"exit=$?\" >> \"$HOME/lead.tmp\"\n\
             mv \"$HOME/lead.tmp\" \"$HOME/lead.out\"\n\
           fi\n\
           sleep 0.1\n\
         done\n"
        .to_string();
    let codex = "#!/bin/sh\n\
         echo \"$CELLIX_NAME\" >> \"$HOME/reviewer-opened\"\n\
         printf '{\"session_id\":\"%s\",\"cwd\":\"%s\"}' \"$CELLIX_NAME\" \"$PWD\" \
           | sh -c 'cellix hook --agent Codex session-start; true' > \"$HOME/hook-$CELLIX_NAME\" 2>&1\n\
         exec sleep 600\n"
        .to_string();
    for (program, script) in [("claude", claude), ("codex", codex)] {
        let file = tools.path().join(program);
        crate::test_program::write_program(&file, script).unwrap();
    }
    let bin = env!("CARGO_BIN_EXE_cellix");
    let cellix = Path::new(bin).parent().unwrap();
    let path = std::env::join_paths([
        tools.path(),
        cellix,
        Path::new("/usr/bin"),
        Path::new("/bin"),
    ])
    .unwrap();
    let path = std::path::PathBuf::from(path);
    let mut env = vec![
        ("HOME", home.path()),
        ("PATH", path.as_path()),
        ("XDG_CACHE_HOME", cache.path()),
        ("XDG_CONFIG_HOME", home.path()),
        ("CELLIX_NAME", Path::new("")),
        ("CELLIX_AGENT", Path::new("")),
        ("CELLIX_HELD", Path::new("")),
        ("CLAUDE_CONFIG_DIR", Path::new("")),
        // Held by the folder's server, as `server_window`'s are: the restart it ends with is
        // that server's. The Linux check's second run sets CELLIX_SERVER=inproc, where the
        // window holds its workspace itself and is never the restarted server's window, so it
        // waited for one that never came (int-040's check, 2026-12-23).
        ("CELLIX_SERVER", Path::new("process")),
    ];
    for key in [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "ANTHROPIC_BASE_URL",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "CLAUDE_CODE_USE_BEDROCK",
        "CLAUDE_CODE_USE_VERTEX",
    ] {
        env.push((key, Path::new("")));
    }
    let cellix_cli = |args: &[&str]| {
        let mut command = Command::new(bin);
        command
            .args(args)
            .current_dir(&root)
            .stdin(std::process::Stdio::null());
        for (key, value) in &env {
            if value.as_os_str().is_empty() {
                command.env_remove(key);
            } else {
                command.env(key, value);
            }
        }
        command.output().unwrap()
    };
    let mut proposal =
        cellix::harness::preview("Check the scale", &["engineering"], &[], Some("claude")).unwrap();
    cellix::harness_setup::apply(
        &mut proposal,
        cellix::harness_setup::Change::Workflow("independent-review".into()),
    )
    .unwrap();
    let workflow = proposal.strategy.workflow.as_mut().unwrap();
    let reviewer = workflow.roles.iter_mut().find(|r| r.id == "reviewer");
    reviewer.unwrap().preferred_providers = vec!["codex".into()];
    cellix::harness::save(&root, &proposal).unwrap();
    {
        let mut screen = Screen::start_with(&root, &["harness", "approve"], &env);
        screen.wait_for("Type approve");
        screen.send(b"approve\r");
        assert!(screen.wait_end().success(), "approved");
    }

    let _stop = StopServer::new(&root, &env);
    let mut screen = Screen::start_at(
        &root,
        &[],
        &env,
        (Colour::default(), Answers::default()),
        (170, 52),
    );
    screen.wait_for("README.md");
    let manage = |screen: &mut Screen| {
        screen.send(b"\x1b[112;6u");
        screen.wait_for("Type to search");
        screen.send(b"Manage project");
        screen.wait_for("Harness: Manage project");
        std::thread::sleep(Duration::from_millis(200));
        screen.send(b"\r");
        screen.wait_for("TEAM");
    };
    manage(&mut screen);
    click_on(&mut screen, "[Start the lead]");
    screen.wait_for("Started the lead.");
    screen.wait_for("Opened Reviewer in Codex.");
    // The Reviewer row: what it says of who is the Reviewer.
    let reviewer_row = |screen: &Screen| -> String {
        let contents = screen.contents();
        let team = contents.find("TEAM").unwrap_or(0);
        let row = contents[team..].lines().find(|l| l.contains("Reviewer"));
        row.unwrap_or("").to_string()
    };
    // Waits for the row to say `want`. A start the lead asks for waits for the person in the
    // lead's tab: the page's Go to its tab shows it, and Always Allow Here lets the rest by.
    let row_says = |screen: &mut Screen, want: &str| {
        let deadline = Instant::now() + WAIT;
        loop {
            if reviewer_row(screen).contains(want) {
                return;
            }
            let contents = screen.contents();
            if contents.contains("Always Allow Here") {
                std::thread::sleep(READ);
                click_on(screen, "Always Allow Here");
                screen.wait_gone("Always Allow Here");
            } else if contents.contains("An agent needs you") {
                click_on(screen, "An agent needs you");
                std::thread::sleep(Duration::from_millis(300));
            } else if contents.contains("[Go to its tab]")
                && contents
                    .lines()
                    .any(|l| l.contains("Project lead") && l.contains("needs you"))
            {
                click_on(screen, "[Go to its tab]");
                std::thread::sleep(Duration::from_millis(300));
            }
            if Instant::now() >= deadline {
                // What the lead's script did, and what it said.
                let left: Vec<String> = [
                    "lead-opened",
                    "lead.sh",
                    "lead.run",
                    "lead.tmp",
                    "lead.out",
                    "reviewer-opened",
                    "hook-codex-1",
                    "hook-codex-2",
                ]
                .iter()
                .map(|f| {
                    let said = std::fs::read_to_string(home.path().join(f));
                    format!("{f}: {}", said.unwrap_or_else(|e| e.to_string()))
                })
                .collect();
                let listed = cellix_cli(&["agent", "ls"]);
                // What each agent's tab shows, a start that waits included.
                let shown: Vec<String> = ["codex-1", "codex-2", "extra"]
                    .iter()
                    .map(|name| {
                        let read = cellix_cli(&["agent", "read", name]);
                        format!(
                            "{name} shows: {}{}",
                            String::from_utf8_lossy(&read.stdout),
                            String::from_utf8_lossy(&read.stderr)
                        )
                    })
                    .collect();
                panic!(
                    "the Reviewer row never said {want:?}:\n{}\n{}\nagent ls: {}{}\n{}",
                    screen.contents(),
                    left.join("\n"),
                    String::from_utf8_lossy(&listed.stdout),
                    String::from_utf8_lossy(&listed.stderr),
                    shown.join("\n")
                );
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    // The lead, asked to start the whole harness, starts a reviewer by its role, and links one
    // it started without saying.
    let lead_runs = |script: &str| {
        let out = home.path().join("lead.out");
        let _ = std::fs::remove_file(&out);
        std::fs::write(home.path().join("lead.sh"), script).unwrap();
        out
    };
    let out = lead_runs(
        "cellix agent run --role reviewer codex\n\
         cellix agent run --name extra codex\n\
         cellix agent role extra reviewer\n",
    );
    row_says(&mut screen, "3 agents");
    let deadline = Instant::now() + WAIT;
    let said = loop {
        if let Ok(said) = std::fs::read_to_string(&out) {
            break said;
        }
        assert!(Instant::now() < deadline, "the lead's script never ended");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(said.contains("exit=0"), "{said}");
    assert!(
        !reviewer_row(&screen).contains("Link an agent…"),
        "{}",
        screen.contents()
    );

    // The workspace server restarts; the window follows it, and every link is still there.
    let listed = || -> serde_json::Value {
        let out = cellix_cli(&["server", "ls", "--json"]);
        let servers: serde_json::Value =
            serde_json::from_slice(&out.stdout).unwrap_or(serde_json::Value::Null);
        servers[0].clone()
    };
    let before = answered_pid(&listed);
    let restarted = cellix_cli(&["server", "restart"]);
    assert!(restarted.status.success(), "{restarted:?}");
    let deadline = Instant::now() + WAIT;
    loop {
        let now = listed();
        if now["pid"].as_u64().is_some_and(|p| p != before) && now["windows"].as_u64() >= Some(1) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the window never came back: {now}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    screen.wait_gone("Reconnecting");
    if !screen.contents().contains("TEAM") {
        manage(&mut screen);
    }
    row_says(&mut screen, "3 agents");
    screen.close();
    let _ = screen.wait_end();
}

/// A pixel window on a long file, and its folders.
#[cfg(unix)]
fn long_file_in_pixels(answer: Option<&str>) -> (PixelWindow, [tempfile::TempDir; 3]) {
    long_file_set(answer, r#"{"interface_size":100}"#)
}

/// The same with cells of Cellix's own, so that a cell of another width has the window hold
/// another number of columns: then all is drawn anew, which takes a build for tests a second.
#[cfg(unix)]
fn long_file_in_own_cells() -> (PixelWindow, [tempfile::TempDir; 3]) {
    long_file_set(None, OWN_CELLS)
}

/// With its base, or it's taken for an older scale and converted.
#[cfg(unix)]
const OWN_CELLS: &str = r#"{"interface_size":100,"interface_base":110}"#;

#[cfg(unix)]
fn long_file_set(answer: Option<&str>, settings: &str) -> (PixelWindow, [tempfile::TempDir; 3]) {
    long_file_waiting(answer, settings, "1")
}

/// The same, where the terminal's answers have so many times as long to come. As it starts, Cellix
/// waits its 250 ms for the terminal to say that the mouse can be told in pixels. Heard later, it's
/// told in cells for that window's life, and none of these tests is of that: it's started again,
/// and the log says so. Only then: one that heard in time and has the mouse in cells is wrong.
#[cfg(unix)]
fn long_file_waiting(
    answer: Option<&str>,
    settings: &str,
    times: &str,
) -> (PixelWindow, [tempfile::TempDir; 3]) {
    let whole = answer.is_none_or(|answer| answer.contains("\x1b[6;"));
    let mut last = String::new();
    for _ in 0..10 {
        let (mut window, folders) = start_long_file(answer, settings, times);
        if !whole {
            return (window, folders);
        }
        let trace = window.traced();
        if trace.contains("window asks for the mouse in pixels") {
            window.wait("never asked for the mouse in pixels", |w| {
                let all = w.screen.all.lock().unwrap();
                all.windows(8).any(|said| said == b"\x1b[?1016h")
            });
            return (window, folders);
        }
        assert!(
            trace.contains("window starts: the terminal's answers didn't all come in time"),
            "heard in time, and the mouse is in cells:\n{}",
            window.start_said()
        );
        // Late, and not never: the loop reads them then.
        let deadline = Instant::now() + WAIT;
        while !window.traced().contains("window read CellSize") {
            assert!(
                Instant::now() < deadline,
                "the start's answers never came:\n{}",
                window.start_said()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        last = window.start_said();
        // Not by eprintln!, which a test that passes keeps to itself.
        let _ = writeln!(
            std::io::stderr(),
            "started Cellix again: the terminal's answers came after its 250 ms"
        );
        window.screen.close();
        let _ = window.screen.wait_end();
    }
    panic!("SET-UP: Cellix never heard in time that the mouse can be told in pixels:\n{last}");
}

/// Starts one, once.
#[cfg(unix)]
fn start_long_file(
    answer: Option<&str>,
    settings: &str,
    times: &str,
) -> (PixelWindow, [tempfile::TempDir; 3]) {
    let (dir, home) = (project(), tempfile::tempdir().unwrap());
    let cache = tempfile::tempdir().unwrap();
    let long: String = (1..200).map(|n| format!("line {n}.\n")).collect();
    std::fs::write(dir.path().join("hello.txt"), long).unwrap();
    let folders = (dir.path(), home.path(), cache.path());
    let said = answer.unwrap_or(PixelWindow::ANSWER);
    let window = PixelWindow::start_waiting(None, folders, ("local", settings), said, times);
    // One that says no size has its window say it in pixels, or the mouse is reported in cells.
    if answer.is_some_and(|answer| !answer.contains("\x1b[6;")) {
        window.window_has_cells_of((19, 40));
    }
    window.wait("no page", |w| w.says("line 1."));
    std::thread::sleep(READ);
    (window, [dir, home, cache])
}

/// What was read before an Esc doesn't wait for it, though the Esc may start the colour's answer:
/// the wheel turns, and a frame is drawn. That one isn't what the Esc was pressed on, so it isn't
/// acknowledged till the Esc has been taken. That's held for 2 s here, so a frame has the time.
#[test]
#[cfg(unix)]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release build doesn't give the answers longer to come"
)]
fn a_frame_drawn_while_an_esc_is_held_waits_for_it() {
    let settings = r#"{"interface_size":100}"#;
    let (mut window, _folders) = long_file_waiting(None, settings, "8");
    let mut held = |down: bool| {
        std::thread::sleep(READ);
        let before = window.traced().len();
        come_back_asked(&mut window.screen, b"\x1b[I");
        // The Esc is a key at once, with the mouse's move right behind it: only what may be an
        // answer's start holds it.
        let wheel = if down { 65 } else { 64 };
        let sent = format!("\x1b[<{wheel};1500;800M\x1b\x1b[<35;1400;800M");
        window.screen.send(sent.as_bytes());
        let trace = || window.traced().split_off(before);
        window.wait("never took the Esc", |_| {
            trace().contains("window takes key Esc")
        });
        let trace = trace();
        let read = trace
            .find("window read key Esc")
            .expect("read before it's taken");
        let taken = trace.find("window takes key Esc").expect("just seen");
        let turned = trace.find("window takes mouse Scroll")?;
        let frames = trace[read..taken].lines();
        let frames: Vec<&str> = frames
            .filter(|line| line.contains("presented frame"))
            .collect();
        // The wheel was drawn before the Esc was read, where the two came in turns of their own:
        // that shows nothing.
        if turned > taken || frames.is_empty() {
            return None;
        }
        for frame in &frames {
            assert!(frame.ends_with("acked after the keys waiting"), "{trace}");
        }
        Some(frames.len())
    };
    let frames = (0..10).find_map(|n| held(n % 2 == 0));
    assert!(
        frames.is_some(),
        "SET-UP: the wheel and the Esc were never read in one turn"
    );
    window.screen.close();
    let _ = window.screen.wait_end();
}

/// The wheel, a drag and a mouse that moves ask the terminal nothing, however long they go on: its
/// colour is asked as the window comes back, and its cells' size once it has changed.
#[test]
#[cfg(unix)]
fn the_wheel_and_a_drag_ask_the_terminal_nothing() {
    let (mut window, _folders) = long_file_in_pixels(None);
    let asked = |w: &PixelWindow| (w.cells_asked(), colours_asked(&w.screen));
    let (before, trace) = (asked(&window), window.traced().len());
    window.screen.send(b"\x1b[<0;1500;700M");
    for n in 0..60 {
        let (down, up) = ("\x1b[<65;1500;800M", "\x1b[<64;1500;800M");
        let wheel = if n % 6 < 3 { down } else { up };
        let y = 700 + n;
        window
            .screen
            .send(format!("\x1b[<32;1500;{y}M{wheel}\x1b[<35;1400;{y}M").as_bytes());
        std::thread::sleep(Duration::from_millis(20));
    }
    window.screen.send(b"\x1b[<0;1500;760m");
    window.wait("never let go", |w| {
        w.traced()[trace..].contains("window takes mouse Up(Left)")
    });
    // Longer than a window has to settle before it's asked about.
    std::thread::sleep(READ);
    assert_eq!(asked(&window), before);
    window.screen.close();
    let _ = window.screen.wait_end();
}

/// The window comes back again and again and nobody says its colour: its cells' size is asked all
/// the same once it has changed, and a press counts while those reports go on. Each question for
/// the colour kept that for the cells from being asked (codex-review on b358b8058). The cells are
/// known 200 ms after the change and what the answer takes: by the window's own clock, since the
/// whole redraw that a press waits for as well takes a debug build half a second.
#[test]
#[cfg(unix)]
fn a_press_counts_though_the_colour_is_never_said() {
    let (mut window, _folders) = long_file_in_pixels(None);
    // A machine that's busy for a moment gets another try.
    let mut waited = (0..5).map(|time| {
        let before = window.traced().len();
        come_back_asked(&mut window.screen, b"\x1b[I");
        window.answers_cells_of(Some(20 + time));
        let from = Instant::now();
        window.window_has_cells_of((20 + time, 40));
        let waited = loop {
            let sent = from.elapsed();
            let taken = window.presses_after(before, "\x1b[I");
            if taken == Taken::Settled {
                break sent;
            }
            // One can come before the word of the change.
            let early = [Taken::Dropped, Taken::Before].contains(&taken);
            assert!(early, "{taken:?}: {}", &window.traced()[before..]);
            assert!(from.elapsed() < WAIT, "{}", &window.traced()[before..]);
            std::thread::sleep(Duration::from_millis(60));
        };
        let trace = window.traced().split_off(before);
        assert!(trace.contains("window asks its cell"), "{trace}");
        assert!(!trace.contains("window hears its colour"), "{trace}");
        let changed = window.said_at(before, "window changed: no press is taken");
        let known = window.said_at(before, "window knows its cells again") - changed;
        eprintln!("known after {known:.3} s, taken after {waited:?}");
        known
    });
    assert!(waited.any(|known| known < 0.35));
    window.screen.close();
    let _ = window.screen.wait_end();
}

/// A terminal that said both at the start and then answers nothing: the wheel and the keys go on
/// as ever, and a press is refused till a second and a quarter
/// after the question, the size being asked once more in between, and taken then.
#[test]
#[cfg(unix)]
fn a_window_without_its_answer_scrolls_and_types_and_takes_a_press_soon() {
    let mut waited = (0..5).map(|_| {
        let (mut window, _folders) = long_file_in_pixels(None);
        let (before, asked) = (window.traced().len(), window.cells_asked());
        window.answers_cells_of(None);
        let from = Instant::now();
        window.window_has_cells_of((20, 40));
        window.wait_asked(asked + 1);
        let press = window.presses_after(before, "");
        // Asked 200 ms after the change at the soonest, given a second, and asked once more.
        assert!(press == Taken::Dropped || from.elapsed() >= Duration::from_millis(1450));
        window
            .screen
            .send("\x1b[<65;1500;800M".repeat(8).as_bytes());
        window.wait("never scrolled", |w| !w.says("line 1."));
        window.screen.send(b"typed");
        window.wait("never typed", |w| w.says("typed"));
        let waited = window.taken_since(before, from);
        assert!(from.elapsed() >= Duration::from_millis(1450), "too soon");
        assert_eq!(window.cells_asked(), asked + 2, "once more, and no oftener");
        window.screen.close();
        let _ = window.screen.wait_end();
        eprintln!("taken after {waited:?}");
        waited
    });
    assert!(waited.any(|waited| waited < Duration::from_millis(2450)));
}

/// How many columns a window of 20 pixels a cell has by those alone.
#[cfg(unix)]
const GUESSED: u16 = 145;

/// How many columns a window of 20 pixels a cell has whose terminal says `wide` and closes it.
#[cfg(unix)]
fn columns_by(wide: u16) -> u16 {
    let (mut window, _folders) = long_file_in_own_cells();
    let before = window.traced().len();
    window.answers_cells_of(Some(wide));
    window.window_has_cells_of((20, 40));
    std::thread::sleep(Duration::from_millis(50));
    window.wait("never said", |w| {
        w.traced()[before..].contains("window knows its cells again")
    });
    window.taken_since(before, Instant::now());
    let columns = window.columns(before).unwrap();
    window.screen.close();
    let _ = window.screen.wait_end();
    columns
}

/// An answer that was given up comes in the time of a later question: a press in the same read is
/// no surer than before. One counts once that question has had its whole wait, on the frame laid
/// out by the size said last (codex-review's sequence on #314).
#[test]
#[cfg(unix)]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release build doesn't give the answers longer to come"
)]
fn an_answer_given_up_settles_no_later_change() {
    let (old, new) = (columns_by(25), columns_by(14));
    assert!(old != new && new != GUESSED, "{old} {new}");
    // An answer has 3 s here, and 12 where it's closed.
    let (mut window, _folders) = long_file_waiting(None, OWN_CELLS, "12");
    let before = window.traced().len();
    window.answers_cells_of(None);
    window.window_has_cells_of((20, 40));
    window.wait("never given up", |w| {
        w.traced()[before..].contains("window knows its cells again")
    });
    window.taken_since(before, Instant::now());

    let (before, asked) = (window.traced().len(), window.cells_asked());
    let closings = window.closings_asked();
    window.window_has_cells_of((20, 41));
    window.wait_asked(asked + 1);
    assert_eq!(window.closings_asked(), closings, "asked for no attributes");
    let late = format!("{}\x1b[?62c", window.says_wide(25));
    let press = window.presses_after(before, &late);
    let trace = window.traced().split_off(before);
    assert_eq!(press, Taken::Dropped, "by what was given up:\n{trace}");
    assert!(
        !trace.contains("window knows its cells again"),
        "settled by what was given up:\n{trace}"
    );
    window.screen.send(window.says_wide(14).as_bytes());
    window.wait("never laid out", |w| w.columns(before) == Some(new));
    window.taken_since(before, Instant::now());
    assert_eq!(window.columns(before), Some(new));
    let waited = window.waited(before);
    assert!(waited >= 0.249 * 12., "settled after {waited} s");
    window.screen.close();
    let _ = window.screen.wait_end();
}

/// An answer lost, the attributes behind the first size or that size with them, and the next
/// answer whole: the window is laid out by what that said, not by its pixels over its cells, which
/// say otherwise here, and a press counts on that (codex-review on ca13ba8eb, 1).
#[test]
#[cfg(unix)]
fn a_size_that_was_said_outlives_a_lost_answer() {
    let (by_said, by_first) = (columns_by(14), columns_by(25));
    assert!(
        by_said != by_first && by_said != GUESSED,
        "{by_said} {by_first}"
    );
    for first in [Some(25), None] {
        let (mut window, _folders) = long_file_in_own_cells();
        let (before, asked) = (window.traced().len(), window.cells_asked());
        window.answers_cells_of(None);
        window.window_has_cells_of((20, 40));
        window.wait_asked(asked + 1);
        if let Some(first) = first {
            window.screen.send(window.says_wide(first).as_bytes());
        }
        let changed = window.traced().len();
        window.window_has_cells_of((20, 41));
        window.wait_asked(asked + 2);
        let whole = format!("{}\x1b[?62c", window.says_wide(14));
        window.screen.send(whole.as_bytes());
        window.wait("never laid out", |w| w.columns(changed) == Some(by_said));
        window.taken_since(changed, Instant::now());
        assert_eq!(window.columns(before), Some(by_said), "{first:?} first");
        assert_eq!(window.presses_after(changed, ""), Taken::Settled);
        window.screen.close();
        let _ = window.screen.wait_end();
    }
}

/// A size said again behind the answer it belongs to, all in one read, takes nothing back: the
/// press in that read is refused, and one made once the frame has shown is taken, with no other
/// change of the window. So where the attributes close the answer and where the size alone does.
#[test]
#[cfg(unix)]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release build doesn't give the answers longer to come"
)]
fn a_size_said_twice_in_one_read_settles_the_window() {
    let turned = "\x1b[?1016;2$y\x1b_Gi=31;OK\x1b\\\x1b[?62c\x1b[6;40;19t";
    for (start, between) in [(None, "\x1b[?62c"), (Some(turned), "")] {
        // The question has 5 s here, and is settled by its answer long before. One write can still
        // be read in two turns: each try has to go well, and one has to be read in one.
        let settings = r#"{"interface_size":100}"#;
        let in_one = (0..10).any(|_| {
            let (mut window, _folders) = long_file_waiting(start, settings, "20");
            let (before, asked) = (window.traced().len(), window.cells_asked());
            window.answers_cells_of(None);
            window.window_has_cells_of((20, 40));
            window.wait_asked(asked + 1);
            let size = window.says_wide(20);
            let press = window.presses_after(before, &format!("{size}{between}{size}"));
            let trace = window.traced().split_off(before);
            assert_eq!(press, Taken::Dropped, "in the same read:\n{trace}");
            window.taken_since(before, Instant::now());
            let waited = window.waited(before);
            assert!(waited < 0.249 * 20., "settled after {waited} s");
            assert_eq!(window.cells_asked(), asked + 1, "asked once");
            window.screen.close();
            let _ = window.screen.wait_end();
            // What a turn read settles the window only behind all of it.
            let (till, _) = trace.split_once("window knows its cells again").unwrap();
            till.matches("window hears its cell: 20x").count() == 2
        });
        assert!(in_one, "SET-UP: the two sizes were never read in one turn");
    }
}

/// The cell's size, or the attributes behind it, cut after its Esc, with paste events off and the
/// window never gone: the fork gives that Esc as a key after 50 ms and the rest as letters. Both
/// are still the answer: nothing is typed, the window is laid out by the size, a press counts, and
/// the next change is asked about as before (codex-review on 171d08d25).
#[test]
#[cfg(unix)]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release build doesn't give the answers longer to come"
)]
fn a_cells_answer_cut_after_its_esc_is_heard_and_not_typed() {
    // As wide as they were, so nothing is drawn anew between the two, and not as guessed.
    let columns = columns_by(19);
    assert_ne!(columns, GUESSED);
    for (first, rest) in [
        ("\x1b", "[6;40;19t\x1b[?62c"),
        ("\x1b[6;40;19t\x1b", "[?62c"),
    ] {
        // The question has 10 s here, and the rest is sent once the trace says that the Esc was
        // read as a key.
        let (mut window, folders) = long_file_waiting(None, OWN_CELLS, "40");
        let file = folders[0].path().join("hello.txt");
        let text = std::fs::read_to_string(&file).unwrap();
        let (before, asked) = (window.traced().len(), window.cells_asked());
        let trace = window.text.with_file_name("trace.txt");
        window.answers_cells_of(None);
        window.window_has_cells_of((20, 40));
        window.wait_asked(asked + 1);
        let escs = escs_read(&trace);
        window.screen.send(first.as_bytes());
        wait_traced(&trace, "read the Esc as a key", |_| {
            escs_read(&trace) > escs
        });
        window.screen.send(rest.as_bytes());
        window.taken_since(before, Instant::now());
        let waited = window.waited(before);
        assert!(waited < 0.249 * 40., "settled after {waited} s");
        assert_eq!(window.columns(before), Some(columns), "laid out by it");
        let closings = window.closings_asked();
        window.screen.send(b"kept");
        window.wait("never typed", |w| w.says("kept"));
        window.screen.send(b"\x13"); // Ctrl+S
        let saved = || std::fs::read_to_string(&file).unwrap();
        window.wait("never saved", |_| saved().contains("kept"));
        let saved = saved().replacen("kept", "", 1);
        assert_eq!(saved, text, "nothing else is typed");
        window.window_has_cells_of((21, 40));
        window.wait("still gone by", |w| w.closings_asked() > closings);
        window.screen.close();
        let _ = window.screen.wait_end();
    }
}

/// What's asked of the cells' size just before Cellix leaves isn't typed into the shell: the
/// attributes come in a read of their own. And in a terminal that turned the two round once, which
/// is asked the size alone from then on, there are none to come.
#[test]
#[cfg(unix)]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release build doesn't give the answers longer to come"
)]
fn a_size_asked_as_cellix_leaves_isnt_left_to_the_shell() {
    // The question has 3 s here, and is answered once the trace says that Cellix leaves and waits.
    let left = |asks: bool, turned: bool| -> String {
        let (dir, home) = (project(), tempfile::tempdir().unwrap());
        let cache = tempfile::tempdir().unwrap();
        let (under, left) = shell_that_reads(dir.path());
        let answer = "\x1b[6;40;19t\x1b[?1016;2$y\x1b_Gi=31;OK\x1b\\\x1b[?62c";
        let folders = (dir.path(), home.path(), cache.path());
        let settings = r#"{"interface_size":100}"#;
        let mut window =
            PixelWindow::start_waiting(Some(under), folders, ("local", settings), answer, "12");
        window.wait("no page", |w| w.says("hello from a file"));
        std::thread::sleep(READ);
        window.answers_cells_of(None);
        if turned {
            let (before, asked) = (window.traced().len(), window.cells_asked());
            window.window_has_cells_of((20, 40));
            window.wait_asked(asked + 1);
            window.screen.send(b"\x1b[?62c\x1b[6;40;20t");
            window.taken_since(before, Instant::now());
        }
        let (asked, closings) = (window.cells_asked(), window.closings_asked());
        if asks {
            window.window_has_cells_of((21, 40));
            window.wait_asked(asked + 1);
        }
        let before = window.traced().len();
        window.screen.send(b"\x11"); // Ctrl+Q
        let trace = window.text.with_file_name("trace.txt");
        if asks {
            wait_traced(&trace, "waited as it left", |lines| {
                lines[before..].contains("window leaves, and waits ")
            });
        } else {
            // It reads no more once that read has ended.
            wait_traced(&trace, "read Ctrl+Q", |lines| {
                lines[before..].contains(", more false")
            });
        }
        window.screen.send(window.says_wide(21).as_bytes());
        if asks {
            wait_traced(&trace, "read the size", |lines| {
                lines[before..].contains("window read CellSize")
            });
        }
        // A terminal says no more than it's asked, but where this shows that the shell reads.
        if !asks || window.closings_asked() > closings {
            window.screen.send(b"\x1b[?62c");
        }
        assert!(!asks || turned != (window.closings_asked() > closings));
        left_to_the_shell(&mut window.screen, &left)
    };
    assert!(left(false, false).contains("[?62c"), "the reader reads");
    assert_eq!(left(true, false), "");
    assert_eq!(left(true, true), "");
}

/// A terminal that says its device attributes before the cell's size. As Cellix starts, the size
/// comes to the loop and is laid out by. At a change later, the attributes alone settle nothing: a
/// press between the two is refused, and one counts once the question has had its time.
#[test]
#[cfg(unix)]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release build doesn't give the answers longer to come"
)]
fn a_size_said_behind_the_attributes_settles_the_window() {
    let turned = "\x1b[?1016;2$y\x1b_Gi=31;OK\x1b\\\x1b[?62c\x1b[6;40;19t";
    let (mut window, _folders) = long_file_in_pixels(Some(turned));
    let before = window.traced().len();
    window.taken_since(before, Instant::now());
    window.screen.close();
    let _ = window.screen.wait_end();

    // The question has 5 s here: both come in that time on any machine, by the trace.
    let settings = r#"{"interface_size":100}"#;
    let (mut window, _folders) = long_file_waiting(None, settings, "20");
    let (before, asked) = (window.traced().len(), window.cells_asked());
    window.answers_cells_of(None);
    window.window_has_cells_of((20, 40));
    window.wait_asked(asked + 1);
    let press = window.presses_after(before, "\x1b[?62c");
    let trace = window.traced().split_off(before);
    assert!(trace.contains("window hears device attributes"), "{trace}");
    assert_eq!(press, Taken::Dropped, "between the two:\n{trace}");
    assert!(
        !trace.contains("window knows its cells again"),
        "settled by the attributes alone:\n{trace}"
    );
    window.screen.send(window.says_wide(20).as_bytes());
    window.taken_since(before, Instant::now());
    let waited = window.waited(before);
    assert!(waited >= 0.249 * 20., "settled after {waited} s");
    // By the size it said, and by no guess after a second question.
    let trace = window.traced().split_off(before);
    let (till, _) = trace.split_once("window knows its cells again").unwrap();
    assert!(till.contains("window hears its cell: 20x"), "{trace}");
    assert_eq!(window.cells_asked(), asked + 1, "asked once:\n{trace}");
    window.screen.close();
    let _ = window.screen.wait_end();
}

/// A terminal that never said its cell's size isn't waited for: changed three times over, its
/// window takes a press within a second.
#[test]
#[cfg(unix)]
fn a_window_that_never_said_its_size_takes_a_press_soon() {
    let silent = "\x1b[?1016;2$y\x1b_Gi=31;OK\x1b\\\x1b[?62c";
    let waited = (0..5).map(|_| {
        let (mut window, _folders) = long_file_in_pixels(Some(silent));
        let (before, asked) = (window.traced().len(), window.cells_asked());
        for wide in [20, 21, 22] {
            window.window_has_cells_of((wide, 40));
            std::thread::sleep(Duration::from_millis(50));
        }
        // The window's pixels can come too late for Cellix to have the mouse in them.
        let pixels = {
            let all = window.screen.all.lock().unwrap();
            all.windows(8).any(|said| said == b"\x1b[?1016h")
        };
        let waited = pixels.then(|| window.taken_since(before, Instant::now()));
        if waited.is_some_and(|waited| waited > Duration::from_secs(1)) {
            eprintln!("{waited:?}:\n{}", &window.traced()[before..]);
        }
        assert_eq!(window.cells_asked(), asked, "asked for nothing");
        window.screen.close();
        let _ = window.screen.wait_end();
        waited
    });
    let mut waited = waited.inspect(|waited| eprintln!("taken after {waited:?}"));
    assert!(waited.any(|waited| waited.is_some_and(|waited| waited < Duration::from_secs(1))));
}

/// The colour's answer comes in two, and between them a cell's size, or the word that the window
/// came back once more: it's still the colour, nothing of it is typed, and what's typed behind it
/// is. The colour isn't asked again inside it.
#[test]
#[cfg(unix)]
#[cfg_attr(
    not(debug_assertions),
    ignore = "a release build doesn't give the answers longer to come"
)]
fn a_colour_cut_by_another_answer_is_whole() {
    let size: &[u8] = b"\x1b[6;37;17t\x1b[?62;22c";
    for between in [size, b"\x1b[I"] {
        let mut typed = Typed::start();
        come_back_asked(&mut typed.screen, b"\x1b[I");
        let asked = colours_asked(&typed.screen);
        typed.screen.send(b"\x1b]11;rgb:ff");
        std::thread::sleep(Duration::from_millis(100));
        typed.screen.send(between);
        // Past the question's own time.
        std::thread::sleep(READ);
        assert_eq!(colours_asked(&typed.screen), asked, "asked inside it");
        typed.screen.send(b"ff/ffff/ffff\x07kept");
        typed.wait_light("heard whole");
        assert_eq!(typed.saved("kept"), "kept", "{between:?}");
        typed.screen.close();
        let _ = typed.screen.wait_end();
    }
    // And so where that is cut as well, after its Esc: the fork gives that as a key after 50 ms,
    // and the rest as letters. In the colour's body, in its opening and in its end.
    // Also with the end's Esc and the other answer's in one read (codex-review on 703f3df36, 1).
    // The rest is sent once that Esc was read as a key, by the trace, and the answers have forty
    // times as long: 10 s from the question, and 4 from an Esc.
    for (start, end) in [
        ("\x1b]11;rgb:ff", "ff/ffff/ffff\x07"),
        ("\x1b]1", "1;rgb:ffff/ffff/ffff\x07"),
        ("\x1b]11;rgb:ffff/ffff/ffff\x1b", "\\"),
    ] {
        for (first, rest, at_once) in [
            ("\x1b", "[6;37;17t\x1b[?62;22c", false),
            ("\x1b", "[6;37;17t\x1b[?62;22c", true),
            ("\x1b", "[?62;22c", true),
            ("\x1b[6;37;17t\x1b", "[?62;22c", false),
        ] {
            let what = format!("{start:?}, {first:?}, at once {at_once}");
            let mut typed = Typed::start_waiting("40");
            come_back_asked(&mut typed.screen, b"\x1b[I");
            let keys = |lines: &str| lines.matches("window read key").count();
            let traced = std::fs::read_to_string(&typed.trace).unwrap();
            let (read, before) = (keys(&traced), escs_read(&typed.trace));
            if at_once {
                typed.screen.send(format!("{start}{first}").as_bytes());
            } else {
                // Its ESC and the byte behind that are one key, and an Esc at its end is none yet.
                let whole = start.strip_suffix('\x1b').unwrap_or(start).len() - 1;
                typed.screen.send(start.as_bytes());
                wait_traced(&typed.trace, "read the start", |lines| {
                    keys(lines) >= read + whole
                });
                typed.screen.send(first.as_bytes());
            }
            let escs = before + 1 + usize::from(start.ends_with('\x1b'));
            wait_traced(&typed.trace, "read the Esc as a key", |_| {
                escs_read(&typed.trace) >= escs
            });
            typed.screen.send(rest.as_bytes());
            typed.screen.send(end.as_bytes());
            typed.wait_light(&format!("heard whole, {what}"));
            typed.screen.send(b"kept");
            assert_eq!(typed.saved("kept"), "kept", "{what}");
            typed.screen.close();
            let _ = typed.screen.wait_end();
        }
    }
    // The size first, and the colour's rest behind it all in one.
    let mut typed = Typed::start();
    come_back_asked(&mut typed.screen, b"\x1b[I");
    let whole = [b"\x1b]11;rgb:ff", size, b"ff/ffff/ffff\x07kept"].concat();
    typed.screen.send(&whole);
    typed.wait_light("heard whole");
    assert_eq!(typed.saved("kept"), "kept");
    typed.screen.close();
    let _ = typed.screen.wait_end();
}

/// In the midst of the colour's answer the mouse moves, or clicks into a field, or an `ESC [ ?`
/// that's no report is typed: nothing of the answer's rest is typed into that field, the window is
/// light, and what was typed is there whole (codex-review on 703f3df36, 2 and 3; to-do #371).
#[test]
#[cfg(unix)]
fn a_click_or_keys_in_the_midst_of_the_colour_leave_it_whole() {
    let click = "\x1b[<0;45;10M\x1b[<0;45;10m";
    for (between, typed_there) in [
        ("\x1b[<35;45;10M", ""),
        (click, ""),
        // The editor closes the bracket.
        ("\x1b[?x", "[?x"),
        ("\x1b[?62;22x", "[?62;22x"),
    ] {
        for (start, end) in [
            ("\x1b]11;rgb:ff", "ff/ffff/ffff\x07"),
            ("\x1b]11;rgb:ffff/ffff/ffff\x1b", "\\"),
        ] {
            let mut typed = Typed::start();
            come_back_asked(&mut typed.screen, b"\x1b[I");
            for piece in [start, between, end] {
                typed.screen.send(piece.as_bytes());
                std::thread::sleep(Duration::from_millis(100));
            }
            typed.wait_light("heard whole");
            typed.screen.send(b"kept");
            let closed = if typed_there.is_empty() { "" } else { "]" };
            let all = format!("{typed_there}kept{closed}");
            assert_eq!(typed.saved(&all), all, "{start:?}, {between:?}");
            typed.screen.close();
            let _ = typed.screen.wait_end();
        }
    }
}

/// A colour's answer whose end is lost has what's typed for 2 s and no longer: with a mouse that
/// goes on moving all the while, and after a time with nothing at all. In Desktop's folder picker,
/// too, where an Esc pressed in that time leaves with no key behind it.
#[test]
#[cfg(unix)]
fn a_colour_whose_end_is_lost_takes_no_more_keys() {
    for moves in [true, false] {
        let mut typed = Typed::start();
        come_back_asked(&mut typed.screen, b"\x1b[I");
        typed.screen.send(b"\x1b]11;rgb:ff");
        let from = Instant::now();
        let moved = |typed: &mut Typed, till: u64| {
            while from.elapsed() < Duration::from_millis(till) {
                if moves {
                    typed.screen.send(b"\x1b[<35;45;10M");
                }
                std::thread::sleep(Duration::from_millis(8));
            }
        };
        moved(&mut typed, 2300);
        for key in [b"k", b"e", b"p", b"t"] {
            typed.screen.send(key);
            let now = u64::try_from(from.elapsed().as_millis()).unwrap();
            moved(&mut typed, now + 30);
        }
        assert_eq!(typed.saved("kept"), "kept", "moves {moves}");
        typed.screen.close();
        let _ = typed.screen.wait_end();
    }
    let home = project();
    let base = home.path().canonicalize().unwrap();
    let args = ["--desktop-pick", "auto", "."];
    let mut screen = Screen::start_with(&base, &args, &[("HOME", &base)]);
    wait_written(&mut screen, b"\x1b]777;cellix;1;picker\x1b\\");
    screen.send(b"\x1b]11;rgb:ff");
    std::thread::sleep(Duration::from_millis(100));
    screen.send(b"\x1b");
    wait_written(&mut screen, b"\x1b]777;cellix;1;cancelled\x1b\\");
    screen.wait_exit();
}

/// A window that draws in pixels and reports the mouse in them, read by the text and the places
/// Cellix writes beside it (`CELLIX_SCREEN_TEXT`).
#[cfg(unix)]
struct PixelWindow {
    screen: Screen,
    text: std::path::PathBuf,
    /// The cell the terminal has said, in pixels.
    cell: (u16, u16),
    answers: Answers,
    /// How long its trace was as the press with a size behind it was sent.
    fence: usize,
    /// How far what it wrote has been looked through for its questions, and how many there were.
    asked: std::cell::Cell<(usize, usize)>,
    closings: std::cell::Cell<(usize, usize)>,
}

#[cfg(unix)]
impl PixelWindow {
    const CELLS: (u16, u16) = (160, 44);
    /// What its terminal says to all it's asked at the start.
    const ANSWER: &str = "\x1b[6;40;19t\x1b[?1016;2$y\x1b_Gi=31;OK\x1b\\\x1b[?62c";

    fn start(dir: &Path, home: &Path, mode: &str, cache: &Path) -> Self {
        Self::start_set(dir, home, mode, cache, r#"{"interface_size":100}"#)
    }

    /// The same, with these settings.
    fn start_set(dir: &Path, home: &Path, mode: &str, cache: &Path, settings: &str) -> Self {
        Self::start_answering((dir, home, cache), mode, settings, Self::ANSWER)
    }

    /// The same, in a terminal that answers all it's asked at the start with `answer`.
    fn start_answering(
        (dir, home, cache): (&Path, &Path, &Path),
        mode: &str,
        settings: &str,
        answer: &str,
    ) -> Self {
        Self::start_waiting(None, (dir, home, cache), (mode, settings), answer, "1")
    }

    /// The same, where the terminal's answers have so many times as long to come, and started by the
    /// shell `under`, where there's one.
    fn start_waiting(
        under: Option<CommandBuilder>,
        (dir, home, cache): (&Path, &Path, &Path),
        (mode, settings): (&str, &str),
        answer: &str,
        times: &str,
    ) -> Self {
        let config = home.join(".config/cellix");
        std::fs::create_dir_all(&config).unwrap();
        // The terminal's own cells, whatever Interface size comes to be the default.
        std::fs::write(config.join("settings.json"), settings).unwrap();
        let text = home.join("screen.txt");
        let config = home.join(".config");
        let trace = home.join("trace.txt");
        let env = [
            ("HOME", home),
            ("XDG_CONFIG_HOME", config.as_path()),
            ("XDG_CACHE_HOME", cache),
            ("CLAUDE_CONFIG_DIR", Path::new("")),
            ("CELLIX_SCREEN_TEXT", text.as_path()),
            ("CELLIX_INPUT_TRACE", trace.as_path()),
            ("CELLIX_SERVER", Path::new(mode)),
            ("CELLIX_NO_BROKER", Path::new("")),
            (ANSWER_TIMES, Path::new(times)),
        ];
        let answer = answer.as_bytes().to_vec();
        let answers = Arc::new(Mutex::new(vec![(b"\x1b[c".to_vec(), answer)]));
        let said = (Colour::default(), answers.clone());
        let args = ["hello.txt"];
        let screen = match under {
            Some(under) => Screen::start_command(under, dir, &args, &env, said, Self::CELLS),
            None => Screen::start_at(dir, &args, &env, said, Self::CELLS),
        };
        Self {
            screen,
            text,
            cell: (19, 40),
            answers,
            fence: 0,
            asked: std::cell::Cell::default(),
            closings: std::cell::Cell::default(),
        }
    }

    /// The same, whose cells come to be of another size after Cellix has first looked at its
    /// window and before its loop does: as the last of its first questions comes, which is
    /// answered only then. From there the terminal says that size when asked, if it `answers`.
    fn start_changing(folders: (&Path, &Path, &Path), mode: &str, answers: bool) -> Self {
        let trace = folders.1.join("trace.txt");
        let _ = std::fs::remove_file(trace);
        let settings = r#"{"interface_size":100}"#;
        // With long to answer: one that's late has its mouse in cells, where no press is ever
        // refused and so no frame waits.
        let mut window = Self::start_waiting(None, folders, (mode, settings), "", "12");
        window.wait("never asked at its start", |w| {
            let all = w.screen.all.lock().unwrap();
            all.windows(3).any(|said| said == b"\x1b[c")
        });
        window.cell = (20, 40);
        window.window_has_cells_of(window.cell);
        // Past the reader's look at the same bytes, for which there was nothing to say.
        std::thread::sleep(Duration::from_millis(20));
        window.answers_cells_of(answers.then_some(20));
        let size = window.says_wide(20);
        let rest = "\x1b[?1016;2$y\x1b_Gi=31;OK\x1b\\\x1b[?62c";
        window.screen.send(format!("{size}{rest}").as_bytes());
        window
    }

    /// Its trace up to its first frame, whose line is given apart, once there's one.
    fn first_frame(&self) -> (String, String) {
        self.wait("no frame", |w| {
            let trace = w.traced();
            let at = trace.find("window presented frame");
            at.is_some_and(|at| trace[at..].contains('\n'))
        });
        let trace = self.traced();
        let at = trace.find("window presented frame").unwrap();
        let line = trace[at..].lines().next().unwrap().to_owned();
        (trace[..at].to_owned(), line)
    }

    /// The same as Desktop starts it, in a terminal that answers nothing, which says it's 100 by
    /// 32 as Cellix first looks and 126 by 33 before its loop does: the size is set as the first
    /// question comes, whose answer Cellix then waits for in vain.
    fn start_in_desktop(dir: &Path, home: &Path, cache: &Path, args: &[&str]) -> Self {
        let config = home.join(".config");
        std::fs::create_dir_all(config.join("cellix")).unwrap();
        let settings = r#"{"interface_size":100}"#;
        std::fs::write(config.join("cellix/settings.json"), settings).unwrap();
        let text = home.join("screen.txt");
        let trace = home.join("trace.txt");
        for old in [&text, &trace] {
            let _ = std::fs::remove_file(old);
        }
        let env = [
            ("HOME", home),
            ("XDG_CONFIG_HOME", config.as_path()),
            ("XDG_CACHE_HOME", cache),
            ("CLAUDE_CONFIG_DIR", Path::new("")),
            ("CELLIX_SCREEN_TEXT", text.as_path()),
            ("CELLIX_INPUT_TRACE", trace.as_path()),
            ("CELLIX_DESKTOP_PIXELS", Path::new("1")),
        ];
        let answers = Answers::default();
        let said = (Colour::default(), answers.clone());
        let screen = Screen::start_at(dir, args, &env, said, (100, 32));
        let window = Self {
            screen,
            text,
            cell: (16, 36),
            answers,
            fence: 0,
            asked: std::cell::Cell::default(),
            closings: std::cell::Cell::default(),
        };
        let deadline = Instant::now() + WAIT;
        let asked = || {
            let all = window.screen.all.lock().unwrap();
            all.windows(5).any(|said| said == b"\x1b[16t")
        };
        while !asked() {
            assert!(Instant::now() < deadline, "never asked anything");
            std::thread::sleep(Duration::from_millis(1));
        }
        window.window_is((126, 33), (16, 36));
        window
    }

    /// How its first frame was acknowledged, as its trace has it, once there is one: None where
    /// the size came too early or too late for the loop to find it changed before that.
    fn opens(&self) -> Option<String> {
        let deadline = Instant::now() + WAIT;
        loop {
            let trace = self.traced();
            if let Some(at) = trace.find("window presented frame")
                && let Some(end) = trace[at..].find('\n')
            {
                let before = trace[..at].contains("window changed: no press is taken");
                return before.then(|| trace[at..at + end].to_owned());
            }
            assert!(Instant::now() < deadline, "no frame:\n{trace}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// What it has taken of the presses sent since its trace was `before` long, once it has
    /// taken `count`: how many it refused.
    fn refused(&self, before: usize, count: usize) -> usize {
        self.wait("the press never came", |w| {
            let trace = &w.traced()[before..];
            trace.matches("window takes mouse Up(Left)").count() >= count
        });
        let trace = &self.traced()[before..];
        trace.matches("window drops a press: moved").count()
    }

    fn sidecar(&self, kind: &str) -> String {
        std::fs::read_to_string(self.text.with_extension(kind)).unwrap_or_default()
    }

    /// How far down the middle of each row is, in pixels.
    fn rows(&self) -> impl Fn(usize) -> usize {
        let rows: Vec<usize> = (self.sidecar("rows").lines())
            .filter_map(|middle| middle.parse().ok())
            .collect();
        let high = usize::from(self.cell.1);
        move |y| rows.get(y).copied().unwrap_or(y * high + high / 2)
    }

    /// Where `words` are painted, in cells from the left and in pixels from the top: a button's
    /// from their middle, others from where they start.
    fn painted(&self, words: &str) -> Vec<(f32, usize)> {
        let row = self.rows();
        let painted = self.sidecar("paint");
        let painted = painted.lines().filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let x: f32 = parts.next()?.parse().ok()?;
            let y: f32 = parts.next()?.parse().ok()?;
            (parts.next()? == words).then(|| (x, row(y as usize)))
        });
        painted.collect()
    }

    /// The same, and where they're written in cells.
    fn places(&self, words: &str) -> Vec<(f32, usize)> {
        let row = self.rows();
        let text = self.sidecar("txt");
        let written = text.lines().enumerate().filter_map(|(y, line)| {
            let at = line.find(words)?;
            Some((line[..at].chars().count() as f32, row(y)))
        });
        self.painted(words).into_iter().chain(written).collect()
    }

    fn wait(&self, what: &str, met: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + WAIT;
        while !met(self) {
            assert!(
                Instant::now() < deadline,
                "{what}:\n{}\n{}",
                self.sidecar("txt"),
                trace_end(&self.text.with_file_name("trace.txt"))
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The topmost row with a button of each name, and the middle of each across it, where a
    /// button's words are painted from: `(from, to, pixels down)`.
    fn beside(&self, from: &str, to: &str) -> Option<(f32, f32, usize)> {
        let others = self.painted(to);
        (self.painted(from).into_iter())
            .filter_map(|(x, y)| {
                let (other, _) = others.iter().find(|(_, row)| *row == y)?;
                Some((x, *other, y))
            })
            .min_by_key(|(.., y)| *y)
    }

    /// A press and its release `x` cells across, `y` pixels down.
    fn press(&self, x: f32, y: usize) -> Vec<u8> {
        Self::press_at((x * f32::from(self.cell.0)) as usize, y)
    }

    /// The same at a pixel.
    fn press_at(across: usize, y: usize) -> Vec<u8> {
        let (across, down) = (across + 1, y + 1);
        format!("\x1b[<0;{across};{down}M\x1b[<0;{across};{down}m").into_bytes()
    }

    /// The terminal says its cell is so wide.
    fn says_wide(&self, wide: u16) -> String {
        format!("\x1b[6;{};{wide}t", self.cell.1)
    }

    /// How its start went: whether Cellix's question came and was answered, and the trace.
    fn start_said(&self) -> String {
        let has = |bytes: &Raw, what: &[u8]| {
            let bytes = bytes.lock().unwrap();
            bytes.windows(what.len()).any(|part| part == what)
        };
        format!(
            "asked: {}, answered: {}\n{}",
            has(&self.screen.all, b"\x1b[c"),
            has(&self.screen.raw, b"<told "),
            self.traced()
        )
    }

    fn traced(&self) -> String {
        std::fs::read_to_string(self.text.with_file_name("trace.txt")).unwrap_or_default()
    }

    /// How far from the middle of the button `from`, at `x`, to press, and which cell width then
    /// has that press on `to`, whose middle is at `other`: by how many times further right a
    /// width takes it.
    fn lands(from: (&str, f32), to: (&str, f32), times: impl Fn(u16) -> f32) -> (f32, u16) {
        (8..60)
            .filter(|wide| *wide != 19)
            .filter_map(|wide| Some((Self::reaches(from, to, times(wide))?, wide)))
            .min_by(|(a, _), (b, _)| a.abs().total_cmp(&b.abs()))
            .unwrap_or_else(|| panic!("no width puts {from:?} on {to:?}"))
    }

    fn along(from: (&str, f32), to: (&str, f32), times: f32) -> f32 {
        Self::reaches(from, to, times)
            .unwrap_or_else(|| panic!("{from:?} isn't on {to:?}, {times} times as far"))
    }

    /// How far from its middle a press on `from` is on `to` too, `times` as far right: as near
    /// the middle as can be, and among the letters of both, so never in the gap between.
    fn reaches(from: (&str, f32), to: (&str, f32), times: f32) -> Option<f32> {
        let within = |words: &str| words.len() as f32 / 2.0 - 0.75;
        let steps = (within(from.0) * 4.0) as i32;
        (-steps..=steps)
            .map(|step| step as f32 / 4.0)
            .filter(|along| ((from.1 + along) * times - to.1).abs() < within(to.0))
            .min_by(|a, b| a.abs().total_cmp(&b.abs()))
    }

    /// Presses `from` on a frame painted at another cell width and not acknowledged, the start
    /// of a pointer's move holding that, as the width goes back to the one before it, at which
    /// those pixels are `to`. `steady`: that press again, once such a frame is acknowledged, and
    /// nothing goes back. None where the window had given up on that start all the same, as it
    /// does after a second: it's to be done again.
    fn press_as_the_cell_comes_back(
        &mut self,
        from: &str,
        to: &str,
        steady: Option<&Pressed>,
    ) -> Option<Pressed> {
        let old = self.cell.0;
        let (x, other, _) = self.beside(from, to).expect("both on a row");
        // By where they stand in cells, which the width leaves as they are.
        let times = |wide| f32::from(wide) / f32::from(old);
        let wide = match steady {
            Some(pressed) => pressed.made,
            None => Self::lands((from, x), (to, other), times).1,
        };
        let before = self.traced().len();
        let start = if steady.is_some() { "" } else { "\x1b[" };
        let read = format!("{}{start}", self.says_wide(wide));
        self.screen.send(read.as_bytes());
        self.cell.0 = wide;
        // A start is given up after a second, and a slow terminal takes a frame for longer: a
        // move ends it and the next begins, so one is always there and never old.
        let (asked, mut renewed) = (Instant::now(), Instant::now());
        loop {
            let traced = self.traced().split_off(before);
            if traced.contains("acked after the keys waiting")
                || steady.is_some() && traced.contains("window presented frame")
                || traced.contains(GAVE_UP)
            {
                break;
            }
            assert!(
                asked.elapsed() < WAIT,
                "never painted at the new size:{traced}"
            );
            if steady.is_none() && renewed.elapsed() > Duration::from_millis(200) {
                renewed = Instant::now();
                self.screen.send(b"<35;40;300M\x1b[");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if steady.is_some() {
            std::thread::sleep(READ * 3);
        } else if self.gave_up() {
            return None;
        }
        // Each frame's own middles.
        let (now, there, y) = self.beside(from, to).expect("both on a row");
        if let Some(pressed) = steady {
            // The very pixel, on this frame's own button.
            let (across, y) = pressed.pixel;
            let again = Pressed::new((from, now), None, (wide, wide), (across, y));
            self.screen.send(&Self::press_at(across, y));
            return Some(again);
        }
        let along = Self::along((from, now), (to, there), times(wide));
        let across = ((now + along) * f32::from(wide)) as usize;
        let pressed = Pressed::new((from, now), Some((to, there)), (wide, old), (across, y));
        let press = String::from_utf8(Self::press_at(across, y)).unwrap();
        self.cell.0 = old;
        let read = format!("<35;40;300M{press}{}", self.says_wide(old));
        self.screen.send(read.as_bytes());
        Some(pressed)
    }

    /// Whether the window has given up on input whose end came too late.
    fn gave_up(&self) -> bool {
        let gave_up = self.traced().contains(GAVE_UP);
        if gave_up {
            eprintln!("{}", trace_end(&self.text.with_file_name("trace.txt")));
        }
        gave_up
    }

    /// Presses `from` where the window shows it, as the cell comes to have a width at which
    /// those pixels are `to`: answered in the same read, or `guessed` from the window's pixels
    /// with its frame still being written. `steady`: that press again, and no width changes.
    fn press_as_the_cell_changes(
        &mut self,
        from: &str,
        to: &str,
        how: Change,
        steady: Option<&Pressed>,
    ) -> Option<Pressed> {
        if how == Change::Back {
            return self.press_as_the_cell_comes_back(from, to, steady);
        }
        let guessed = how == Change::Guessed;
        let (x, other, y) = self.beside(from, to).expect("both on a row");
        let old = self.cell.0;
        if let Some(pressed) = steady {
            let again = Pressed::new((from, x), None, (old, old), pressed.pixel);
            self.screen
                .send(&Self::press_at(pressed.pixel.0, pressed.pixel.1));
            return Some(again);
        }
        let times = |wide| f32::from(old) / f32::from(wide);
        let (along, wide) = Self::lands((from, x), (to, other), times);
        let across = ((x + along) * f32::from(old)) as usize;
        let pressed = Pressed::new((from, x), Some((to, other)), (old, wide), (across, y));
        let press = Self::press_at(across, y);
        self.cell.0 = wide;
        if guessed {
            // It no longer says, and its window's pixels do.
            self.answers.lock().unwrap().clear();
            let gate = self.screen.gate.clone();
            let asked = |screen: &Screen| {
                let all = screen.all.lock().unwrap();
                all.windows(5).filter(|w| *w == b"\x1b[16t").count()
            };
            let before = asked(&self.screen);
            let (cols, rows) = Self::CELLS;
            let size = PtySize {
                rows,
                cols,
                pixel_width: cols * wide,
                pixel_height: rows * self.cell.1,
            };
            let pty = self.screen.pty.as_ref().unwrap();
            pty.master.resize(size).unwrap();
            // Asked and not answered, it guesses, and the frame it's stuck in is the one at the
            // guess: any before that is read.
            let deadline = Instant::now() + WAIT;
            while asked(&self.screen) == before {
                assert!(Instant::now() < deadline, "never asked its cell's size");
                std::thread::sleep(Duration::from_millis(1));
            }
            let shut = gate.lock().unwrap();
            stuck_in_a_write(&self.screen);
            self.screen.send(&press);
            std::thread::sleep(Duration::from_millis(200));
            drop(shut);
        } else {
            let mut read = press;
            read.extend_from_slice(self.says_wide(wide).as_bytes());
            self.fence = self.traced().len();
            self.screen.send(&read);
        }
        Some(pressed)
    }

    /// What became of the press sent at `fence` with a size behind it, by its trace as it is once
    /// both have been taken.
    fn attempt(&self) -> (Attempt, String) {
        let limit = Instant::now() + WAIT;
        loop {
            let trace = self.traced();
            let sent = &trace[self.fence..];
            let whole = sent.contains("window read CellSize")
                && sent.contains("window takes mouse Up(Left)");
            if whole || Instant::now() > limit {
                return (Attempt::of(&trace, self.fence), trace);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// What of a refused press isn't as it should be: the window's loop drops it and says so,
    /// which the same words on a card don't show, and a server's window has the server's frames.
    fn refused_wrongly(&self, mode: &str) -> Vec<&'static str> {
        let said = self.says_soon("It moved as you pressed");
        let traced = self.traced();
        let mut wrong = Vec::new();
        if !said {
            wrong.push("nothing said");
        }
        if !traced.contains("window drops a press: moved") {
            wrong.push("not dropped by the window");
        }
        // Its frames, or the state it draws from.
        let served =
            traced.contains("window took frame") || traced.contains("window receives StateStart");
        if served != mode.is_empty() {
            wrong.push("not the window it's meant to be");
        }
        wrong
    }

    /// The terminal's window comes to have cells of this size, or says no pixels at all.
    fn window_has_cells_of(&self, cell: (u16, u16)) {
        self.window_is(Self::CELLS, cell);
    }

    /// It comes to have so many columns and rows, of cells of this size.
    fn window_is(&self, (cols, rows): (u16, u16), (wide, high): (u16, u16)) {
        let size = PtySize {
            rows,
            cols,
            pixel_width: cols * wide,
            pixel_height: rows * high,
        };
        self.screen
            .pty
            .as_ref()
            .unwrap()
            .master
            .resize(size)
            .unwrap();
    }

    /// What it says from here when it's asked its cells' size: this, or nothing.
    fn answers_cells_of(&self, wide: Option<u16>) {
        let mut answers = self.answers.lock().unwrap();
        answers.clear();
        if let Some(wide) = wide {
            let size = self.says_wide(wide).into_bytes();
            answers.push((b"\x1b[16t".to_vec(), size));
            answers.push((b"\x1b[c".to_vec(), b"\x1b[?62c".to_vec()));
        }
    }

    /// How often it has asked its terminal how big a cell is.
    fn cells_asked(&self) -> usize {
        self.counted(&self.asked, b"\x1b[16t")
    }

    /// How often it has written `what`, looked for in what's new since the last look: this holds
    /// up whoever reads the terminal, and with that Cellix, for as long as it takes.
    fn counted(&self, before: &std::cell::Cell<(usize, usize)>, what: &[u8]) -> usize {
        let all = self.screen.all.lock().unwrap();
        let (from, had) = before.get();
        let new = all[from..].windows(what.len());
        let count = had + new.filter(|said| *said == what).count();
        let next = (all.len() + 1).saturating_sub(what.len());
        before.set((next.max(from), count));
        count
    }

    /// How often it asked for its device attributes behind that.
    fn closings_asked(&self) -> usize {
        self.counted(&self.closings, b"\x1b[16t\x1b[c")
    }

    /// How many columns the last frame shown since `before` has.
    fn columns(&self, before: usize) -> Option<u16> {
        let trace = self.traced().split_off(before);
        trace
            .lines()
            .rev()
            .find_map(presented)
            .map(|(wide, _)| wide)
    }

    fn wait_asked(&self, times: usize) {
        self.wait("never asked its cells", |w| w.cells_asked() >= times);
    }

    /// When the window first said this since `before`, in seconds, by its own clock.
    fn said_at(&self, before: usize, what: &str) -> f64 {
        let trace = self.traced().split_off(before);
        let line = trace.lines().find(|line| line.contains(what));
        let line = line.unwrap_or_else(|| panic!("never said {what:?}:\n{trace}"));
        line.split(' ').next().unwrap().parse().unwrap()
    }

    /// How long the question since `before` was out, in seconds, till the window went by its cells
    /// again. A press alone doesn't say: one is refused till the redraw as well, half a second in a
    /// debug build.
    fn waited(&self, before: usize) -> f64 {
        let asked = self.said_at(before, "window asks its cell");
        self.said_at(before, "window knows its cells again") - asked
    }

    /// Sends `read` and a press behind it in one write, and says what became of the press.
    fn presses_after(&mut self, before: usize, read: &str) -> Taken {
        let ups = |w: &Self| {
            let trace = w.traced();
            trace[before..]
                .matches("window takes mouse Up(Left)")
                .count()
        };
        let had = ups(self);
        let press = Self::press_at(1500, 700);
        self.screen
            .send(&[read.as_bytes().to_vec(), press].concat());
        self.wait("a press never came", |w| ups(w) > had);
        let trace = self.traced().split_off(before);
        let taken = *Taken::each(&trace).last().unwrap();
        // One behind a frame acknowledged after waiting keys, as these presses are, is no sooner
        // than it may be: `each` can't tell from that line alone.
        let settled = trace.rfind("window knows its cells again");
        let shown = settled.is_some_and(|at| trace[at..].contains("window presented frame"));
        if taken == Taken::Guarded && shown {
            return Taken::Settled;
        }
        taken
    }

    /// Presses till one is taken, and says how long after `from` that was.
    fn taken_since(&mut self, before: usize, from: Instant) -> Duration {
        loop {
            let sent = from.elapsed();
            match self.presses_after(before, "") {
                Taken::Dropped => {}
                Taken::Guarded => panic!("taken too early:\n{}", &self.traced()[before..]),
                Taken::Before | Taken::Settled => return sent,
            }
            assert!(
                from.elapsed() < WAIT,
                "takes no press:\n{}",
                &self.traced()[before..]
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Whether it comes to say so within a few seconds.
    fn says_soon(&self, words: &str) -> bool {
        let deadline = Instant::now() + Duration::from_secs(4);
        while !self.says(words) {
            if Instant::now() > deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        true
    }

    fn says(&self, words: &str) -> bool {
        self.sidecar("txt").contains(words) || self.sidecar("paint").contains(words)
    }
}

/// How the cell's size changes round a press.
#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    /// Said by the terminal in the press's own read.
    Said,
    /// Guessed from the window's pixels, with the frame at it still being written.
    Guessed,
    /// Said and painted, and gone back in the press's own read (codex-review on 670a4bbf9, 2).
    Back,
}

/// What the window's trace says as it gives up on input begun and not ended.
#[cfg(unix)]
const GAVE_UP: &str = "window gives up on an input";

/// Where a press was made, and which button its pixel is on at the cell's other width.
#[cfg(unix)]
#[derive(Clone, Debug)]
struct Pressed {
    words: String,
    pixel: (usize, usize),
    /// The cell's width as it was made.
    made: u16,
}

#[cfg(unix)]
impl Pressed {
    /// `made` and `then` are the cell's widths as it's pressed and after, when it's on `to`.
    fn new(
        from: (&str, f32),
        to: Option<(&str, f32)>,
        (made, then): (u16, u16),
        pixel: (usize, usize),
    ) -> Self {
        let on = |(words, middle): (&str, f32), wide: u16| {
            let at = pixel.0 as f32 / f32::from(wide);
            let off = at - middle;
            assert!(off.abs() < words.len() as f32 / 2.0, "{off} from {words}");
            format!("{words}, middle {middle:.2}, at {at:.2} ({off:+.2}), cell {wide}")
        };
        let mut words = format!("pixel {}: on {}", pixel.0, on(from, made));
        if let Some(to) = to {
            words += &format!("; then on {}", on(to, then));
        }
        Self { words, pixel, made }
    }
}

/// Every way, for a window of its own process and the server's, side by side, and what's wrong in
/// any, as `case` adds it. And each press is made again in a window whose cells keep their size
/// (`steady`), at the very pixel, where `case` has it do what the button it's on does.
#[cfg(unix)]
fn as_the_cell_changes(
    case: impl Fn(&str, Change, Option<&Pressed>, &mut Vec<String>) -> Option<Pressed> + Sync,
) {
    let ways = |mode: &str| {
        let mut wrong = Vec::new();
        let [said, guessed, back] = [Change::Said, Change::Guessed, Change::Back].map(|how| {
            // One that never came to its press says nothing either way.
            (0..5)
                .find_map(|_| case(mode, how, None, &mut wrong))
                .unwrap_or_else(|| panic!("server {mode:?}, {how:?}: never in time"))
        });
        assert_eq!(said.pixel, guessed.pixel);
        for (how, pressed) in [(Change::Said, said), (Change::Back, back)] {
            eprintln!("server {mode:?}, {how:?}: {}", pressed.words);
            let steady = case(mode, how, Some(&pressed), &mut wrong).unwrap();
            eprintln!("server {mode:?}, {how:?}, steady: {}", steady.words);
        }
        wrong
    };
    let wrong = std::thread::scope(|scope| {
        let server = scope.spawn(|| ways(""));
        let mut wrong = ways("local");
        wrong.extend(server.join().unwrap());
        wrong
    });
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The first press on Desktop's first frame counts, though Desktop set the window's size after
/// Cellix had first looked at it: that was over before there was a frame, and one that looked
/// finished refused the press (to-do #341: 3 of 72 starts on Linux, and GitHub's runs). In the
/// window that Desktop starts on a folder and in one it attaches to that folder's workspace, both
/// of which hold their page themselves: Desktop has no window here that shows a server's frames.
/// A press made before that frame was acknowledged is refused as ever, and so is one that comes
/// with a new size, or the word of one with the same numbers.
#[test]
#[cfg(unix)]
fn the_first_press_on_desktops_first_frame_counts() {
    let dir = project();
    let root = dir.path().canonicalize().unwrap();
    let files = ["first.txt", "second.txt"];
    for file in files {
        std::fs::write(root.join(file), format!("{file} is open")).unwrap();
    }
    // Short, since a socket's path has to fit in about a hundred bytes.
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let home = tempfile::tempdir().unwrap();
    let start =
        |home: &Path, args: &[&str]| PixelWindow::start_in_desktop(&root, home, cache.path(), args);
    // Until the size came between Cellix's first look and its loop's.
    let opened = |home: &Path, args: &[&str]| {
        for _ in 0..5 {
            let window = start(home, args);
            match window.opens() {
                Some(first) => return (window, first),
                None => eprintln!("{args:?}: the size came at another time"),
            }
        }
        panic!("{args:?}: never in time");
    };
    let runtime = |window: &mut PixelWindow| {
        let ready = b"777;cellix;1;ready;";
        wait_written(&mut window.screen, ready);
        let all = window.screen.all.lock().unwrap();
        let at = all.windows(ready.len()).position(|w| w == ready).unwrap() + ready.len();
        String::from_utf8(all[at..at + 32].to_vec()).unwrap()
    };
    let place = |window: &PixelWindow, file: &str| {
        let (x, y) = *window.places(file).first().expect("the file's row");
        (x + 2.0, y)
    };
    let counts = |args: &[&str], home: &Path, file: &str| {
        let (mut window, first) = opened(home, args);
        assert!(!first.contains("after the keys"), "{args:?}: {first}");
        let words = format!("{file} is open");
        assert!(!window.says(&words), "{args:?}: open before any press");
        let (x, y) = place(&window, file);
        let before = window.traced().len();
        window.screen.send(&window.press(x, y));
        let refused = window.refused(before, 1);
        assert_eq!(refused, 0, "{args:?}: {first}\n{}", window.traced());
        window.wait("the file never opened", |w| w.says(&words));

        // The word of a new size, and a new size: a press once it's seen, and before it's settled.
        for told in [true, false] {
            let refused = (0..5).any(|n| {
                std::thread::sleep(Duration::from_millis(600));
                let before = window.traced().len();
                if told {
                    window.screen.signal(libc::SIGWINCH);
                } else {
                    window.window_is((120 + n, 33), window.cell);
                }
                window.wait("the change was never seen", |w| {
                    w.traced()[before..].contains("window changed: no press is taken")
                });
                window.screen.send(&window.press(x, y));
                window.refused(before, 1);
                let trace = &window.traced()[before..];
                let verdict = verdict_on_one(trace);
                assert_ne!(verdict, Verdict::Wrong, "{args:?}, told {told}:\n{trace}");
                if verdict == Verdict::Again {
                    eprintln!("{args:?}, told {told}: the press came late");
                }
                verdict == Verdict::Refused
            });
            assert!(refused, "{args:?}, told {told}: no press before it settled");
        }
        (window, (x, y))
    };
    let desktop = ["--desktop", "dark", "."];
    let (mut window, at) = counts(&desktop, home.path(), files[0]);
    let id = runtime(&mut window);
    // The first stays open, as a broker with nothing running ends with its last window. The
    // second has a home of its own, where its trace and its screen's text are.
    let other = tempfile::tempdir().unwrap();
    let attach = ["--desktop-attach", id.as_str(), "dark", "."];
    let (mut second, _) = counts(&attach, other.path(), files[1]);
    assert_eq!(runtime(&mut second), id, "another workspace");
    for mut window in [second, window] {
        window.screen.close();
        let _ = window.screen.wait_end();
    }

    // And where a press waits already as the first frame is written.
    let early = (0..5).any(|_| {
        let mut window = start(home.path(), &desktop);
        window.wait("its loop never saw the size", |w| {
            let trace = w.traced();
            trace.contains("window changed: no press") || trace.contains("window presented")
        });
        window.screen.send(&window.press(at.0, at.1));
        let first = window
            .opens()
            .filter(|first| first.contains("after the keys"));
        let Some(first) = first else {
            eprintln!("the press came at another time");
            return false;
        };
        assert_eq!(window.refused(0, 1), 1, "{first}\n{}", window.traced());
        true
    });
    assert!(early, "no press was ever waiting");
}

/// A quit, a press and a cell's new size in one read end Cellix as a quit does: the press, which
/// that size leaves out, asked a workspace to say so with the last one gone, and Cellix panicked
/// (codex-review on 670a4bbf9, 1).
#[test]
#[cfg(unix)]
fn a_press_read_with_the_quit_that_ends_cellix_asks_nothing() {
    for mode in ["local", ""] {
        let dir = project();
        let cache = tempfile::tempdir_in("/tmp").unwrap();
        let home = tempfile::tempdir().unwrap();
        let env = [
            ("HOME", home.path()),
            ("XDG_CACHE_HOME", cache.path()),
            ("CELLIX_SERVER", Path::new(mode)),
        ];
        let _stop = StopServer::new(dir.path(), &env);
        let mut window = PixelWindow::start(dir.path(), home.path(), mode, cache.path());
        window.wait("no page", |w| w.says("hello from a file"));
        std::thread::sleep(READ);
        let read = format!("\x11\x1b[<0;400;400M{}", window.says_wide(17));
        window.screen.send(read.as_bytes());
        let PixelWindow { mut screen, .. } = window;
        exits_well(&mut screen.child, &screen.all, WAIT);
    }
}

/// An agent outside Cellix asks to start one in it, which a card asks the person. What the asking
/// came to, once it's answered.
#[cfg(unix)]
fn ask_to_start(
    root: &Path,
    home: &Path,
    cache: &Path,
) -> std::sync::mpsc::Receiver<std::process::Output> {
    use std::process::{Command, Stdio};
    let fake = root.join("fake-agent");
    crate::test_program::write_program(&fake, FAKE_AGENT).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_cellix"));
    command
        .args(["agent", "run", "--name", "helper", "--task", "hi"])
        .arg(&fake)
        .current_dir(root)
        .env("HOME", home)
        .env("XDG_CACHE_HOME", cache)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in ["CELLIX_NAME", "CELLIX_HELD", "CLAUDECODE", "GEMINI_CLI"] {
        command.env_remove(name);
    }
    let (send, answered) = std::sync::mpsc::channel();
    std::thread::spawn(move || send.send(command.output().unwrap()));
    answered
}

/// A pointer that never rests, with presses in it, as the cell's size changes: none of them
/// answers while it goes on, and once it stops a press does, so the window never stays shut
/// (#316). The presses are where Deny was and nothing is at the new size.
#[test]
#[cfg(unix)]
fn presses_answer_again_once_a_flood_of_moves_ends() {
    let dir = project();
    let root = dir.path().canonicalize().unwrap();
    let cache = tempfile::tempdir_in("/tmp").unwrap();
    let home = tempfile::tempdir().unwrap();
    let env = [
        ("HOME", home.path()),
        ("XDG_CACHE_HOME", cache.path()),
        ("CELLIX_SERVER", Path::new("local")),
    ];
    let _stop = StopServer::new(&root, &env);
    let mut window = PixelWindow::start(&root, home.path(), "local", cache.path());
    window.wait("no page", |w| w.says("hello from a file"));
    let answered = ask_to_start(&root, home.path(), cache.path());
    window.wait("no card", |w| {
        w.beside("Deny", "Always Allow Here").is_some()
    });
    std::thread::sleep(READ * 3);
    let (x, _, y) = window.beside("Deny", "Always Allow Here").unwrap();
    let press = String::from_utf8(window.press(x, y)).unwrap();
    // Left of Deny by a few cells, still on the card.
    let wide = (20..60)
        .find(|wide| x * 19.0 / f32::from(*wide) < x - 4.5)
        .unwrap();
    let moves: String = (0..60)
        .map(|n| format!("\x1b[<35;{};{}M", 300 + n, y + 1))
        .collect();
    let (size, until) = (
        window.says_wide(wide),
        Instant::now() + Duration::from_secs(2),
    );
    window
        .screen
        .send(format!("{moves}{size}{press}").as_bytes());
    while Instant::now() < until {
        window.screen.send(format!("{moves}{press}").as_bytes());
    }
    window.cell.0 = wide;
    std::thread::sleep(Duration::from_secs(1));
    assert!(window.traced().contains("window drops a press: moved"));
    if let Ok(out) = answered.try_recv() {
        panic!("answered in the flood: {out:?}");
    }
    let (x, _, y) = window.beside("Deny", "Always Allow Here").expect("a card");
    let press = window.press(x, y);
    window.screen.send(&press);
    let out = answered.recv_timeout(WAIT).expect("denied");
    assert!(!out.status.success(), "{out:?}");
}

/// The columns and rows of the frame that a line of the window's trace says was put on the screen.
/// Other lines name a size too: of a frame that only came, or is waited for.
#[cfg(unix)]
fn presented(line: &str) -> Option<(u16, u16)> {
    let (_, size) = line
        .split_once(" window presented frame ")?
        .1
        .split_once(" at ")?;
    let (wide, high) = size.split(',').next()?.split_once('x')?;
    Some((wide.parse().ok()?, high.parse().ok()?))
}

/// A press low in the editor, read with a paste and a shorter cell, by which it's past the last
/// row and on the other workspace's tile: the paste goes to the workspace in front, and the other
/// gets nothing (#316, codex-review on dca2c0be6, 1). Nor does it where the size said, after a
/// guess, leaves every cell as large as it was and the grid with fewer rows (on ae718a4aa, 2).
#[test]
#[cfg(unix)]
fn a_paste_goes_to_no_other_workspace_as_the_cell_size_changes() {
    // Whether its press was read with the size: one before it is to be made again.
    let case = |mode: &str, late: bool| {
        // Short, since a socket's path has to fit in about a hundred bytes.
        let parent = tempfile::tempdir_in("/tmp").unwrap();
        let cache = tempfile::tempdir_in("/tmp").unwrap();
        let home = tempfile::tempdir().unwrap();
        let env = [
            ("HOME", home.path()),
            ("XDG_CACHE_HOME", cache.path()),
            ("CELLIX_SERVER", Path::new(mode)),
        ];
        let root = |name: &str| {
            let root = parent.path().join(name);
            std::fs::create_dir(&root).unwrap();
            std::fs::write(root.join("hello.txt"), format!("this is {name}\n")).unwrap();
            root.canonicalize().unwrap()
        };
        let (alpha, beta) = (root("alpha"), root("beta"));
        let _stops = [StopServer::new(&alpha, &env), StopServer::new(&beta, &env)];
        // Opened once and quit, it comes back beside the next.
        let mut screen = Screen::start_with(&alpha, &["hello.txt"], &env);
        screen.wait_for("this is alpha");
        screen.send(b"\x11");
        screen.wait_exit();
        drop(screen);
        let settings = if late {
            r#"{"interface_base":110,"interface_size":80,"row_height":"comfortable"}"#
        } else {
            r#"{"interface_size":100}"#
        };
        let mut window = PixelWindow::start_set(&beta, home.path(), mode, cache.path(), settings);
        window.wait("no page", |w| w.says("this is beta"));
        window.wait("no tile", |w| !w.places("alpha").is_empty());
        std::thread::sleep(READ * 3);
        if late {
            // The terminal says nothing in time, and the window's pixels are the guess.
            window.answers_cells_of(None);
            window.window_has_cells_of((19, 22));
            window.cell.1 = 22;
            // Shown and acknowledged since, or the guard of the change itself would refuse the
            // press. One whose acknowledgement waited for input doesn't say when it came.
            window.wait("no frame by the guess", |w| {
                let trace = w.traced();
                let guessed = trace.find("window knows its cells again");
                guessed.is_some_and(|at| {
                    let mut lines = trace[at..].lines();
                    lines.any(|line| presented(line).is_some() && line.ends_with("x44, acked"))
                })
            });
        }
        let (x, _) = (window.places("alpha").into_iter())
            .max_by_key(|(_, y)| *y)
            .unwrap();
        let (_, rows) = PixelWindow::CELLS;
        // The grid as last put on the screen, in columns and rows.
        let grid = |w: &PixelWindow| w.traced().lines().rev().find_map(presented).unwrap();
        let shown = grid(&window);
        let press = if late {
            // By 22 pixels a line there are 44 rows of 22, and by 21, 42 of 22: the row above the
            // last two is the tile's by then, with every cell as large as it was.
            window.cell.1 = 21;
            let across = x * f32::from(PixelWindow::CELLS.0 * window.cell.0) / f32::from(shown.0);
            PixelWindow::press_at(across as usize + 4, 913)
        } else {
            let low = usize::from(rows - 6) * usize::from(window.cell.1);
            window.cell.1 = 32;
            assert!(low > usize::from(rows) * 32, "past the last row by then");
            window.press(x, low)
        };
        let press = String::from_utf8(press).unwrap();
        let size = window.says_wide(window.cell.0);
        let read = format!("{press}{size}\x1b[200~pasted-words\x1b[201~");
        window.fence = window.traced().len();
        window.screen.send(read.as_bytes());
        window.wait("not pasted in front", |w| {
            w.says("pasted-words") && w.says("this is beta")
        });
        assert!(!window.says("this is alpha"), "{mode}");
        let (attempt, trace) = window.attempt();
        if matches!(attempt, Attempt::Split { .. }) {
            return false;
        }
        assert_eq!(attempt, Attempt::Refused, "{mode}, late {late}:\n{trace}");
        if late {
            window.wait("no grid by the size said", |w| grid(w).1 + 2 == shown.1);
            assert_eq!(grid(&window).0, shown.0, "{mode}: as wide as before");
        }
        true
    };
    for (mode, late) in [("local", false), ("", false), ("local", true), ("", true)] {
        let refused = (0..5).any(|_| case(mode, late));
        assert!(refused, "{mode}, late {late}: never read with the size");
    }
}

/// A press on Deny stays off Always Allow Here though the cell's size changes with it: answered
/// in the very read, guessed with the frame at it still being written, or painted and gone back.
/// It answers nothing and says so, the card stands, and Deny pressed where it then is denies
/// (#316, codex-review on fe4da3f7d, 5).
#[test]
#[cfg(unix)]
fn a_press_on_deny_allows_nothing_as_the_cell_size_changes() {
    as_the_cell_changes(|mode, how, steady, wrong| {
        let case = format!("server {mode:?}, {how:?}");
        let dir = project();
        let root = dir.path().canonicalize().unwrap();
        // Short, since a socket's path has to fit in about a hundred bytes.
        let cache = tempfile::tempdir_in("/tmp").unwrap();
        let home = tempfile::tempdir().unwrap();
        let env = [
            ("HOME", home.path()),
            ("XDG_CACHE_HOME", cache.path()),
            ("CELLIX_SERVER", Path::new(mode)),
        ];
        let _stop = StopServer::new(&root, &env);
        let mut window = PixelWindow::start(&root, home.path(), mode, cache.path());
        window.wait("no page", |w| w.says("hello from a file"));
        let answered = ask_to_start(&root, home.path(), cache.path());
        window.wait("no card", |w| {
            w.beside("Deny", "Always Allow Here").is_some()
        });
        // A card takes no press in its first 300 ms.
        std::thread::sleep(READ * 3);
        let pressed = window.press_as_the_cell_changes("Deny", "Always Allow Here", how, steady)?;
        if steady.is_some() {
            let out = answered.recv_timeout(WAIT).expect("denied");
            assert!(denied(&out), "{case}, steady: {out:?}");
            return Some(pressed);
        }
        let wrongly = window.refused_wrongly(mode);
        let answer = answered.recv_timeout(Duration::from_secs(2));
        if how == Change::Said {
            let (attempt, trace) = window.attempt();
            let aimed = match attempt {
                Attempt::Refused => false,
                Attempt::Split { dropped } => match &answer {
                    Ok(out) => !dropped && denied(out),
                    Err(_) => dropped,
                },
                Attempt::Wrong => {
                    wrong.push(format!("{case}: {answer:?}:\n{trace}"));
                    return Some(pressed);
                }
            };
            if aimed {
                return None;
            }
        }
        if let Ok(out) = answer {
            wrong.push(format!("{case}: {}: answered {out:?}", pressed.words));
            return Some(pressed);
        }
        if how == Change::Back && window.gave_up() {
            return None;
        }
        wrong.extend(wrongly.iter().map(|what| format!("{case}: {what}")));
        let (x, _, y) = window.beside("Deny", "Always Allow Here").expect("a card");
        window.screen.send(&window.press(x, y));
        let out = answered.recv_timeout(WAIT).expect("denied");
        assert!(denied(&out), "{case}: {out:?}");
        Some(pressed)
    });
}

/// How the window changes just before a press, and what's said of its cells then.
#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Resized {
    /// Its cells are of another size, which the terminal says when it's asked.
    Told,
    /// They are, and it says nothing: the window's pixels are the guess.
    Silent,
    /// Changed and changed back: the size said is the one it had.
    Same,
    /// It says nothing, nor how many pixels it has, so there's no guess either.
    NoPixels,
    /// Only the signal comes, with every number as it was.
    Signal,
}

/// A window whose cells changed as Cellix started isn't drawn till the terminal has said how large
/// they are: that first frame counts a press, where it looked finished and refused it (to-do
/// #358). Here, with a server that draws it, and with that server found running.
///
/// It waits 450 ms at the most, so a Cellix that stood still for so long draws it unsettled, as it's
/// to. Only by the wait's own age, as it says it on giving up, is that another try, and with a
/// server of its own again: the first start is to find none. One held still by a signal shows it.
#[test]
#[cfg(unix)]
fn the_first_frame_waits_for_a_window_that_settles() {
    // Whether it was settled in time, with all that goes for its first press then.
    let settles = |folders: (&Path, &Path, &Path), mode: &str, held: bool| {
        let mut window = PixelWindow::start_changing(folders, mode, true);
        if held {
            let trace = window.text.with_file_name("trace.txt");
            wait_traced(&trace, "waited", |said| {
                said.contains("window's first frame waits from here")
            });
            window.screen.signal(libc::SIGSTOP);
            std::thread::sleep(Duration::from_millis(600));
            window.screen.signal(libc::SIGCONT);
        }
        let (before, first) = window.first_frame();
        let what = format!("{mode:?}: {first}\n{before}");
        assert!(
            before.contains("window changed: no press is taken"),
            "SET-UP: {what}"
        );
        let settled = before.rfind("window knows its cells again")
            > before.rfind("window changed: no press is taken");
        if settled {
            assert!(first.ends_with(", acked"), "{what}");
            // The first press there is.
            window.screen.send(&PixelWindow::press_at(1500, 700));
            window.wait("the press never came", |w| {
                w.traced().contains("window takes mouse Up(Left)")
            });
            assert_eq!(Taken::each(&window.traced()), [Taken::Settled], "{what}");
        } else {
            let waited = before.lines().find_map(|line| {
                let (_, waited) = line.split_once("waits no longer, unsettled: ")?;
                waited.strip_suffix(" ms")?.parse::<u64>().ok()
            });
            assert!(
                waited.is_some_and(|waited| waited >= 450),
                "drawn before it was settled: {what}"
            );
            eprintln!("{mode:?}, held {held}: drawn unsettled at {waited:?} ms");
        }
        window.screen.close();
        let _ = window.screen.wait_end();
        settled
    };
    let all_settle = |modes: &[&str], held: bool| {
        let dir = project();
        let root = dir.path().canonicalize().unwrap();
        // Short, since a socket's path has to fit in about a hundred bytes.
        let cache = tempfile::tempdir_in("/tmp").unwrap();
        let home = tempfile::tempdir().unwrap();
        let env = [
            ("HOME", home.path()),
            ("XDG_CACHE_HOME", cache.path()),
            ("CELLIX_SERVER", Path::new("")),
        ];
        let _stop = StopServer::new(&root, &env);
        let folders = (root.as_path(), home.path(), cache.path());
        modes.iter().all(|mode| settles(folders, mode, held))
    };
    let limited = (0..5).any(|_| !all_settle(&["local"], true));
    assert!(limited, "held still, it was never drawn at its limit");
    for modes in [&["local"][..], &["", ""]] {
        let settled = (0..5).any(|_| all_settle(modes, false));
        assert!(settled, "{modes:?}: never settled in time");
    }
}

/// It waits for 450 ms from the first change at the most: in a terminal that never answers, and
/// where the window goes on changing. What it draws then refuses a press till all is settled.
#[test]
#[cfg(unix)]
fn the_first_frame_waits_no_longer_than_its_limit() {
    for changes in [false, true] {
        let (dir, home) = (project(), tempfile::tempdir().unwrap());
        let cache = tempfile::tempdir().unwrap();
        let folders = (dir.path(), home.path(), cache.path());
        let mut window = PixelWindow::start_changing(folders, "local", false);
        if changes {
            window.wait("never saw it change", |w| {
                w.traced().contains("window changed: no press is taken")
            });
            // Till a while after its frame.
            let mut after = 0;
            for n in 0..200 {
                window.window_has_cells_of((21 + n % 2, 40));
                after += u32::from(window.traced().contains("window presented frame"));
                if after == 4 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        let (before, first) = window.first_frame();
        let what = format!("changes {changes}: {first}\n{before}");
        let from = window.said_at(0, "window changed: no press is taken");
        let drawn = window.said_at(0, "window draws its first frame");
        // It draws when the limit is there, or as soon as no question can come within it.
        let least = if changes { 0.2 } else { 0.4 };
        assert!(drawn - from >= least, "after {}: {what}", drawn - from);
        assert!(drawn - from < 0.6, "after {}: {what}", drawn - from);
        if changes {
            assert!(
                !before.contains("window knows its cells again"),
                "SET-UP: it settled between the changes: {what}"
            );
            window.screen.send(&PixelWindow::press_at(1500, 700));
            window.wait("the press never came", |w| {
                w.traced().contains("window takes mouse Up(Left)")
            });
            let each = Taken::each(&window.traced());
            assert!(!each.contains(&Taken::Guarded), "{each:?}: {what}");
        }
        window.taken_since(0, Instant::now());
        window.screen.close();
        let _ = window.screen.wait_end();
    }
}

/// What the window did with a press, by its trace from just before it changed.
#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Taken {
    Dropped,
    /// Let through before it had seen the change.
    Before,
    /// Let through from then till a frame drawn since its cells were settled was acknowledged: a
    /// fault, whatever came of it.
    Guarded,
    /// Let through after that.
    Settled,
}

#[cfg(unix)]
impl Taken {
    /// Each press in turn. A frame whose acknowledgement waited for input proves nothing by its
    /// line, so a press after one counts as `Guarded`.
    fn each(trace: &str) -> Vec<Self> {
        let (mut now, mut known, mut each) = (Self::Before, false, Vec::new());
        // A server writes in the same file, between the window's lines.
        for line in trace.lines().filter(|line| line.contains(" window ")) {
            if line.contains("window changed: no press is taken") {
                (now, known) = (Self::Guarded, false);
            } else if line.contains("window knows its cells again") {
                known = true;
            } else if known && line.contains("window presented frame") && line.ends_with(", acked")
            {
                now = Self::Settled;
            } else if line.contains("window takes mouse Down(Left)") {
                each.push(now);
            } else if line.contains("window drops a press: moved") {
                *each.last_mut().expect("a press to drop") = Self::Dropped;
            }
        }
        each
    }
}

/// What a case's two presses come to.
#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    /// Both were dropped, as they're to be.
    Refused,
    /// One was let through where that's right, and has to have been answered with a no: the case
    /// is to be done again.
    Again,
    Wrong,
}

/// By the trace alone, whether or not anything was answered: what the window lets through inside
/// the guard is a fault though a server refuses it after. Only a signal can come after a press
/// without the window's numbers having told of the change first.
#[cfg(unix)]
fn verdict(how: Resized, trace: &str) -> Verdict {
    let each = Taken::each(trace);
    let wrong = |taken: &Taken| match taken {
        Taken::Guarded => true,
        Taken::Before => how != Resized::Signal,
        Taken::Dropped | Taken::Settled => false,
    };
    if each.len() != 2 || each.iter().any(wrong) {
        Verdict::Wrong
    } else if each == [Taken::Dropped; 2] {
        Verdict::Refused
    } else {
        Verdict::Again
    }
}

/// The same of one press, sent once the trace's first change was seen. Dropped before the last
/// change ahead of it was settled, it's refused as it's to be. Dropped after that, or let through
/// once a frame since was acknowledged, it came late: again. Any other let through is a fault,
/// never a late one (codex-review on 41543bfda).
#[cfg(unix)]
fn verdict_on_one(trace: &str) -> Verdict {
    match Taken::each(trace)[..] {
        [Taken::Dropped] => {
            let ahead = trace.split("window takes mouse Down(Left)").next();
            let last = ahead.and_then(|ahead| ahead.rsplit("window changed: no press").next());
            if last.is_some_and(|since| since.contains("window knows its cells again")) {
                Verdict::Again
            } else {
                Verdict::Refused
            }
        }
        [Taken::Settled] => Verdict::Again,
        _ => Verdict::Wrong,
    }
}

/// What became of a press sent with its cell's new size behind it. The loop stops reading after
/// 4 ms to draw, so on a busy machine a read ends between the two.
#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Attempt {
    /// The size was read, then the press was taken and dropped: the guard on that size.
    Refused,
    /// The press was taken before its size was read, which says nothing of that guard: the case
    /// is to be made again. Let through, it has to have done what it was aimed at, on the cells
    /// still shown; dropped, nothing.
    Split { dropped: bool },
    /// Let through after its size or inside the guard of another change, or not one press and one
    /// size: the trace doesn't say how large a size is, so with two there's no telling which.
    Wrong,
}

#[cfg(unix)]
impl Attempt {
    /// By what the trace has since it was `fence` long, and the guard's state from all of it.
    fn of(trace: &str, fence: usize) -> Self {
        let (earlier, sent) = trace.split_at(fence);
        let before = Taken::each(earlier).len();
        let mut sizes = sent.match_indices("window read CellSize");
        let mut presses = sent.match_indices("window takes mouse Down(Left)");
        let (Some((size, _)), None) = (sizes.next(), sizes.next()) else {
            return Self::Wrong;
        };
        let (Some((press, _)), None) = (presses.next(), presses.next()) else {
            return Self::Wrong;
        };
        match (press < size, Taken::each(trace)[before]) {
            (false, Taken::Dropped) => Self::Refused,
            (true, Taken::Dropped) => Self::Split { dropped: true },
            (true, Taken::Before | Taken::Settled) => Self::Split { dropped: false },
            _ => Self::Wrong,
        }
    }
}

/// Only a size, its press and the drop prove the guard, and only a press before its own size is
/// made again (codex-review on a660084c4).
#[test]
#[cfg(unix)]
fn a_press_and_its_size_are_judged_by_their_order() {
    let (changed, known, shown) = (
        "1 1 window changed: no press is taken\n",
        "1 1 window knows its cells again\n",
        "1 1 window presented frame 3 at 160x32, acked\n",
    );
    let (size, down, drop) = (
        "1 1 window read CellSize\n",
        "1 1 window takes mouse Down(Left)\n",
        "1 1 window drops a press: moved\n",
    );
    let of = |earlier: &[&str], sent: &[&str]| {
        let earlier = earlier.concat();
        Attempt::of(&(earlier.clone() + &sent.concat()), earlier.len())
    };
    let (through, dropped) = (
        Attempt::Split { dropped: false },
        Attempt::Split { dropped: true },
    );
    let settled = [changed, known, shown];
    for earlier in [&[][..], &settled, &[size, down, drop], &[down, size]] {
        assert_eq!(of(earlier, &[size, down, drop]), Attempt::Refused);
        assert_eq!(of(earlier, &[down, size]), through);
        assert_eq!(of(earlier, &[down, drop, size]), dropped);
        // Let through once its size was read.
        assert_eq!(of(earlier, &[size, down]), Attempt::Wrong);
        // Two sizes, two presses, or none of either.
        assert_eq!(of(earlier, &[size, down, size]), Attempt::Wrong);
        assert_eq!(of(earlier, &[size, size, down, drop]), Attempt::Wrong);
        assert_eq!(of(earlier, &[down, size, down, drop]), Attempt::Wrong);
        assert_eq!(of(earlier, &[size]), Attempt::Wrong);
        assert_eq!(of(earlier, &[down, drop]), Attempt::Wrong);
    }
    // Let through inside the guard of a change, from before it was sent or since.
    assert_eq!(of(&[changed], &[down, size]), Attempt::Wrong);
    assert_eq!(of(&[changed, known], &[down, size]), Attempt::Wrong);
    assert_eq!(of(&[], &[changed, down, size]), Attempt::Wrong);
}

/// Whether the person said no, which a timeout, with the same code, or a failure isn't.
#[cfg(unix)]
fn denied(out: &std::process::Output) -> bool {
    out.status.code() == Some(5)
        && String::from_utf8_lossy(&out.stderr).contains("the person said no to starting")
}

/// Each of a case's presses counts, answered or not: one let through inside the guard is a fault,
/// and one before a signal was heard or after the settled frame isn't, by the trace's words.
#[test]
#[cfg(unix)]
fn a_press_let_through_is_placed_by_the_trace() {
    let (changed, known) = (
        "1 1 window changed: no press is taken\n",
        "1 1 window knows its cells again\n",
    );
    let (down, drop) = (
        "1 1 window takes mouse Down(Left)\n",
        "1 1 window drops a press: moved\n",
    );
    let acked = "1 1 window presented frame 4 at 160x44, acked\n";
    let waits = "1 1 window presented frame 4 at 160x44, acked after the keys waiting\n";
    let server = "1 2 server sent a frame\n";
    use Verdict::{Again, Refused, Wrong};
    for (trace, told, signal) in [
        (vec![changed, down, drop, down, drop], Refused, Refused),
        (
            vec![changed, down, server, drop, down, drop],
            Refused,
            Refused,
        ),
        // The second is let through, though the first was dropped and nothing may answer.
        (vec![changed, down, drop, down], Wrong, Wrong),
        // And though the first was fair, and said no.
        (vec![down, changed, down], Wrong, Wrong),
        (vec![down, changed, down, drop], Wrong, Again),
        (vec![down, down, changed], Wrong, Again),
        (vec![changed, down, down], Wrong, Wrong),
        (vec![changed, acked, down, down, drop], Wrong, Wrong),
        (vec![changed, known, down, down, drop], Wrong, Wrong),
        (vec![changed, known, waits, down, down], Wrong, Wrong),
        (vec![changed, known, acked, down, down], Again, Again),
        (vec![changed, down, drop, known, acked, down], Again, Again),
        (
            vec![changed, known, acked, changed, down, down],
            Wrong,
            Wrong,
        ),
        // One of them isn't there yet.
        (vec![changed, down, drop], Wrong, Wrong),
    ] {
        let text = trace.concat();
        assert_eq!(verdict(Resized::Told, &text), told, "{trace:?}");
        assert_eq!(verdict(Resized::Signal, &text), signal, "{trace:?}");
    }
    // One press, sent once a change was seen.
    for (trace, one) in [
        (vec![changed, down, drop], Refused),
        (vec![changed, known, changed, down, drop], Refused),
        (vec![changed, down], Wrong),
        // Changed again since it was settled: by the numbers, then by the signal's own word.
        (vec![changed, known, changed, down], Wrong),
        (vec![changed, known, acked, changed, down], Wrong),
        // Its size known isn't enough, nor a frame that waited for what was read after it.
        (vec![changed, known, down], Wrong),
        (vec![changed, known, waits, down], Wrong),
        // Late, whether it was dropped or rightly let through.
        (vec![changed, known, down, drop], Again),
        (vec![changed, known, waits, down, drop], Again),
        (vec![changed, known, acked, down], Again),
        (vec![changed], Wrong),
    ] {
        assert_eq!(verdict_on_one(&trace.concat()), one, "{trace:?}");
    }
}

/// A press that comes as the window changes answers nothing till it's known how big its cells
/// are, and a frame has been painted since: they may have changed already, and Deny, where the
/// terminal then shows it, was Always Allow Here by the size Cellix still had. It's said, and
/// Deny denies once that's settled, whatever the terminal says or doesn't (#316, codex-review on
/// the 200 ms before the terminal is asked).
#[test]
#[cfg(unix)]
fn a_press_as_the_window_changes_allows_nothing() {
    let case = |mode: &str, how: Resized, wrong: &mut Vec<String>| -> Option<()> {
        let case = format!("server {mode:?}, {how:?}");
        let dir = project();
        let root = dir.path().canonicalize().unwrap();
        // Short, since a socket's path has to fit in about a hundred bytes.
        let cache = tempfile::tempdir_in("/tmp").unwrap();
        let home = tempfile::tempdir().unwrap();
        let env = [
            ("HOME", home.path()),
            ("XDG_CACHE_HOME", cache.path()),
            ("CELLIX_SERVER", Path::new(mode)),
        ];
        let _stop = StopServer::new(&root, &env);
        let mut window = PixelWindow::start(&root, home.path(), mode, cache.path());
        window.wait("no page", |w| w.says("hello from a file"));
        let answered = ask_to_start(&root, home.path(), cache.path());
        window.wait("no card", |w| {
            w.beside("Deny", "Always Allow Here").is_some()
        });
        if how == Resized::NoPixels {
            // It says some first, so that they can go.
            window.window_has_cells_of(window.cell);
            std::thread::sleep(READ * 3);
        }
        std::thread::sleep(READ * 3);
        let (deny, always, y) = window.beside("Deny", "Always Allow Here").unwrap();
        let old = window.cell.0;
        let changes = matches!(how, Resized::Told | Resized::Silent);
        // On Deny as the terminal shows it from now, where its cells have changed.
        let pressed = if changes {
            let times = |wide| f32::from(wide) / f32::from(old);
            let (from, to) = (("Deny", deny), ("Always Allow Here", always));
            let (along, wide) = PixelWindow::lands(from, to, times);
            let across = ((deny + along) * f32::from(wide)) as usize;
            Pressed::new(from, Some(to), (wide, old), (across, y))
        } else {
            let across = (deny * f32::from(old)) as usize;
            Pressed::new(("Deny", deny), None, (old, old), (across, y))
        };
        let high = window.cell.1;
        window.answers_cells_of(match how {
            Resized::Told => Some(pressed.made),
            Resized::Same | Resized::Signal => Some(old),
            Resized::Silent | Resized::NoPixels => None,
        });
        let before = window.traced().len();
        match how {
            Resized::Told | Resized::Silent => window.window_has_cells_of((pressed.made, high)),
            Resized::Same => {
                window.window_has_cells_of((old + 1, high));
                window.window_has_cells_of((old, high));
            }
            Resized::NoPixels => window.window_has_cells_of((0, 0)),
            Resized::Signal => {
                let pid = window.screen.child.process_id().unwrap() as i32;
                // SAFETY: a signal to the Cellix this test started.
                assert_eq!(unsafe { libc::kill(pid, libc::SIGWINCH) }, 0);
            }
        }
        // Twice: it's said once.
        let press = PixelWindow::press_at(pressed.pixel.0, y);
        window.screen.send(&[press.clone(), press].concat());
        eprintln!("{case}: {}", pressed.words);
        // Both, to their releases, before anything is judged or pressed again.
        let ups = |trace: &str| trace.matches("window takes mouse Up(Left)").count();
        window.wait("the presses never came", |w| {
            ups(&w.traced()[before..]) >= 2
        });
        let trace = window.traced()[before..].to_owned();
        let verdict = verdict(how, &trace);
        let within = if verdict == Verdict::Again {
            WAIT
        } else {
            Duration::from_millis(500)
        };
        let answer = answered.recv_timeout(within).ok();
        let right = match (verdict, &answer) {
            (Verdict::Refused, None) => true,
            (Verdict::Again, Some(out)) if denied(out) => {
                eprintln!("{case}: again, {:?}", Taken::each(&trace));
                return None;
            }
            _ => false,
        };
        if !right {
            wrong.push(format!(
                "{case}: {}: {verdict:?}, {:?}, answered {answer:?}\n{trace}",
                pressed.words,
                Taken::each(&trace)
            ));
            return Some(());
        }
        if !window.says_soon("It moved as you pressed") {
            wrong.push(format!("{case}: never said\n{trace}"));
        }
        // Then it answers again, by itself.
        window.cell.0 = pressed.made;
        let deadline = Instant::now() + WAIT;
        let out = loop {
            let (x, _, y) = window.beside("Deny", "Always Allow Here").expect("a card");
            window.screen.send(&window.press(x, y));
            match answered.recv_timeout(Duration::from_secs(1)) {
                Ok(out) => break out,
                Err(_) => assert!(
                    Instant::now() < deadline,
                    "{case}: takes no press again:\n{}",
                    trace_end(&window.text.with_file_name("trace.txt"))
                ),
            }
        };
        assert!(denied(&out), "{case}: {out:?}");
        Some(())
    };
    let ways = |mode: &str| {
        let mut wrong = Vec::new();
        for how in [
            Resized::Told,
            Resized::Silent,
            Resized::Same,
            Resized::NoPixels,
            Resized::Signal,
        ] {
            if (0..5).all(|_| case(mode, how, &mut wrong).is_none()) {
                wrong.push(format!("server {mode:?}, {how:?}: never refused"));
            }
        }
        wrong
    };
    let wrong = std::thread::scope(|scope| {
        let server = scope.spawn(|| ways(""));
        let mut wrong = ways("local");
        wrong.extend(server.join().unwrap());
        wrong
    });
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// How many questions for the cells' size a trace has that no change of the window caused: one at
/// the most, a second after the last, and with that one not answered by then. An answer is a
/// size and the attributes behind it, as the loop took them.
#[cfg(unix)]
fn asked_once_more(trace: &str) -> Result<usize, String> {
    let (mut since, mut open, mut size, mut more) = (None, 0_usize, false, 0);
    for line in trace.lines() {
        if line.contains("window changed: no press is taken") {
            since = None;
        } else if line.contains("window hears its cell: ") {
            size = true;
        } else if line.contains("window hears device attributes") {
            if std::mem::take(&mut size) {
                open = open.saturating_sub(1);
            }
        } else if line.contains("window asks its cell") {
            let at = line.split(' ').next().and_then(|at| at.parse::<f64>().ok());
            let at = at.ok_or_else(|| format!("no time in {line:?}"))?;
            if let Some(since) = since.replace(at) {
                if open == 0 {
                    return Err("asked again though it was answered".into());
                }
                // The second itself is held to by a clock, in `asked.rs`: a line is written later.
                if at - since < 0.99 {
                    return Err(format!("asked again after {:.3} s", at - since));
                }
                more += 1;
            }
            open += 1;
        }
    }
    if more > 1 {
        return Err(format!("asked {more} times more"));
    }
    Ok(more)
}

/// Codex-review's trace on ae30b8f64: a size asked again 1.1 s after a question that was answered
/// is refused, and one asked again where nothing had come isn't.
#[test]
#[cfg(unix)]
fn a_second_question_is_right_only_where_the_first_had_no_answer() {
    let trace = |said: &[(&str, &str)]| -> String {
        let lines = said.iter().map(|(at, what)| match *what {
            "changed" => format!("{at} 7 window changed: no press is taken\n"),
            "asks" => format!("{at} 7 window asks its cell\n"),
            "size" => format!("{at} 7 window hears its cell: 19x40\n"),
            _ => format!("{at} 7 window hears device attributes\n"),
        });
        lines.collect()
    };
    let (changed, asks) = (("10.0", "changed"), ("10.2", "asks"));
    let heard = [("10.3", "size"), ("10.3", "attributes")];
    let late = [("11.4", "size"), ("11.4", "attributes")];
    let again = ("11.3", "asks");
    for (said, right) in [
        (vec![changed, asks, heard[0], heard[1]], Some(0)),
        (
            vec![changed, asks, heard[0], heard[1], again, late[0], late[1]],
            None,
        ),
        (vec![changed, asks, again, late[0], late[1]], Some(1)),
        // Half an answer closes nothing, and neither does one before the change.
        (vec![changed, asks, heard[1], again], Some(1)),
        (vec![heard[0], heard[1], changed, asks, again], Some(1)),
        (vec![changed, asks, ("11.1", "asks")], None),
        (vec![changed, asks, again, ("12.5", "asks")], None),
        // Asked for another change.
        (
            vec![
                changed,
                asks,
                heard[0],
                heard[1],
                ("10.4", "changed"),
                ("10.6", "asks"),
            ],
            Some(0),
        ),
    ] {
        assert_eq!(asked_once_more(&trace(&said)).ok(), right, "{said:?}");
    }
}

/// A window that changed once is asked once how big its cells are, and settles, though each answer
/// comes after its time and the guess before it lays out another grid: 160 cells of 19 pixels are
/// 144 columns at Interface size 100%, and 145 by the 3200 pixels the window says. Each of those grids was taken
/// for a window that had changed again, for ever, and no press was taken (codex-review on
/// 3f6bc3482, 1). A window that does change between the guess and the answer is asked again.
#[test]
#[cfg(unix)]
fn a_guess_and_a_late_answer_settle_the_window_once() {
    let case = |mode: &str, again: bool| {
        let case = format!("server {mode:?}, again {again}");
        let dir = project();
        let cache = tempfile::tempdir_in("/tmp").unwrap();
        let home = tempfile::tempdir().unwrap();
        let env = [
            ("HOME", home.path()),
            ("XDG_CACHE_HOME", cache.path()),
            ("CELLIX_SERVER", Path::new(mode)),
        ];
        let _stop = StopServer::new(dir.path(), &env);
        // Said with its base, so it isn't taken for an older scale and converted.
        let settings = r#"{"interface_size":100,"interface_base":110}"#;
        let mut window =
            PixelWindow::start_set(dir.path(), home.path(), mode, cache.path(), settings);
        window.wait("no page", |w| w.says("hello from a file"));
        std::thread::sleep(READ * 3);
        let questions = PixelWindow::cells_asked;
        let (first, before) = (questions(&window), window.traced().len());
        let count = |w: &PixelWindow, words: &str| w.traced()[before..].matches(words).count();
        let shown_wide = |trace: &str, wide: u16| {
            let shown = trace.lines().filter_map(presented);
            shown.filter(|(columns, _)| *columns == wide).count()
        };
        let guesses = |w: &PixelWindow| shown_wide(&w.traced()[before..], 145);
        // A press and what became of it.
        let press_after = |w: &mut PixelWindow, read: &str| {
            let ups = count(w, "window takes mouse Up(Left)");
            let press = PixelWindow::press_at(1500, 700);
            w.screen.send(&[read.as_bytes().to_vec(), press].concat());
            w.wait("a press never came", |w| {
                count(w, "window takes mouse Up(Left)") > ups
            });
            *Taken::each(&w.traced()[before..]).last().unwrap()
        };
        let press = |w: &mut PixelWindow| press_after(w, "");
        window.answers_cells_of(None);
        window.window_has_cells_of((20, 40));
        assert_eq!(press(&mut window), Taken::Dropped, "{case}: as it changed");
        let started = Instant::now();
        let (mut answered, mut changed, mut refused) = (0, false, 0);
        // Each question it's to ask is answered, however slow the frames between are.
        let (times, wide) = if again { (2, 153) } else { (1, 144) };
        while started.elapsed() < Duration::from_secs(5)
            || (answered < times && started.elapsed() < WAIT)
        {
            if questions(&window) - first == answered {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            answered += 1;
            // Its time runs out, and the loop goes round with the guess, before the answer.
            let guessed = guesses(&window);
            std::thread::sleep(Duration::from_millis(310));
            window.screen.send(b"\x1b[<35;1;1M");
            let limit = Instant::now() + Duration::from_secs(1);
            while !changed && guesses(&window) == guessed && Instant::now() < limit {
                std::thread::sleep(Duration::from_millis(5));
            }
            if again && !changed {
                changed = true;
                // The window's own, before the first answer: that one is of the size before.
                window.window_is((170, PixelWindow::CELLS.1), (20, 40));
                assert_eq!(press(&mut window), Taken::Dropped, "{case}: changed again");
                // In one read with that answer: it doesn't settle the window as it is now.
                let answer = format!("{}\x1b[?62c", window.says_wide(19));
                let late = press_after(&mut window, &answer);
                assert_eq!(
                    late,
                    Taken::Dropped,
                    "{case}: by an answer of the size before"
                );
                refused += 1;
                continue;
            }
            std::thread::sleep(Duration::from_millis(80));
            let answer = format!("{}\x1b[?62c", window.says_wide(19));
            window.screen.send(answer.as_bytes());
            // Before it can be asked again, 200 ms from a change.
            std::thread::sleep(Duration::from_millis(50));
            refused += usize::from(press(&mut window) == Taken::Dropped);
        }
        let asked = questions(&window) - first;
        let asked_for = started.elapsed();
        // The frame by the last answer may still be drawing.
        let limit = Instant::now() + WAIT;
        let last = |w: &PixelWindow| w.traced()[before..].lines().rev().find_map(presented);
        while last(&window).is_none_or(|(columns, _)| columns != wide) && Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(READ);
        let trace = window.traced()[before..].to_owned();
        let shown = trace.lines().rev().find_map(presented);
        let counts = format!(
            "{case}: {asked} questions in {:.1} s, {refused} of {answered} presses after an answer refused, \
             {} notices of a change, last {} columns",
            asked_for.as_secs_f32(),
            trace.matches("window changed: no press is taken").count(),
            shown.map_or(0, |(wide, _)| wide)
        );
        eprintln!("{counts}");
        assert!(
            shown_wide(&trace, 145) > 0,
            "the guess never showed: {counts}"
        );
        // An answer more than a second after its question, as where the guess took that long to
        // draw, was given up: the size is asked once more then, once in a window.
        let once_more =
            asked_once_more(&trace).unwrap_or_else(|why| panic!("{why}: {counts}\n{trace}"));
        let times = times + once_more;
        assert_eq!(asked, times, "{counts}\n{trace}");
        assert_eq!(
            shown.map(|(columns, _)| columns),
            Some(wide),
            "{counts}\n{trace}"
        );
        assert_ne!(press(&mut window), Taken::Dropped, "{counts}\n{trace}");
        assert_eq!(questions(&window) - first, times, "{counts}\n{trace}");
    };
    std::thread::scope(|scope| {
        for mode in ["local", ""] {
            for again in [false, true] {
                scope.spawn(move || case(mode, again));
            }
        }
    });
}

/// The wheel goes on as the window changes, though a press in the same read is refused.
#[test]
#[cfg(unix)]
fn the_wheel_goes_on_as_the_window_changes() {
    for mode in ["local", ""] {
        let dir = project();
        let long: String = (1..200).map(|n| format!("line {n}.\n")).collect();
        std::fs::write(dir.path().join("hello.txt"), long).unwrap();
        let cache = tempfile::tempdir_in("/tmp").unwrap();
        let home = tempfile::tempdir().unwrap();
        let env = [
            ("HOME", home.path()),
            ("XDG_CACHE_HOME", cache.path()),
            ("CELLIX_SERVER", Path::new(mode)),
        ];
        let _stop = StopServer::new(dir.path(), &env);
        let mut window = PixelWindow::start(dir.path(), home.path(), mode, cache.path());
        window.wait("no page", |w| w.says("line 1."));
        std::thread::sleep(READ);
        window.answers_cells_of(Some(20));
        window.window_has_cells_of((20, 40));
        let wheel = "\x1b[<65;1500;800M".repeat(8);
        let press = String::from_utf8(PixelWindow::press_at(1500, 800)).unwrap();
        window.screen.send(format!("{wheel}{press}").as_bytes());
        window.wait("the press was taken", |w| {
            w.traced().contains("window drops a press: moved")
        });
        window.wait("never scrolled", |w| !w.says("line 1."));
    }
}

/// A file dragged from the Explorer over an agent, and let go of once the window has changed: it
/// goes to no agent. Let go of at once, when its cells are of another size, it's on the agent by
/// the size Cellix still had (codex-review on the release of a drag in the doubt after a resize).
/// Where its columns changed instead, 160 to 260 with the side pane at the left, the pane has
/// widened over where the file was picked up, and it's let go of on the agent as painted since.
#[test]
#[cfg(unix)]
fn a_file_let_go_of_as_the_window_changes_goes_to_no_agent() {
    let case = |mode: &str, columns: bool| {
        let case = format!("server {mode:?}, columns {columns}");
        let dir = project();
        let root = dir.path().canonicalize().unwrap();
        let cache = tempfile::tempdir_in("/tmp").unwrap();
        let home = tempfile::tempdir().unwrap();
        let env = [
            ("HOME", home.path()),
            ("XDG_CACHE_HOME", cache.path()),
            ("CELLIX_SERVER", Path::new(mode)),
        ];
        let _stop = StopServer::new(&root, &env);
        let side = if columns {
            r#"{"interface_size":100,"side_pane":"left"}"#
        } else {
            r#"{"interface_size":100}"#
        };
        let mut window = PixelWindow::start_set(&root, home.path(), mode, cache.path(), side);
        window.wait("no page", |w| w.says("hello from a file"));
        let answered = ask_to_start(&root, home.path(), cache.path());
        window.wait("no card", |w| w.beside("Allow", "Deny").is_some());
        std::thread::sleep(READ * 3);
        let (allow, _, y) = window.beside("Allow", "Deny").unwrap();
        window.screen.send(&window.press(allow, y));
        let out = answered.recv_timeout(WAIT).expect("allowed");
        assert!(out.status.success(), "{case}: {out:?}");
        // The pane doesn't open for it by itself: by its icon, then by the agent's tab.
        window.wait("no icon", |w| !w.places("◫").is_empty());
        let (icon, y) = window.places("◫")[0];
        window.screen.send(&window.press(icon + 0.5, y));
        // A window drawn from the workspace's state opens it on the agent itself.
        window.wait("no pane", |w| {
            w.says("HOW IT WORKS") || w.says("fake agent up")
        });
        std::thread::sleep(READ);
        let topmost = |places: Vec<(f32, usize)>| places.into_iter().min_by_key(|(_, y)| *y);
        let (tab, y) = topmost(window.places("helper")).expect("the agent's tab");
        window.screen.send(&window.press(tab + 1.0, y));
        window.wait("the agent isn't in front", |w| w.says("fake agent up"));
        std::thread::sleep(READ);
        let wide = f32::from(window.cell.0);
        let at = |(x, y): (f32, usize)| ((x * wide) as usize + 1, y + 1);
        let leftmost = |places: Vec<(f32, usize)>| {
            (places.into_iter())
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .unwrap()
        };
        let file = leftmost(window.places("other.txt"));
        let agent = leftmost(window.places("fake agent up"));
        let ((x, y), (to, down)) = (at((file.0 + 1.0, file.1)), at((agent.0 + 2.0, agent.1)));
        let near = x + 40;
        window
            .screen
            .send(format!("\x1b[<0;{x};{y}M\x1b[<32;{near};{y}M\x1b[<32;{to};{down}M").as_bytes());
        window.wait("nothing dragged", |w| w.says("Drop to give other.txt"));
        let said = |w: &PixelWindow| w.says("The window changed size: drag it again");
        let (to, down) = if columns {
            window.answers_cells_of(Some(window.cell.0));
            window.window_is((260, PixelWindow::CELLS.1), window.cell);
            window.wait("the drag wasn't let go of", said);
            window.wait("no frame of the new size", |w| {
                w.traced().contains("at 260x") && w.says("fake agent up")
            });
            std::thread::sleep(READ * 2);
            let agent = leftmost(window.places("fake agent up"));
            at((agent.0 + 2.0, agent.1))
        } else {
            window.answers_cells_of(Some(20));
            window.window_has_cells_of((20, 40));
            (to, down)
        };
        let ups = |w: &PixelWindow| w.traced().matches("window read mouse Up(Left)").count();
        let before = ups(&window);
        let up = format!("\x1b[<0;{to};{down}m");
        window.screen.send(up.as_bytes());
        // It's said before the release is taken, so that has to have come too.
        window.wait("the release never came", |w| ups(w) > before);
        window.wait("the drag wasn't let go of", |w| {
            said(w) || w.says("Sent other.txt")
        });
        std::thread::sleep(READ * 2);
        assert!(!window.says("Sent other.txt"), "{case}");
        assert!(!window.says("@other.txt"), "{case}");
        if columns {
            // The agent does stand where the file was picked up: another drag there is offered.
            assert!(!window.says("Drop to give other.txt"), "{case}");
            let (from, row) = at(leftmost(window.places("other.txt")));
            let (from, near) = (from + 19, from + 60);
            let drag = format!("\x1b[<0;{from};{row}M\x1b[<32;{near};{row}M\x1b[<32;{x};{y}M");
            window.screen.send(drag.as_bytes());
            window.wait("no agent where the file was picked up", |w| {
                w.says("Drop to give other.txt")
            });
        }
    };
    std::thread::scope(|scope| {
        for mode in ["local", ""] {
            for columns in [false, true] {
                scope.spawn(move || case(mode, columns));
            }
        }
    });
}

/// The same for a change an agent waits on: a press on Reject accepts nothing (#316).
#[test]
#[cfg(unix)]
fn a_press_on_reject_accepts_nothing_as_the_cell_size_changes() {
    use tungstenite::Message;
    as_the_cell_changes(|mode, how, steady, wrong| {
        let case = format!("server {mode:?}, {how:?}");
        let dir = project();
        let cache = tempfile::tempdir_in("/tmp").unwrap();
        let home = tempfile::tempdir().unwrap();
        let env = [
            ("HOME", home.path()),
            ("XDG_CACHE_HOME", cache.path()),
            ("CELLIX_SERVER", Path::new(mode)),
        ];
        let _stop = StopServer::new(dir.path(), &env);
        let mut window = PixelWindow::start(dir.path(), home.path(), mode, cache.path());
        window.wait("no page", |w| w.says("hello from a file"));
        let mut agent = ide_of(home.path());
        let path = dir.path().join("hello.txt");
        let call = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "openDiff", "arguments": {
                "old_file_path": path, "new_file_path": path,
                "new_file_contents": "a line of the agent's\n", "tab_name": "a"}}});
        agent.send(Message::text(call.to_string())).unwrap();
        let (send, answered) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            while let Ok(Message::Text(text)) = agent.read() {
                let said: serde_json::Value = serde_json::from_str(&text).unwrap();
                if said["id"].as_u64() == Some(1) {
                    let _ = send.send(text.to_string());
                }
            }
        });
        window.wait("no change", |w| w.beside("Reject", "Accept").is_some());
        std::thread::sleep(READ * 3);
        let pressed = window.press_as_the_cell_changes("Reject", "Accept", how, steady)?;
        if steady.is_none() {
            let wrongly = window.refused_wrongly(mode);
            let answer = answered.recv_timeout(Duration::from_secs(2));
            if how == Change::Said {
                let (attempt, trace) = window.attempt();
                let asked = window.says("Why reject it?");
                let aimed = match attempt {
                    Attempt::Refused => false,
                    Attempt::Split { dropped } => answer.is_err() && asked != dropped,
                    Attempt::Wrong => {
                        wrong.push(format!("{case}: {answer:?}, asked why {asked}:\n{trace}"));
                        return Some(pressed);
                    }
                };
                if aimed {
                    return None;
                }
            }
            if let Ok(out) = answer {
                wrong.push(format!("{case}: {}: answered {out}", pressed.words));
                return Some(pressed);
            }
            if window.says("Why reject it?") {
                wrong.push(format!("{case}: asked why"));
                return Some(pressed);
            }
            if how == Change::Back && window.gave_up() {
                return None;
            }
            wrong.extend(wrongly.iter().map(|what| format!("{case}: {what}")));
            let (x, _, y) = window.beside("Reject", "Accept").expect("the change");
            window.screen.send(&window.press(x, y));
        }
        window.wait("never asked why", |w| w.says("Why reject it?"));
        window.screen.send(b"\r");
        let out = answered.recv_timeout(WAIT).expect("rejected");
        assert!(out.contains("DIFF_REJECTED"), "{case}: {out}");
        Some(pressed)
    });
}

/// The bar is drawn by the workspace's server, from its own machine's totals; a press on its
/// sign asks the window for the Machine tab (#381).
#[test]
#[cfg(unix)]
#[cfg_attr(
    not(debug_assertions),
    ignore = "the made-up machine is a debug build's"
)]
fn pty_a_servers_bar_says_memory_is_short_and_a_press_opens_machine() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("notes.txt"), "notes\n").unwrap();
    let env = [
        ("CELLIX_SERVER", Path::new("process")),
        ("CELLIX_SCENE_MACHINE", Path::new("short")),
    ];
    let mut screen = Screen::start_with(dir.path(), &["notes.txt"], &env);
    screen.wait_for("Memory short");
    // `process` only picks the default, and a window that couldn't reach a server holds the
    // workspace itself and says the same, with a broker listed for the folder: the one asked for
    // here holds the workspace, so it can say what runs in it, and shows it to one window.
    let folder = dunce::canonicalize(dir.path()).unwrap();
    let server = || -> serde_json::Value {
        let listed = std::process::Command::new(env!("CARGO_BIN_EXE_cellix"))
            .args(["server", "ls", "--json"])
            .current_dir(dir.path())
            .env("HOME", format!("{}/home", test_cache(dir.path())))
            .env("XDG_CACHE_HOME", test_cache(dir.path()))
            .output()
            .unwrap();
        let servers: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
        let ours = (servers.as_array().into_iter().flatten()).find(|server| {
            server["folder"].as_str().map(Path::new) == Some(folder.as_path())
                && server["windows"].as_u64() == Some(1)
                && server["running_known"].as_bool() == Some(true)
        });
        ours.cloned().unwrap_or_default()
    };
    let window = screen.child.process_id().unwrap();
    assert_ne!(answered_pid(&server), u64::from(window));
    click_on(&mut screen, "Memory short");
    screen.wait_for("Memory is running short");
}

/// The real program is told to end while a stop waits to be sent, and is slow on its way out: the
/// stop is taken back before that, so none goes from a window that's leaving (codex-review on
/// 3f73e3d31, 1). The machine and what would send are made up, so no signal is sent at all.
#[test]
#[cfg(unix)]
#[cfg_attr(
    not(debug_assertions),
    ignore = "the made-up machine is a debug build's"
)]
fn pty_a_window_on_its_way_out_sends_no_stop() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("notes.txt"), "notes\n").unwrap();
    let said = tempfile::tempdir().unwrap();
    let env = [
        ("CELLIX_SERVER", Path::new("local")),
        ("CELLIX_SCENE_MACHINE", Path::new("short")),
        ("CELLIX_STOP_STAND_IN", said.path()),
        ("CELLIX_LEAVE_DELAY_FOR_TEST", Path::new("1500")),
    ];
    let mut screen = Screen::start_with(dir.path(), &["notes.txt"], &env);
    click_on(&mut screen, "Memory short");
    screen.wait_for("Memory is running short");
    // Harbor, Claude 1 and its cargo test.
    for _ in 0..3 {
        screen.send(b"\x1b[B");
    }
    screen.send(b"\r");
    screen.wait_for("Stop cargo test in harbor?");
    let there = |name: &str, most: Duration| {
        let deadline = Instant::now() + most;
        while !said.path().join(name).exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        said.path().join(name).exists()
    };
    // To Stop, which takes no key till the question has stood a while.
    screen.send(b"\x1b[C");
    let deadline = Instant::now() + WAIT;
    while !there("begun", Duration::from_millis(500)) {
        assert!(Instant::now() < deadline, "no stop was begun");
        screen.send(b"\r");
    }
    screen.signal(libc::SIGTERM);
    assert!(there("leaving", WAIT), "the loop never ended");
    std::fs::write(said.path().join("go"), "").unwrap();
    assert!(there("came", WAIT), "the stop never said what came of it");
    screen.wait_exit();
    let came = std::fs::read_to_string(said.path().join("came")).unwrap();
    assert_eq!(came, "taken back");
}
