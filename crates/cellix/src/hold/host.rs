//! The host, on Unix: each program runs under a small process of its own, which owns the PTY
//! and a Unix socket and remembers recent output.

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};

use super::{Job, Stopped};
use crate::clock::Clock;
use crate::outbox::Outbox;
use crate::prof::PtyTrace;

/// How much output is kept for the next Cellix to show.
const KEPT: usize = 4 * 1024 * 1024;
/// How often the host looks at whether a shell is back at its prompt.
const LOOK: Duration = Duration::from_millis(500);
/// A viewer this far behind holds the program until it catches up, as a terminal holds a
/// program printing faster than it shows: what the program prints isn't let pile up.
const BEHIND: usize = 4 * 1024 * 1024;
/// A viewer that reads nothing of that for this long has stopped, as a laptop asleep with
/// Cellix open, and is let go, so the program and the other viewers carry on.
const STALLED: Duration = Duration::from_secs(2);
/// How long a host that's ending waits for its viewers to have what they were last sent.
const LAST_WORDS: Duration = Duration::from_secs(2);

const OUTPUT: u8 = b'o';
const EXITED: u8 = b'x';
/// Sent only after the listener has accepted all output up to EXITED.
/// A liveness probe never reads it, and a watcher doesn't count.
const SEEN: u8 = b'a';
const AT_PROMPT: u8 = b'p';
/// The name of the program in front of the one held, as a shell's command: empty when the
/// held program is in front again. Sent when it changes; a Cellix from before ignores it.
const FOREGROUND: u8 = b'f';
const INPUT: u8 = b'i';
const RESIZE: u8 = b'r';
const KILL: u8 = b'k';
/// From a viewer that only watches, as a workspace's broker does: it never sets the program's
/// size, and its hearing the program end doesn't count as the person's having seen it.
const WATCH: u8 = b'w';
/// The program's size, to a viewer that watches, so what it reads lays out as the program's.
const SIZE: u8 = b's';
/// The private modes (DECSET) a viewer joining is told of again when the program set them
/// before what's kept begins: the alternate screens, how keys and the mouse are reported,
/// focus reporting, the wheel's arrows on the alternate screen, and bracketed paste. Without
/// them a viewer showed a program that took the mouse on the alternate screen, as Codex does,
/// on the main one with the mouse its own, and the wheel scrolled nothing.
const KEPT_MODES: [u16; 15] = [
    1, 47, 1047, 1049, 1000, 1002, 1003, 1004, 1005, 1006, 1007, 1015, 1016, 2004, 66,
];
/// The alternate screens, which go first, so what's kept lands on the screen it was shown on.
const ALTERNATE: [u16; 3] = [47, 1047, 1049];
/// The longest unfinished private mode sequence carried from one output to the next.
const LONGEST_MODES: usize = 64;

fn send_frame(stream: &mut impl Write, kind: u8, payload: &[u8]) -> io::Result<()> {
    let mut frame = Vec::with_capacity(payload.len() + 5);
    frame.push(kind);
    frame.extend((payload.len() as u32).to_be_bytes());
    frame.extend(payload);
    stream.write_all(&frame)
}

fn read_frame(stream: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
    let mut head = [0; 5];
    stream.read_exact(&mut head)?;
    let length = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
    let mut payload = vec![0; length];
    stream.read_exact(&mut payload)?;
    Ok((head[0], payload))
}

fn pty_size(size: (u16, u16), pixels: (u16, u16)) -> PtySize {
    PtySize {
        rows: size.1,
        cols: size.0,
        pixel_width: pixels.0,
        pixel_height: pixels.1,
    }
}

fn ensure_private(folder: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)?;
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))
}

/// Starts a host for `job`, and connects to it. `program` is Cellix itself.
pub fn start(program: &Path, folder: &Path, job: &Job) -> io::Result<Held> {
    ensure_private(folder)?;
    let id = std::process::id();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let socket = folder.join(format!("{id}-{stamp}.sock"));
    let notes = socket.with_extension("json");
    // The program learns where it's held, so an agent's hooks can leave word of how to
    // resume it beside its socket.
    let mut job = job.clone();
    job.env
        .push(format!("{}={}", super::HELD_VAR, socket.display()));
    std::fs::write(&notes, serde_json::to_vec(&job)?)?;
    // Apart from this window, its terminal and the app that runs it, so none of them ending
    // takes the program with it.
    let dir = folder.to_path_buf();
    let (_, started) = crate::apart::start_watched(
        program,
        &[OsStr::new("session-host"), socket.as_os_str()],
        &dir,
        "host",
    )?;
    // Waited for while it runs, as a client waits for a server it started: a first start
    // after an update, or one on a busy machine, took past the 5 s it once had, and the
    // agent failed with "No such file or directory", the socket it hadn't made yet.
    let began = std::time::Instant::now();
    loop {
        let failed = match Held::connect(&socket) {
            Ok(held) => return Ok(held),
            Err(e) => e,
        };
        if started.running() == Some(false) {
            // Its socket may have come as it ended.
            return Held::connect(&socket).map_err(|_| {
                io::Error::other(format!("the session's host ended as it started ({failed})"))
            });
        }
        if began.elapsed() > crate::server::START_MOST {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!(
                    "the session's host didn't start in {} s ({failed})",
                    crate::server::START_MOST.as_secs()
                ),
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The sessions left running for a project, with what each is called.
pub fn left_running(folder: &Path) -> Vec<(String, PathBuf)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "sock") {
            continue;
        }
        let seen = file_of(&path);
        if UnixStream::connect(&path).is_err() {
            // Its host is gone without finishing, as when the machine restarted, so what it
            // held is put aside to be offered again. A job that can't be read is forgotten.
            // Only once that's known: the lock its host holds while it lives is free, which
            // the system does only as the host ends. A refused connect isn't (macOS refuses
            // one when the backlog is full), nor is its program's having ended (a host waits
            // for someone to see that), so a socket with no lock, from a Cellix before
            // 0.39.0, is left as it is: taking a live host's socket away leaves its program
            // with no one to reach it. One that isn't a socket at all, with no lock, reaches
            // nobody. The lock is held until the entry is gone, so no host starts at its name
            // meanwhile.
            let lock = path.with_extension(LOCK);
            let free = free_lock(&path);
            let no_host = free.is_some()
                || (std::fs::symlink_metadata(&lock)
                    .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
                    && std::fs::symlink_metadata(&path).is_ok_and(|m| {
                        use std::os::unix::fs::FileTypeExt;
                        !m.file_type().is_socket()
                    }));
            if no_host && file_of(&path) == seen {
                put_aside(&path);
                let _ = std::fs::remove_file(&path);
                if free.is_some() {
                    let _ = std::fs::remove_file(&lock);
                }
            }
            continue;
        }
        let notes = std::fs::read(path.with_extension("json"));
        let job: Option<Job> = notes.ok().and_then(|n| serde_json::from_slice(&n).ok());
        if let Some(job) = job {
            found.push((job.name, path));
        }
    }
    found.sort();
    found
}

/// The lock a host holds on its name while it lives, beside its socket.
const LOCK: &str = "lock";

/// The lock at `socket`'s name, taken: its host is gone. None while a host holds it, when there
/// is none, or when the file locked is no longer the one at its path.
fn free_lock(socket: &Path) -> Option<std::fs::File> {
    let path = socket.with_extension(LOCK);
    let file = std::fs::OpenOptions::new().read(true).open(&path).ok()?;
    locked(file, &path)
}

/// `file`, once it holds the exclusive lock on itself and is still the file at `path`: one
/// taken away and made again meanwhile is another's.
fn locked(file: std::fs::File, path: &Path) -> Option<std::fs::File> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::MetadataExt;
    // SAFETY: a lock on a descriptor this function owns; it goes with the descriptor.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return None;
    }
    let own = file.metadata().ok().map(|m| (m.dev(), m.ino()));
    (own.is_some() && file_of(path) == own).then_some(file)
}

/// Takes `socket`'s name for this host, for as long as it runs: nothing else here touches the
/// files of a name whose lock is held. Closed on exec, so the program never holds it.
fn take_name(socket: &Path) -> io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let path = socket.with_extension(LOCK);
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(&path)?;
    locked(file, &path).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::AddrInUse,
            format!("{} is held", path.display()),
        )
    })
}

/// This host's lock on its name, held until it exits.
static NAME: std::sync::OnceLock<std::fs::File> = std::sync::OnceLock::new();

/// The files a host keeps beside its socket, by extension.
const BESIDE: [&str; 4] = ["json", "log", "agent", "pid"];

/// Moves what a host that died left behind into the stopped folder, if its job can be read.
fn put_aside(socket: &Path) {
    let notes = std::fs::read(socket.with_extension("json"));
    let readable = notes.is_ok_and(|n| serde_json::from_slice::<Job>(&n).is_ok());
    let Some(folder) = socket.parent() else {
        return;
    };
    let aside = folder.join(super::STOPPED);
    if readable && ensure_private(&aside).is_ok() {
        for extension in BESIDE {
            let from = socket.with_extension(extension);
            if let Some(name) = from.file_name() {
                let _ = std::fs::rename(&from, aside.join(name));
            }
        }
    }
    for extension in BESIDE {
        let _ = std::fs::remove_file(socket.with_extension(extension));
    }
}

/// Keeps a running session's job, log and agent's session id aside, as a host that died
/// leaves them, before Stop and Quit ends it: the next Cellix here then offers to resume it
/// as it does after a restart. Marked as stopped by quitting. The host, ending, takes away
/// only what's left beside its socket.
pub fn keep_to_resume(socket: &Path) {
    put_aside(socket);
    let (Some(folder), Some(name)) = (socket.parent(), socket.file_name()) else {
        return;
    };
    let kept = folder
        .join(super::STOPPED)
        .join(name)
        .with_extension("json");
    if kept.exists() {
        let _ = std::fs::write(kept.with_extension(super::QUIT), "");
    }
}

/// What stopped without finishing, as when the machine restarted, oldest first. Each has the
/// job it ran, what it last showed, and how to resume it if an agent left word.
pub fn stopped(folder: &Path) -> Vec<Stopped> {
    let aside = folder.join(super::STOPPED);
    // Anything still in the folder whose host is gone is put aside first.
    left_running(folder);
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&aside).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let Some(job) = std::fs::read(&path)
            .ok()
            .and_then(|n| serde_json::from_slice::<Job>(&n).ok())
        else {
            let _ = std::fs::remove_file(&path);
            continue;
        };
        let when = entry.metadata().and_then(|m| m.modified()).ok();
        let log = path.with_extension("log");
        let ended = std::fs::metadata(&log)
            .and_then(|m| m.modified())
            .ok()
            .or(when);
        let output = std::fs::read(&log).unwrap_or_default();
        let agent = std::fs::read(path.with_extension("agent"))
            .ok()
            .and_then(|a| serde_json::from_slice(&a).ok());
        let by_quit = path.with_extension(super::QUIT).exists();
        found.push((
            when,
            Stopped {
                job,
                output,
                agent,
                ended,
                started: when,
                by_quit,
                notes: path,
            },
        ));
    }
    found.sort_by_key(|(when, _)| *when);
    found.into_iter().map(|(_, stopped)| stopped).collect()
}

/// A connection to a host, from Cellix's side. Everything sent to it goes through one queue,
/// in order and off the loop: keys, sizes, the word to stop.
pub struct Held {
    stream: UnixStream,
    pub socket: PathBuf,
    at_prompt: Arc<Mutex<bool>>,
    foreground: Arc<Mutex<String>>,
    /// The program's size as columns, rows and pixels, as the host told a watcher.
    size: Arc<Mutex<Option<[u16; 4]>>>,
    /// How much of the output is what the host kept, shown again on joining (`replayed`).
    replayed: Arc<AtomicUsize>,
    out: Outbox,
}

/// Writes keys to a host, for the session to use like any writer.
pub struct Keys(Outbox);

impl Write for Keys {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        send_frame(&mut self.0, INPUT, bytes)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Held {
    pub fn connect(socket: &Path) -> io::Result<Self> {
        let stream = UnixStream::connect(socket)?;
        let out = Outbox::new(Box::new(stream.try_clone()?));
        Ok(Self {
            stream,
            socket: socket.to_path_buf(),
            at_prompt: Arc::new(Mutex::new(true)),
            foreground: Arc::default(),
            size: Arc::default(),
            replayed: Arc::default(),
            out,
        })
    }

    /// How many bytes at the start of the output are what the host kept, shown again: the
    /// program's past, its questions to its terminal among it, which were answered when it
    /// asked them. A host sends what it kept, then whether a shell is at its prompt, and
    /// only then anything new, all as one, so the first word of the prompt ends the past. It's
    /// final once anything after it has come; before, everything so far is the past.
    pub fn replayed(&self) -> usize {
        self.replayed.load(Ordering::SeqCst)
    }

    /// Only watches from now on: what this sends never sizes the program, and its hearing the
    /// program end leaves the host for a Cellix the person looks at to hear it. The host says
    /// the program's size instead (`program_size`). A host from before ignores it.
    pub fn watch(&self) -> io::Result<()> {
        send_frame(&mut self.out.clone(), WATCH, &[])
    }

    /// The program's size as columns, rows and pixels, once a host told this watcher.
    pub fn program_size(&self) -> Option<[u16; 4]> {
        self.size.lock().ok().and_then(|size| *size)
    }

    pub fn keys(&self) -> io::Result<Keys> {
        Ok(Keys(self.out.clone()))
    }

    /// Passes what the program writes to `output`, and says on `done` when it's over.
    /// Passes what the program prints to `output`, and calls `ended` once it has ended or
    /// its host has gone.
    pub fn listen(
        &self,
        output: impl super::Sink,
        ended: impl FnOnce() + Send + 'static,
    ) -> io::Result<()> {
        let mut stream = self.stream.try_clone()?;
        let at_prompt = self.at_prompt.clone();
        let foreground = self.foreground.clone();
        let size = self.size.clone();
        let replayed = self.replayed.clone();
        let mut replies = self.out.clone();
        let mut trace = PtyTrace::start(&self.socket, "received");
        std::thread::spawn(move || {
            let mut past = true;
            while let Ok((kind, payload)) = read_frame(&mut stream) {
                match kind {
                    OUTPUT => {
                        if let Some(trace) = &mut trace {
                            trace.record(PtyTrace::now(), payload.len(), 0);
                        }
                        // Counted before it's passed on, so the session knows it for the past
                        // when it takes it.
                        if past {
                            replayed.fetch_add(payload.len(), Ordering::SeqCst);
                        }
                        if !output.put(payload) {
                            return;
                        }
                    }
                    EXITED => {
                        // Use the same queue as WATCH so the host sees the role first.
                        let _ = send_frame(&mut replies, SEEN, &[]);
                        break;
                    }
                    AT_PROMPT => {
                        past = false;
                        if let Ok(mut flag) = at_prompt.lock() {
                            *flag = payload == [1];
                        }
                    }
                    FOREGROUND => {
                        if let Ok(mut name) = foreground.lock() {
                            *name = String::from_utf8_lossy(&payload).into_owned();
                        }
                    }
                    SIZE if payload.len() == 8 => {
                        let number = |at: usize| u16::from_be_bytes([payload[at], payload[at + 1]]);
                        if let Ok(mut size) = size.lock() {
                            *size = Some([number(0), number(2), number(4), number(6)]);
                        }
                    }
                    _ => {}
                }
            }
            // It ended, or the host went away and took the program with it.
            ended();
        });
        Ok(())
    }

    pub fn at_prompt(&self) -> bool {
        self.at_prompt.lock().is_ok_and(|flag| *flag)
    }

    /// The program in front of the one held, by name, as a command run at a shell's prompt:
    /// empty while the held program is in front, or from a host that doesn't say.
    pub fn foreground(&self) -> String {
        self.foreground
            .lock()
            .map(|name| name.clone())
            .unwrap_or_default()
    }

    pub fn resize(&self, size: (u16, u16), pixels: (u16, u16)) {
        let mut payload = Vec::with_capacity(8);
        for number in [size.0, size.1, pixels.0, pixels.1] {
            payload.extend(number.to_be_bytes());
        }
        let _ = send_frame(&mut self.out.clone(), RESIZE, &payload);
    }

    /// Leaves it running, as a window closing does: the connection ends for every copy of it.
    pub fn leave(&self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }

    pub fn kill(&self) {
        let _ = send_frame(&mut self.out.clone(), KILL, &[]);
    }
}

/// What the host shares between its threads.
#[derive(Default)]
struct Shared {
    kept: VecDeque<u8>,
    /// Every Cellix showing it, as on two machines at once, by the number of its visit.
    clients: Vec<Client>,
    /// Counts clients, so each can be told from the next.
    visit: u64,
    exited: bool,
    at_prompt: bool,
    /// The name of the program in front of the held one, empty while that's in front.
    foreground: Vec<u8>,
    /// What it printed, on disk too, so it can be shown again after the machine restarts.
    log: Option<Log>,
    /// The size the program has, as `RESIZE` sends it.
    size: Vec<u8>,
    /// The size it started at, which it has until a viewer sizes it.
    started_at: Vec<u8>,
    /// The time a viewer's reading nothing is measured by: the wall's, or a test's.
    clock: Clock,
    /// The modes set where what's kept begins, which a viewer joining is told again first.
    head: Modes,
    /// Whether a viewer asked for it to stop, as closing a workspace or quitting does. Then
    /// its end was wanted and nobody has to hear of it: the one who asked has already gone,
    /// and a host that waited for a viewer kept its socket for ever, so the next Cellix took
    /// the folder for one with something running and opened it again.
    stopping: bool,
}

/// Follows which of `KEPT_MODES` are set through output that may split a sequence anywhere.
/// Fed what drops out of what's kept, it holds the modes where what's kept begins, which a
/// viewer that joins is told ahead of it: otherwise a program that asked to hear of focus never
/// hears where the keyboard is, and Claude Code keeps its prompt's cursor as an earlier Cellix
/// last told it, hidden while the keys are in it; and Codex, on the alternate screen with the
/// mouse its own, is shown on the main screen with a wheel that scrolls nothing.
#[derive(Default)]
struct Modes {
    on: std::collections::BTreeSet<u16>,
    /// The start of a sequence the last output ended inside.
    carry: Vec<u8>,
}

impl Modes {
    fn follow(&mut self, bytes: &[u8]) {
        let mut text = std::mem::take(&mut self.carry);
        text.extend_from_slice(bytes);
        let mut at = 0;
        while let Some(found) = text[at..].iter().position(|b| *b == 0x1b) {
            let start = at + found;
            let rest = &text[start..];
            match (rest.get(1), rest.get(2)) {
                (None, _) | (Some(b'['), None) => {
                    self.carry = rest.to_vec();
                    return;
                }
                // A full reset forgets them all.
                (Some(b'c'), _) => {
                    self.on.clear();
                    at = start + 2;
                    continue;
                }
                (Some(b'['), Some(b'?')) => {}
                _ => {
                    at = start + 1;
                    continue;
                }
            }
            let body = &rest[3..];
            let Some(end) = body.iter().position(|b| !b.is_ascii_digit() && *b != b';') else {
                if rest.len() <= LONGEST_MODES {
                    self.carry = rest.to_vec();
                }
                return;
            };
            let set = match body[end] {
                b'h' => Some(true),
                b'l' => Some(false),
                _ => None,
            };
            if let Some(set) = set {
                let modes = body[..end].split(|b| *b == b';');
                let modes = modes.filter_map(|m| std::str::from_utf8(m).ok()?.parse().ok());
                for mode in modes.filter(|m| KEPT_MODES.contains(m)) {
                    if set {
                        self.on.insert(mode);
                    } else {
                        self.on.remove(&mode);
                    }
                }
            }
            at = start + 3 + end + 1;
        }
    }

    #[cfg(test)]
    fn is_on(&self, mode: u16) -> bool {
        self.on.contains(&mode)
    }

    /// What sets them again, the alternate screen first.
    fn prelude(&self) -> Vec<u8> {
        let alternate = self.on.iter().filter(|m| ALTERNATE.contains(m));
        let others = self.on.iter().filter(|m| !ALTERNATE.contains(m));
        let set = |mode: &u16| format!("\x1b[?{mode}h");
        alternate
            .chain(others)
            .map(set)
            .collect::<String>()
            .into_bytes()
    }
}

struct Client {
    visit: u64,
    /// What it's sent waits here, so a viewer that stops reading holds up nothing else.
    out: Outbox,
    /// To end it with, when it has left too much unread.
    stream: UnixStream,
    /// The size this client wants, which it gets once it types.
    size: Option<Vec<u8>>,
    /// It only watches (`WATCH`): it never sizes the program, and doesn't count as seeing it end.
    watching: bool,
}

impl Shared {
    /// Tells every client, forgetting any that have gone. Nothing here waits on a client:
    /// it runs under the lock every thread shares, on the thread that reads the program, and
    /// writing to each in turn here let one viewer not reading stop the program and every
    /// other viewer (`take_output` holds the program back, outside the lock, for one that's
    /// behind). One whose queue is refused is let go; it can join again, and is sent what's
    /// kept.
    fn tell(&mut self, kind: u8, payload: &[u8]) {
        self.clients.retain_mut(|client| {
            let told = send_frame(&mut client.out, kind, payload).is_ok();
            if !told {
                let _ = client.stream.shutdown(std::net::Shutdown::Both);
            }
            told
        });
    }

    /// The viewers far behind, by visit, with their queues.
    fn behind(&self) -> Vec<(u64, Outbox)> {
        let far = self.clients.iter().filter(|c| c.out.waiting() > BEHIND);
        far.map(|c| (c.visit, c.out.clone())).collect()
    }

    /// Acknowledgement from one listener lets the host go. Give the
    /// other viewers their queued output before the process disappears.
    fn finish(&self, socket: &Path) -> ! {
        for client in &self.clients {
            client.out.delivered(LAST_WORDS);
        }
        finish(socket)
    }

    /// Tells those that only watch the program's size.
    fn tell_size(&mut self) {
        let size = if self.size.is_empty() {
            self.started_at.clone()
        } else {
            self.size.clone()
        };
        if size.len() != 8 {
            return;
        }
        for client in self.clients.iter_mut().filter(|c| c.watching) {
            let _ = send_frame(&mut client.out, SIZE, &size);
        }
    }

    /// Lets a viewer go: what it hasn't read is dropped, and its connection closed.
    fn let_go(&mut self, visit: u64) {
        self.clients.retain(|client| {
            let keep = client.visit != visit;
            if !keep {
                let _ = client.stream.shutdown(std::net::Shutdown::Both);
            }
            keep
        });
    }

    fn output(&mut self, bytes: &[u8]) {
        self.kept.extend(bytes);
        let extra = self.kept.len().saturating_sub(KEPT);
        if extra > 0 {
            let gone: Vec<u8> = self.kept.drain(..extra).collect();
            self.head.follow(&gone);
        }
        if let Some(log) = &mut self.log {
            log.add(bytes, &self.kept);
        }
        self.tell(OUTPUT, bytes);
    }

    /// The size a client asks for. The first, or one that is typing, gets it at once; with
    /// several watching, whoever types last decides, as in tmux.
    fn wants_size(&mut self, visit: u64, size: Vec<u8>) -> Option<Vec<u8>> {
        // One that only watches has no say, and isn't counted against one that has.
        if self.watcher(visit) {
            return None;
        }
        let alone = self.clients.iter().filter(|c| !c.watching).count() <= 1;
        if let Some(client) = self.clients.iter_mut().find(|c| c.visit == visit) {
            client.size = Some(size.clone());
        }
        (alone || self.size.is_empty()).then(|| self.take_size(size))
    }

    fn watcher(&self, visit: u64) -> bool {
        self.clients.iter().any(|c| c.visit == visit && c.watching)
    }

    /// Whether a client's own size should be taken because it's typing.
    fn typing(&mut self, visit: u64) -> Option<Vec<u8>> {
        if self.watcher(visit) {
            return None;
        }
        let size = self
            .clients
            .iter()
            .find(|c| c.visit == visit)
            .and_then(|c| c.size.clone())?;
        (size != self.size).then(|| self.take_size(size))
    }

    fn take_size(&mut self, size: Vec<u8>) -> Vec<u8> {
        self.size = size.clone();
        self.tell_size();
        size
    }
}

/// The output on disk, kept to about `KEPT` by starting again from what's in memory when it
/// grows to twice that.
struct Log {
    file: std::fs::File,
    path: PathBuf,
    written: usize,
}

impl Log {
    fn open(path: &Path) -> Option<Self> {
        use std::os::unix::fs::OpenOptionsExt;
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .ok()?;
        Some(Self {
            file,
            path: path.to_path_buf(),
            written: 0,
        })
    }

    fn add(&mut self, bytes: &[u8], kept: &VecDeque<u8>) {
        if self.written + bytes.len() > 2 * KEPT {
            if let Some(fresh) = Self::open(&self.path) {
                *self = fresh;
            }
            let (front, back) = kept.as_slices();
            let _ = self
                .file
                .write_all(front)
                .and_then(|()| self.file.write_all(back));
            self.written = kept.len();
            return;
        }
        if self.file.write_all(bytes).is_ok() {
            self.written += bytes.len();
        }
    }
}

/// What the program printed, kept and sent to every viewer. A viewer far behind holds the
/// program here, outside the lock, until it catches up; one that has stopped reading is let
/// go after `STALLED`, and the program carries on.
fn take_output(shared: &Arc<Mutex<Shared>>, bytes: &[u8], trace: Option<&mut PtyTrace>) {
    let read_at = trace.as_ref().map(|_| PtyTrace::now());
    let (behind, clock, waiting) = match shared.lock() {
        Ok(mut shared) => {
            shared.output(bytes);
            let waiting = if trace.is_some() {
                shared
                    .clients
                    .iter()
                    .map(|c| c.out.waiting())
                    .max()
                    .unwrap_or_default()
            } else {
                0
            };
            (shared.behind(), shared.clock.clone(), waiting)
        }
        Err(_) => return,
    };
    if let (Some(trace), Some(read_at)) = (trace, read_at) {
        trace.record(read_at, bytes.len(), waiting);
    }
    for (visit, out) in behind {
        if !catches_up(&out, &clock)
            && let Ok(mut shared) = shared.lock()
        {
            shared.let_go(visit);
        }
    }
}

/// Waits while a viewer's queue is far behind. Says whether it caught up, or false once it
/// has read nothing for `STALLED` by `clock`.
fn catches_up(out: &Outbox, clock: &Clock) -> bool {
    let mut left = out.waiting();
    let mut moved = clock.now();
    while left > BEHIND {
        std::thread::sleep(Duration::from_millis(2));
        let now = out.waiting();
        if now < left {
            moved = clock.now();
        } else if clock.now().duration_since(moved) >= STALLED {
            return false;
        }
        left = now;
    }
    true
}

fn resize(master: &Arc<Mutex<Box<dyn MasterPty + Send>>>, payload: &[u8]) {
    if payload.len() != 8 {
        return;
    }
    let number = |at: usize| u16::from_be_bytes([payload[at], payload[at + 1]]);
    if let Ok(master) = master.lock() {
        let size = pty_size((number(0), number(2)), (number(4), number(6)));
        let _ = master.resize(size);
    }
}

/// Wait for PTY output or child exit. Read everything already queued
/// before returning, even when both descriptors wake together. Waiting
/// for EOF alone would hang if a descendant inherited the slave.
fn drain_program(
    mut reader: impl Read,
    fd: RawFd,
    exit: UnixStream,
    mut output: impl FnMut(&[u8]),
) {
    let watch = |fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    let mut fds = [watch(fd), watch(exit.as_raw_fd())];
    let mut buffer = [0; 8192];
    let mut after_exit = 0;
    loop {
        // SAFETY: the two descriptors and the array stay live until poll returns.
        if unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) } < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            break;
        }
        if fds[0].revents == 0 {
            break;
        }
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => {
                output(&buffer[..n]);
                // A background descendant may keep writing indefinitely.
                // A full replay buffer more than covers pending PTY data.
                if fds[1].revents != 0 {
                    after_exit += n;
                    if after_exit >= KEPT {
                        break;
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}

fn serve_client(
    mut stream: UnixStream,
    (shared, visit): (&Arc<Mutex<Shared>>, u64),
    writer: &Outbox,
    master: &Arc<Mutex<Box<dyn MasterPty + Send>>>,
    pid: Option<u32>,
    socket: &Path,
) {
    while let Ok((kind, payload)) = read_frame(&mut stream) {
        match kind {
            WATCH => {
                if let Ok(mut shared) = shared.lock() {
                    if let Some(client) = shared.clients.iter_mut().find(|c| c.visit == visit) {
                        client.watching = true;
                        client.size = None;
                    }
                    shared.tell_size();
                }
            }
            INPUT => {
                let size = shared.lock().ok().and_then(|mut s| s.typing(visit));
                if let Some(size) = size {
                    resize(master, &size);
                }
                // Queued, so a program not reading its input can't stop this reading what
                // comes next, such as the word to stop.
                let _ = writer.clone().write_all(&payload);
            }
            RESIZE if payload.len() == 8 => {
                let size = shared
                    .lock()
                    .ok()
                    .and_then(|mut s| s.wants_size(visit, payload));
                if let Some(size) = size {
                    resize(master, &size);
                }
            }
            SEEN => {
                if let Ok(shared) = shared.lock()
                    && shared.exited
                    && shared
                        .clients
                        .iter()
                        .any(|c| c.visit == visit && !c.watching)
                {
                    shared.finish(socket);
                }
            }
            KILL => {
                if let Ok(mut shared) = shared.lock() {
                    if shared.exited {
                        shared.finish(socket);
                    }
                    shared.stopping = true;
                }
                if let Some(pid) = pid {
                    // SAFETY: only signals the process this host started, and its group.
                    unsafe {
                        libc::kill(-(pid as i32), libc::SIGHUP);
                        libc::kill(pid as i32, libc::SIGHUP);
                    }
                    // One that doesn't end on a hang-up, a shell that traps it or a program
                    // that ignores it, is ended all the same a moment later.
                    std::thread::spawn(move || {
                        std::thread::sleep(STOP_GRACE);
                        // SAFETY: as above; a group that has already gone is no one's.
                        unsafe {
                            libc::kill(-(pid as i32), libc::SIGKILL);
                            libc::kill(pid as i32, libc::SIGKILL);
                        }
                    });
                }
            }
            _ => {}
        }
    }
}

/// Runs a job, serving its socket until the program has ended and someone has been told.
pub fn serve(socket: &Path) -> io::Result<()> {
    // Before anything is made at its name.
    let _ = NAME.set(take_name(socket)?);
    let notes = socket.with_extension("json");
    let job: Job = serde_json::from_slice(&std::fs::read(&notes)?)?;
    let pair = native_pty_system()
        .openpty(pty_size(job.size, job.pixels))
        .map_err(io::Error::other)?;
    let (program, args) = job.argv.split_first().ok_or(io::ErrorKind::InvalidInput)?;
    let mut command = CommandBuilder::new(program);
    command.args(args);
    command.cwd(&job.folder);
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    for pair in &job.env {
        if let Some((key, value)) = pair.split_once('=') {
            command.env(key, value);
        }
    }
    let mut child = pair
        .slave
        .spawn_command(command)
        .map_err(io::Error::other)?;
    drop(pair.slave);
    let pid = child.process_id();
    // Which process is the program held here, so a hook can tell it from an agent that
    // program started, which inherits where it's held.
    if let Some(pid) = pid {
        let _ = std::fs::write(socket.with_extension("pid"), pid.to_string());
    }
    let reader = pair.master.try_clone_reader().map_err(io::Error::other)?;
    let fd = pair.master.as_raw_fd().ok_or(io::ErrorKind::Unsupported)?;
    let (exit, notify) = UnixStream::pair()?;
    let writer = Outbox::new(pair.master.take_writer().map_err(io::Error::other)?);
    let master = Arc::new(Mutex::new(pair.master));
    // With the job read, its environment needn't sit on disk.
    let quiet = Job {
        env: Vec::new(),
        ..job
    };
    std::fs::write(&notes, serde_json::to_vec(&quiet)?)?;
    let listener = UnixListener::bind(socket)?;
    let _ = BOUND.set(file_of(socket));
    let mut started_at = Vec::with_capacity(8);
    for number in [quiet.size.0, quiet.size.1, quiet.pixels.0, quiet.pixels.1] {
        started_at.extend(number.to_be_bytes());
    }
    let shared = Arc::new(Mutex::new(Shared {
        log: Log::open(&socket.with_extension("log")),
        started_at,
        ..Shared::default()
    }));

    let from_program = shared.clone();
    let mut trace = PtyTrace::start(socket, "pty");
    let output = std::thread::spawn(move || {
        drain_program(reader, fd, exit, |bytes| {
            take_output(&from_program, bytes, trace.as_mut());
        });
    });

    let looking = shared.clone();
    let front = master.clone();
    let reached_at = socket.to_path_buf();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(LOOK);
            // A program that has ended, waiting for someone to be told, waits no longer once
            // nobody can reach it: its socket isn't there, as when the folder holding it was
            // cleared, or is another's. Nothing runs to be ended. While the program runs, the
            // host stays, whatever happens to its socket.
            if looking.lock().is_ok_and(|shared| shared.exited) && unreachable(&reached_at) {
                finish(&reached_at);
            }
            let leader = front.lock().ok().and_then(|m| m.process_group_leader());
            let at_prompt = leader.is_some() && leader.map(|p| p as u32) == pid;
            // Read on each look while a command runs, not once per group: a group is in front
            // from the moment the shell forks its leader, which is the shell's own name until
            // it has started the command. One read is a system call, and clients are told
            // only when the name changes.
            let running = leader
                .filter(|_| !at_prompt)
                .and_then(|leader| super::program_name(leader as u32))
                .unwrap_or_default()
                .into_bytes();
            if let Ok(mut shared) = looking.lock() {
                if shared.at_prompt != at_prompt {
                    shared.at_prompt = at_prompt;
                    shared.tell(AT_PROMPT, &[u8::from(at_prompt)]);
                }
                if shared.foreground != running {
                    shared.tell(FOREGROUND, &running);
                    shared.foreground = running;
                }
            }
        }
    });

    let ended = shared.clone();
    let place = socket.to_path_buf();
    std::thread::spawn(move || {
        let _ = child.wait();
        // A child can exit before the reader has run. Wake the reader
        // and wait for its last call to take_output, however long that takes.
        drop(notify);
        let _ = output.join();
        if let Ok(mut shared) = ended.lock() {
            shared.exited = true;
            shared.tell(EXITED, &[]);
            if shared.stopping {
                shared.finish(&place);
            }
        }
    });

    for stream in listener.incoming().flatten() {
        let (Ok(outgoing), Ok(ending)) = (stream.try_clone(), stream.try_clone()) else {
            continue;
        };
        let mut visit = 0;
        if let Ok(mut shared) = shared.lock() {
            let mut out = Outbox::new(Box::new(outgoing));
            // Set before what's kept begins, a mode is set again ahead of it; set or taken
            // back since, what's kept says so after.
            let modes = shared.head.prelude();
            let (front, back) = shared.kept.as_slices();
            let sent = send_frame(&mut out, OUTPUT, &modes)
                .and_then(|()| send_frame(&mut out, OUTPUT, front))
                .and_then(|()| send_frame(&mut out, OUTPUT, back))
                .and_then(|()| send_frame(&mut out, AT_PROMPT, &[u8::from(shared.at_prompt)]))
                .and_then(|()| send_frame(&mut out, FOREGROUND, &shared.foreground));
            if sent.is_err() || (shared.exited && send_frame(&mut out, EXITED, &[]).is_err()) {
                continue;
            }
            shared.visit += 1;
            visit = shared.visit;
            shared.clients.push(Client {
                visit,
                out,
                stream: ending,
                size: None,
                watching: false,
            });
        }
        let (writer, master, leaving) = (writer.clone(), master.clone(), shared.clone());
        let place = socket.to_path_buf();
        std::thread::spawn(move || {
            serve_client(stream, (&leaving, visit), &writer, &master, pid, &place);
            if let Ok(mut shared) = leaving.lock() {
                shared.clients.retain(|c| c.visit != visit);
            }
        });
    }
    Ok(())
}

/// How long a program asked to stop has to end on its hang-up before it's killed.
const STOP_GRACE: Duration = Duration::from_secs(3);

/// The socket this host bound, as (device, inode): what at its path is its own.
static BOUND: std::sync::OnceLock<Option<(u64, u64)>> = std::sync::OnceLock::new();

/// Whether this host's socket is known to be out of reach: not found, or another file in its
/// place. A look that fails any other way says nothing.
fn unreachable(socket: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match std::fs::symlink_metadata(socket) {
        Err(e) => e.kind() == io::ErrorKind::NotFound,
        // This look's own answer: a second could fail, and say nothing.
        Ok(m) => BOUND
            .get()
            .copied()
            .flatten()
            .is_some_and(|own| (m.dev(), m.ino()) != own),
    }
}

/// The file at `path`, as (device, inode).
fn file_of(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(path)
        .ok()
        .map(|m| (m.dev(), m.ino()))
}

/// The program is over and someone knows: nothing is left to hold. Its files are taken away
/// only while the lock at its name is still the one it holds, which nothing here takes from a
/// live host, and while the socket there is the one it bound or none: one bound there since,
/// with its own notes, is another's. Its lock goes last, and is let go as the host exits.
fn finish(socket: &Path) -> ! {
    use std::os::unix::fs::MetadataExt;
    let lock = socket.with_extension(LOCK);
    let name = NAME.get().and_then(|file| file.metadata().ok());
    if name.is_some_and(|m| file_of(&lock) == Some((m.dev(), m.ino()))) {
        let own = BOUND.get().copied().flatten();
        let there = std::fs::symlink_metadata(socket);
        let gone = there
            .as_ref()
            .is_err_and(|e| e.kind() == io::ErrorKind::NotFound);
        let mine = own.is_some()
            && there
                .as_ref()
                .is_ok_and(|m| Some((m.dev(), m.ino())) == own);
        if mine {
            let _ = std::fs::remove_file(socket);
        }
        if mine || gone {
            for extension in BESIDE {
                let _ = std::fs::remove_file(socket.with_extension(extension));
            }
        }
        let _ = std::fs::remove_file(&lock);
    }
    crate::apart::release();
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// A session's entry as a host leaves one: notes, a socket nothing listens on now, and the
    /// pid of a program no longer running. Without `lock`, there's no lock file at all.
    fn left_entry(folder: &Path, lock: bool) -> (PathBuf, Option<std::fs::File>) {
        ensure_private(folder).unwrap();
        let socket = folder.join("1-2.sock");
        let job = Job {
            name: "Shell".into(),
            argv: vec!["sh".into()],
            env: Vec::new(),
            folder: folder.to_path_buf(),
            size: (80, 24),
            pixels: (0, 0),
            member: None,
        };
        std::fs::write(
            socket.with_extension("json"),
            serde_json::to_vec(&job).unwrap(),
        )
        .unwrap();
        drop(UnixListener::bind(&socket).unwrap());
        let mut ended = std::process::Command::new("true").spawn().unwrap();
        let pid = ended.id();
        ended.wait().unwrap();
        std::fs::write(socket.with_extension("pid"), pid.to_string()).unwrap();
        let held = lock.then(|| {
            use std::os::fd::AsRawFd;
            let file = std::fs::File::create(socket.with_extension("lock")).unwrap();
            // SAFETY: an exclusive lock on a file of this test's own.
            assert_eq!(unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) }, 0);
            file
        });
        (socket, held)
    }

    /// A refused connect and a dead pid aren't proof a host is gone: a full backlog is refused
    /// on macOS, and a host outlives its program until someone has seen it end. Only its lock
    /// coming free is, which the system lets go only as the host ends, and nothing without one
    /// is taken away: it costs a live host its socket and the program in it its viewers.
    #[test]
    fn an_entry_is_put_aside_only_once_its_hosts_lock_is_free() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("sessions");
        let aside = folder.join(super::super::STOPPED).join("1-2.json");

        let (socket, _) = left_entry(&folder.join("unlocked"), false);
        std::fs::remove_file(socket.with_extension("pid")).unwrap();
        left_running(socket.parent().unwrap());
        assert!(
            socket.exists(),
            "an entry with no pid and no lock was taken away"
        );

        let (socket, held) = left_entry(&folder, true);
        left_running(&folder);
        assert!(
            socket.exists(),
            "a refused entry whose host holds its lock was taken away"
        );
        assert!(!aside.exists());
        drop(held);
        left_running(&folder);
        assert!(!socket.exists(), "an entry whose host is gone stayed");
        assert!(aside.exists(), "its notes weren't put aside to resume");
        for extension in ["pid", "json", "lock"] {
            assert!(
                !socket.with_extension(extension).exists(),
                "{extension} stayed"
            );
        }
    }

    /// Whether the program asked to hear of focus is followed through its output however
    /// it's cut: a request split between two reads, one among other modes, one taken back, a
    /// full reset, and other sequences that only look alike.
    #[test]
    fn the_host_follows_whether_its_program_asked_to_hear_of_focus() {
        let followed = |pieces: &[&[u8]]| {
            let mut modes = Modes::default();
            for piece in pieces {
                modes.follow(piece);
            }
            modes.is_on(1004)
        };
        const FOCUS_ASKED: &[u8] = b"\x1b[?1004h";
        assert!(followed(&[b"ready\x1b[?1004h".as_slice()]));
        for cut in 1..FOCUS_ASKED.len() {
            let (a, b) = FOCUS_ASKED.split_at(cut);
            assert!(
                followed(&[b"text".as_slice(), a, b, b"more"]),
                "cut after {cut}"
            );
        }
        assert!(followed(&[b"\x1b[?1000;1004;1006h".as_slice()]));
        let taken_back: [&[u8]; 2] = [b"\x1b[?1004h", b"\x1b[?2004;1004l"];
        assert!(!followed(&taken_back));
        let reset: [&[u8]; 2] = [b"\x1b[?1004h", b"x\x1bc"];
        assert!(!followed(&reset));
        let alike: [&[u8]; 2] = [b"\x1b[?1004h", b"\x1b[?10045l\x1b[1004l\x1b[?1004$p"];
        assert!(followed(&alike), "only 1004 itself, set or reset, counts");
        assert!(!followed(&[b"\x1b[?10041h".as_slice()]));
    }

    /// The modes a joining viewer is told again are those in force where what's kept begins:
    /// the alternate screen first, then the mouse's, as Codex sets them; one taken back, or one
    /// a viewer never needs, isn't.
    #[test]
    fn the_modes_set_again_are_those_in_force_and_the_screen_first() {
        let mut modes = Modes::default();
        modes.follow(b"\x1b[?2004h\x1b[?1004h\x1b[?2026h\x1b[?25l\x1b[?1049h\x1b[?1007l");
        modes.follow(b"\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h\x1b[?1002;1004l");
        assert_eq!(
            String::from_utf8(modes.prelude()).unwrap(),
            "\x1b[?1049h\x1b[?1000h\x1b[?1003h\x1b[?1006h\x1b[?2004h"
        );
        modes.follow(b"\x1b[?1049l\x1bc");
        assert!(modes.prelude().is_empty(), "a full reset forgets them");
    }

    /// Waiting for the child can complete before the PTY thread gets a
    /// turn. Model the PTY with both descriptors already readable, and
    /// keep the writer open as a background child would.
    #[test]
    fn child_exit_drains_pending_output_without_waiting_for_a_descendant() {
        let (reader, mut writer) = UnixStream::pair().unwrap();
        let (exit, notify) = UnixStream::pair().unwrap();
        writer.write_all(b"last line").unwrap();
        drop(notify);
        let (done, ended) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            drain_program(&reader, reader.as_raw_fd(), exit, |chunk| {
                bytes.extend_from_slice(chunk)
            });
            done.send(bytes).unwrap();
        });
        let bytes = ended.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(bytes, b"last line");
        drop(writer);
    }

    fn client(visit: u64, stream: UnixStream) -> Client {
        Client {
            visit,
            out: Outbox::new(Box::new(stream.try_clone().unwrap())),
            stream,
            size: None,
            watching: false,
        }
    }

    /// One viewer stops reading, as a laptop asleep with Cellix open: the program's output
    /// still goes to the other at once, the program isn't held up, and the one not reading
    /// is let go once it has left too much unread. How long it has read nothing is measured
    /// by a clock the test moves on: by the wall's, sending 32 MB on a loaded machine took
    /// longer than the program may wait, and the one awake could be let go for reading late.
    #[test]
    fn a_viewer_that_stops_reading_holds_up_neither_the_program_nor_the_others() {
        let (asleep, _never_read) = UnixStream::pair().unwrap();
        let (awake, mut reader) = UnixStream::pair().unwrap();
        let mut shared = Shared::default();
        let clock = Clock::stopped();
        shared.clock = clock.clone();
        let sleeper = client(1, asleep);
        let unread = sleeper.out.clone();
        shared.clients.push(sleeper);
        shared.clients.push(client(2, awake));
        let shared = Arc::new(Mutex::new(shared));
        let total = 32 * 1024 * 1024;
        let heard = std::thread::spawn(move || {
            let mut got = 0;
            while got < total {
                let Ok((kind, payload)) = read_frame(&mut reader) else {
                    break;
                };
                if kind == OUTPUT {
                    got += payload.len();
                }
            }
            got
        });
        let program = {
            let shared = shared.clone();
            std::thread::spawn(move || {
                let chunk = vec![b'x'; 8192];
                for _ in 0..total / chunk.len() {
                    take_output(&shared, &chunk, None);
                }
            })
        };
        // The one asleep falls far behind, and the program looks at the clock while it waits:
        // it's the first behind, and nothing else is. The deadline only keeps a broken host
        // from hanging the test; the clock isn't the wall's.
        let deadline = Instant::now() + Duration::from_secs(60);
        let until = |done: &dyn Fn() -> bool, what: &str| {
            while !done() {
                assert!(Instant::now() < deadline, "{what}");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        until(
            &|| unread.waiting() > BEHIND,
            "the one asleep never fell behind",
        );
        let reads = clock.reads();
        until(&|| clock.reads() > reads, "the program never waited");
        // Held while the one asleep might still read, however long that takes...
        std::thread::sleep(Duration::from_millis(50));
        assert!(!program.is_finished(), "the program went on before STALLED");
        assert_eq!(shared.lock().unwrap().clients.len(), 2, "let go too soon");
        // ...and not for ever: once it has read nothing for STALLED, it's let go.
        clock.advance(STALLED);
        program.join().unwrap();
        assert_eq!(
            heard.join().unwrap(),
            total,
            "the one awake heard all of it"
        );
        let shared = shared.lock().unwrap();
        let left: Vec<u64> = shared.clients.iter().map(|c| c.visit).collect();
        assert_eq!(left, [2], "the one asleep was let go");
    }
}
