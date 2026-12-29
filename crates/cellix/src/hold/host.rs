//! The host, on Unix: each program runs under a small process of its own, which owns the PTY
//! and a Unix socket and remembers recent output.

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};

use super::{Asked, Job, Stopped};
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
/// The first thing a host sends on every connection: the token its start made for it, kept in
/// its notes. A connection is taken for a host's only when it says the token expected, so a
/// socket replaced or linked at a host's path never gets its input or the word to stop (noend
/// final review, 2 and 3). A Cellix from before ignores it.
const IDENT: u8 = b'n';
/// From the host: that it takes its own quit's mark away once its program has ended
/// (`settle_own`). One from before doesn't say so, and a server waits to hear of its end.
const SETTLES: u8 = b'e';
/// How long a connection waits to be made and for its host to say who it is.
const IDENT_WAIT: Duration = Duration::from_secs(5);
/// The longest token a host says.
const IDENT_MOST: usize = 128;
/// The most a host's notes, or its agent's word, may hold.
const NOTES_MOST: u64 = 1 << 20;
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

fn frame(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(payload.len() + 5);
    frame.push(kind);
    frame.extend((payload.len() as u32).to_be_bytes());
    frame.extend(payload);
    frame
}

fn send_frame(stream: &mut impl Write, kind: u8, payload: &[u8]) -> io::Result<()> {
    stream.write_all(&frame(kind, payload))
}

/// The token a host says first, of `length` bytes, all of it by `deadline`: refused if what
/// comes first is anything else.
fn read_ident(
    stream: &mut UnixStream,
    length: usize,
    deadline: std::time::Instant,
) -> io::Result<Vec<u8>> {
    let mut head = [0; 5];
    read_by(stream, &mut head, deadline)?;
    let said = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if head[0] != IDENT || said != length || said > IDENT_MOST {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "what answered didn't say it's the host",
        ));
    }
    let mut id = vec![0; length];
    read_by(stream, &mut id, deadline)?;
    Ok(id)
}

/// Fills `buffer` from `stream` by `deadline`, however it comes.
fn read_by(
    stream: &mut UnixStream,
    mut buffer: &mut [u8],
    deadline: std::time::Instant,
) -> io::Result<()> {
    while !buffer.is_empty() {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "what answered didn't say who it is in time",
            ));
        }
        cellix_agent::route::wait_at_most(stream, Some(left))?;
        match stream.read(buffer) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(read) => buffer = &mut buffer[read..],
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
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

/// What's kept beside a host's socket: its job, and the token its start made for it. Notes from
/// before tokens have none.
#[derive(serde::Serialize, serde::Deserialize)]
struct Notes {
    #[serde(flatten)]
    job: Job,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
}

/// The notes beside `socket`, read as `read_plain` reads.
fn notes_of(socket: &Path) -> io::Result<Notes> {
    let bytes = read_plain(&socket.with_extension("json"), NOTES_MOST)?;
    serde_json::from_slice(&bytes).map_err(io::Error::from)
}

/// What the host at `socket` was told to run, and the process it runs it as. Whether that still
/// runs, and is that one, isn't said here.
pub fn held_program(socket: &Path) -> Option<(Job, u32)> {
    let job = notes_of(socket).ok()?.job;
    let pid = read_plain(&socket.with_extension("pid"), 32).ok()?;
    let pid = std::str::from_utf8(&pid).ok()?.trim().parse().ok()?;
    Some((job, pid))
}

/// The job of the launch `token` alone, from the notes beside `socket`: none where they're
/// another's by now.
pub(crate) fn job_of(socket: &Path, token: Option<&str>) -> Option<Job> {
    let bytes = read_plain(&socket.with_extension("json"), NOTES_MOST).ok()?;
    let whose = token_in(&bytes, socket).ok()?;
    let notes: Notes = serde_json::from_slice(&bytes).ok()?;
    (whose.as_deref() == token).then_some(notes.job)
}

/// The token the notes beside `socket` name: none only where they have no token at all, as
/// notes from before tokens have none. A token that's there but isn't one, `null` among them,
/// is refused, never taken for none.
pub(crate) fn token_of(socket: &Path) -> io::Result<Option<String>> {
    let bytes = read_plain(&socket.with_extension("json"), NOTES_MOST)?;
    token_in(&bytes, socket)
}

/// Whether what answers on `stream`, a connection just made to `socket`, says the token its notes
/// name, all of it within `wait`. It says nothing itself, and the connection ends here, as a host
/// sends what it holds after its token. A host from before tokens can't say who it is.
pub(crate) fn greets(mut stream: UnixStream, socket: &Path, wait: Duration) -> bool {
    let Ok(Some(id)) = token_of(socket) else {
        return false;
    };
    let deadline = std::time::Instant::now() + wait;
    let said = read_ident(&mut stream, id.len(), deadline);
    !id.is_empty() && said.is_ok_and(|said| said == id.as_bytes())
}

/// `token_of`, of notes already read.
fn token_in(bytes: &[u8], socket: &Path) -> io::Result<Option<String>> {
    let notes: serde_json::Value = serde_json::from_slice(bytes)?;
    let refused = |said: &str| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} {said}", socket.with_extension("json").display()),
        )
    };
    match notes
        .as_object()
        .ok_or_else(|| refused("aren't notes"))?
        .get("id")
    {
        None => Ok(None),
        Some(serde_json::Value::String(id)) => Ok(Some(id.clone())),
        Some(_) => Err(refused("name a token that isn't one")),
    }
}

/// Whether the notes beside `socket` are from a Cellix from before tokens: they have none.
pub fn left_by_earlier(socket: &Path) -> bool {
    matches!(token_of(socket), Ok(None))
}

/// What `left_running` calls a host whose notes can't be read: what it runs, and whose it is,
/// can't be told. It may be a current one, which the server holds by its own connection and
/// stops, so it's never said to run on (9502151b review, 1).
pub const UNREAD: &str = "unknown: its notes can't be read";

/// Whether what's at `socket` was left by an earlier Cellix, as its notes say: read once, they
/// are a whole job's, with no token. Nothing but the person closing its tab stops one. Notes
/// that can't be read, or that are no job's, as `{}`, say nothing either way, and aren't: they
/// had no token either, and were promised to run on (841266a5 review, 3).
pub fn said_earlier(socket: &Path) -> bool {
    let Ok(bytes) = read_plain(&socket.with_extension("json"), NOTES_MOST) else {
        return false;
    };
    serde_json::from_slice::<Job>(&bytes).is_ok() && matches!(token_in(&bytes, socket), Ok(None))
}

/// What's seen of a socket left by a Cellix from before tokens and of its folder, to tell
/// whether it may be joined without one.
struct Unproven {
    socket: bool,
    socket_owner: u32,
    folder: bool,
    folder_owner: u32,
    folder_mode: u32,
}

impl Unproven {
    fn of(socket: &Path, folder: &Path) -> Option<Self> {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};
        let at = std::fs::symlink_metadata(socket).ok()?;
        let around = std::fs::symlink_metadata(folder).ok()?;
        Some(Self {
            socket: at.file_type().is_socket(),
            socket_owner: at.uid(),
            folder: around.file_type().is_dir(),
            folder_owner: around.uid(),
            folder_mode: around.mode(),
        })
    }

    /// Whether `me` may join it without a token: a socket itself, never a link, of `me`'s, in
    /// a folder itself of `me`'s that nobody else can get into, as Cellix makes its hold
    /// folders.
    fn joins(&self, me: u32) -> bool {
        self.socket
            && self.socket_owner == me
            && self.folder
            && self.folder_owner == me
            && self.folder_mode & 0o077 == 0
    }
}

/// The plain file at `path`, read without waiting and without following a link: a FIFO there,
/// with nobody writing, held up a look at what runs for good (noend final review, 8). Anything
/// that isn't a plain file, or holds more than `most`, is refused.
pub(crate) fn read_plain(path: &Path, most: u64) -> io::Result<Vec<u8>> {
    let file = open_plain(path)?;
    let mut bytes = Vec::new();
    file.take(most + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > most {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is too long", path.display()),
        ));
    }
    Ok(bytes)
}

/// Open first, then check the file behind the descriptor.
pub(super) fn open_plain(path: &Path) -> io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} isn't a file", path.display()),
        ));
    }
    Ok(file)
}

/// Writes `bytes` to the plain file at `path`, made if it isn't there, without waiting and
/// without following a link: a FIFO at a host's pid, with nobody reading, held the host up
/// after its program had started (noend final review, 1).
pub(crate) fn write_plain(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} isn't a file", path.display()),
        ));
    }
    file.set_len(0)?;
    file.write_all(bytes)
}

/// Makes `folder` if it isn't there, and makes it private: only where it's this user's own all
/// the way down (`own_store`), never through a link, whose permissions were changed through it
/// (noend d7a28be9 review, 2).
pub(crate) fn ensure_private(folder: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    // Nothing is made below what isn't: where the folders that are there go through a link,
    // what's missing was made through it, before it was refused (9502151b review, store gaps).
    let mut there = folder;
    while std::fs::symlink_metadata(there).is_err()
        && let Some(parent) = there.parent()
    {
        there = parent;
    }
    // Only in the store: above where the cache starts is the person's, as their home is, link
    // or not, and a cache that isn't there yet is made as any program makes it. A folder
    // outside the cache, as a test's, is held to the rule from the folder it's in, once made.
    let cache = super::sessions_base();
    let start = cache.parent().and_then(Path::parent);
    let in_store = start.is_some_and(|start| folder.starts_with(start));
    let above = start.is_some_and(|start| start != there && start.starts_with(there));
    if in_store && !above && !own_store(there) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "{} isn't this user's own folder all the way from the cache",
                there.display()
            ),
        ));
    }
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)?;
    if !own_store(folder) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "{} isn't this user's own folder all the way from the cache",
                folder.display()
            ),
        ));
    }
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))
}

/// Whether `path` is a folder itself, never a link, of this user's.
fn a_folder_of_mine(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: geteuid only reads this process's user.
    let me = unsafe { libc::geteuid() };
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_dir() && m.uid() == me)
}

/// Whether `folder`, a workspace's hold folder or one in it, is this user's own all the way
/// down: every folder from where the cache starts to it is a folder itself, never a link, and
/// this user's. The one rule every look, join, start, mark and stopped record keeps. A link
/// anywhere on the way, at `cellix` as at the workspace's own folder, leads to another
/// workspace's, whose hosts are genuine and say their tokens, and its Stop then ended them
/// (noend d7a28be9 review, 2; 972979ce review, 5). Where the cache starts may be a link the
/// person made, as `~/.cache` on another disk; what it leads to must be theirs, or the
/// system's own shared temp folder. A folder outside the cache, as a test's, starts at the
/// folder it's in.
pub(crate) fn own_store(folder: &Path) -> bool {
    let cache = super::sessions_base();
    let cache = cache
        .parent()
        .and_then(Path::parent)
        .unwrap_or(Path::new(""));
    match folder.strip_prefix(cache) {
        Ok(below) if !cache.as_os_str().is_empty() => own_below(cache, below, true),
        _ => match (folder.parent(), folder.file_name()) {
            (Some(start), Some(name)) => own_below(start, Path::new(name), false),
            _ => false,
        },
    }
}

/// `own_store` from `start`, followed if `followed`, down through `below`.
fn own_below(start: &Path, below: &Path, followed: bool) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: geteuid only reads this process's user.
    let me = unsafe { libc::geteuid() };
    let seen = if followed {
        std::fs::metadata(start)
    } else {
        std::fs::symlink_metadata(start)
    };
    let shared = |m: &std::fs::Metadata| m.uid() == 0 && m.mode() & 0o1000 != 0;
    if !seen.is_ok_and(|m| m.is_dir() && (m.uid() == me || shared(&m))) {
        return false;
    }
    let mut at = start.to_path_buf();
    for part in below.components() {
        let std::path::Component::Normal(name) = part else {
            return false;
        };
        at.push(name);
        if !a_folder_of_mine(&at) {
            return false;
        }
    }
    true
}

/// Starts a host for `job`, and connects to it. `program` is Cellix itself.
pub fn start(program: &Path, folder: &Path, job: &Job) -> io::Result<Held> {
    start_within(program, folder, job, crate::server::START_MOST)
}

/// `start`, waiting `wait` for the host to answer. A start whose host may have run its program
/// says so (`launched`): the job may be running, and is never started again another way.
pub fn start_within(program: &Path, folder: &Path, job: &Job, wait: Duration) -> io::Result<Held> {
    start_named_within(program, folder, job, new_names(), wait)
}

/// The names a start tries, in turn.
fn new_names() -> impl Iterator<Item = String> {
    let id = std::process::id();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    std::iter::once(format!("{id}-{stamp}")).chain((1..).map(move |n| format!("{id}-{stamp}-{n}")))
}

/// `start`, at the first of `names` nobody has. A name is taken by making its lock, which only
/// one can make, before anything is written at it, and one with anything at it already is
/// passed over: two starts in one process can come to the same name, and the second wrote over
/// the first's notes and was handed the first's host (noend fixes' review, 1). The start keeps
/// that lock open until it knows how its host fared, and answers only for a host at a name
/// whose lock is still that one: a host that failed let go of the name while its start still
/// looked there, and the start reached another's host there, or took another's reservation away
/// (noend 259c30a9 review, 1).
#[doc(hidden)]
pub fn start_named(
    program: &Path,
    folder: &Path,
    job: &Job,
    names: impl IntoIterator<Item = String>,
) -> io::Result<Held> {
    start_named_within(program, folder, job, names, crate::server::START_MOST)
}

/// `start_named`, waiting `wait` for its host to answer.
#[doc(hidden)]
pub fn start_named_within(
    program: &Path,
    folder: &Path,
    job: &Job,
    names: impl IntoIterator<Item = String>,
    wait: Duration,
) -> io::Result<Held> {
    start_saying(program, folder, job, names, wait, |_, _| Ok(()))
}

/// `start_within`, telling `spawns` the socket and the token of what it starts just before it does,
/// so it's known of from its first moment (`ledger`). Refused there, nothing runs.
pub(crate) fn start_known(
    program: &Path,
    folder: &Path,
    job: &Job,
    wait: Duration,
    spawns: impl FnOnce(&Path, &str) -> io::Result<()>,
) -> io::Result<Held> {
    start_saying(program, folder, job, new_names(), wait, spawns)
}

fn start_saying(
    program: &Path,
    folder: &Path,
    job: &Job,
    names: impl IntoIterator<Item = String>,
    wait: Duration,
    spawns: impl FnOnce(&Path, &str) -> io::Result<()>,
) -> io::Result<Held> {
    ensure_private(folder)?;
    let id = cellix_agent::new_token()?;
    let reservation = reserve(folder, names, &id)?;
    let socket = reservation.socket.clone();
    let token = id.clone();
    let notes = socket.with_extension("json");
    // The program learns where it's held, so an agent's hooks can leave word of how to
    // resume it beside its socket.
    let mut job = job.clone();
    job.env
        .push(format!("{}={}", super::HELD_VAR, socket.display()));
    let notes_said = serde_json::to_vec(&Notes { job, id: Some(id) })?;
    let written = write_plain(&notes, &notes_said);
    // Apart from this window, its terminal and the app that runs it, so none of them ending
    // takes the program with it.
    let dir = folder.to_path_buf();
    let launched = written
        .and_then(|()| spawns(&socket, &token))
        .and_then(|()| {
            crate::apart::start_watched(
                program,
                &[OsStr::new("session-host"), socket.as_os_str()],
                &dir,
                "host",
            )
        });
    match launched {
        Ok((_, started)) => reach(reservation, &started, wait),
        // The launcher may have failed after its program had started, as when the word of
        // its pid went missing (noend d7a28be9 review, 3).
        Err(e) => Err(without_host(reservation, e)),
    }
}

/// The host started at `reservation`, once it answers. Waited for while it runs, as a client
/// waits for a server it started: a first start after an update, or one on a busy machine, took
/// past the 5 s it once had, and the agent failed with "No such file or directory", the socket
/// it hadn't made yet.
fn reach(
    reservation: Reservation,
    started: &crate::apart::Started,
    wait: Duration,
) -> io::Result<Held> {
    let began = std::time::Instant::now();
    loop {
        let failed = match reservation.connect() {
            Ok(held) => return Ok(held),
            Err(e) if e.kind() == io::ErrorKind::AddrInUse => {
                return Err(without_host(reservation, e));
            }
            Err(e) => e,
        };
        if started.running() == Some(false) {
            // Its socket may have come as it ended.
            return reservation.connect().map_err(|_| {
                let said = format!("the session's host ended as it started ({failed})");
                without_host(reservation, io::Error::other(said))
            });
        }
        if began.elapsed() > wait {
            let said = format!(
                "the session's host didn't start in {} s ({failed})",
                wait.as_secs()
            );
            return Err(without_host(reservation, io::Error::other(said)));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// How a start that never reached its host ended, with `error`. Only what proves nothing ran,
/// or can, gives `error` itself: the start holding its name's lock again, which no host then
/// holds or can take before the name is let go, and the lock saying nothing started. Any other
/// end may have run its program, or still may, as a host that hasn't answered, one paused
/// before it said a word, or a look at whether it runs that couldn't tell, and its start is
/// never run again in its place, which ran it twice (noend final review, 1; d7a28be9 review,
/// 3). Then the person is told so, and chooses. The name is let go only once the lock is held
/// again: its notes go first, so a host that comes after finds nothing to run.
fn without_host(reservation: Reservation, error: io::Error) -> io::Error {
    let claimed = reservation.claim();
    let launched = reservation.launched();
    // Its notes are what a host that comes after runs: only once they're seen gone, while
    // the lock is held, can nothing run. Left there, as where they couldn't be taken away,
    // a host that came later ran them (972979ce review, 3).
    if claimed && reservation.give_up() && launched == Some(false) {
        return error;
    }
    io::Error::other(Launched(format!(
        "{error}. Its program may be running, so it wasn't started again"
    )))
}

/// A start whose host failed once it had started the program, which ran, if only for a
/// moment: it's never to be started again in its place, as that would run it twice.
#[derive(Debug)]
struct Launched(String);

impl std::fmt::Display for Launched {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Launched {}

/// `error`, of something that failed once a start's program ran: it runs all the same, and is
/// never to be started again in its place.
pub(crate) fn ran(error: io::Error) -> io::Error {
    io::Error::other(Launched(error.to_string()))
}

/// A start's error of a program that may have run, as `start` gives one.
#[cfg(test)]
pub(crate) fn launched_for_test(said: &str) -> io::Error {
    io::Error::other(Launched(said.to_string()))
}

/// Whether `error`, from `start`, is of a program that ran though its host failed: one not to
/// be started again in its place.
pub fn launched(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|inner| inner.is::<Launched>())
}

/// How many names a start tries before it gives up.
const NAMES_TRIED: usize = 64;

/// A name a start took: the lock it made there, held open until the start is over, so the
/// lock at the name is known for this one. Nothing else makes one there while it's there, and
/// none made in its place can be taken for it while it's open.
struct Reservation {
    socket: PathBuf,
    lock: Locked,
    /// The token its host says on every connection.
    id: String,
}

impl Reservation {
    /// Whether the lock at the name is still this start's.
    fn ours(&self) -> bool {
        use std::os::unix::fs::MetadataExt;
        let own = self.lock.metadata().ok().map(|m| (m.dev(), m.ino()));
        own.is_some() && file_of(&self.socket.with_extension(LOCK)) == own
    }

    /// A connection to the host at the name, while the name is this start's: one made once it
    /// was another's is let go. `AddrInUse` says it's another's.
    fn connect(&self) -> io::Result<Held> {
        let another = || {
            io::Error::new(
                io::ErrorKind::AddrInUse,
                format!(
                    "the session's host ended as it started, and {} is another's",
                    self.socket.display()
                ),
            )
        };
        if !self.ours() {
            return Err(another());
        }
        let held = Held::connect_as(&self.socket, Some(&self.id))?;
        if !self.ours() {
            return Err(another());
        }
        Ok(held)
    }

    /// Whether the host said in the lock that it may have started the program, if the lock can
    /// be read whole: one that can't, or that holds anything but the host's whole lines, says
    /// nothing either way. A word written in part ran into the mark after it, and no line was
    /// the mark (9502151b review, lock).
    fn launched(&self) -> Option<bool> {
        use std::os::unix::fs::FileExt;
        let mut text = [0; 128];
        let read = self.lock.read_at(&mut text, 0).ok()?;
        if u64::try_from(read).ok()? != self.lock.metadata().ok()?.len() {
            return None;
        }
        said_launched(std::str::from_utf8(&text[..read]).ok()?)
    }

    /// Takes the name's lock again, without waiting: only while no host holds it, and while
    /// the lock there is still this one.
    fn claim(&self) -> bool {
        // SAFETY: a lock on the descriptor this owns; it goes with it.
        let free = unsafe { libc::flock(self.lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        free == 0 && self.ours()
    }

    /// Lets go of the name, which came to nothing: its notes and what's beside them, then its
    /// lock, once no host holds that and while it's still this one. A socket there is left as
    /// it is, to the rules a look at what runs keeps. Says whether its notes are seen gone,
    /// so that nothing that comes after can run them: anything less, as notes that couldn't
    /// be taken away, says nothing of the kind.
    fn give_up(self) -> bool {
        // SAFETY: a lock on the descriptor this owns; it goes with it.
        let free = unsafe { libc::flock(self.lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if free != 0 || !self.ours() || something_at(&self.socket) {
            return false;
        }
        for extension in BESIDE {
            let _ = std::fs::remove_file(self.socket.with_extension(extension));
        }
        let gone = !something_at(&self.socket.with_extension("json"));
        if self.ours() {
            let _ = std::fs::remove_file(self.socket.with_extension(LOCK));
        }
        gone
    }
}

/// What a host writes on a line of its lock before it starts its program, and takes back only
/// if the program couldn't be started.
const LAUNCHED: &str = "launched";

/// What a lock's `text` says of the program: started (`Some(true)`), or not (`Some(false)`)
/// only where every line is whole and one the host writes, the socket it bound first, then the
/// mark. Anything else says nothing.
fn said_launched(text: &str) -> Option<bool> {
    if text.is_empty() {
        return Some(false);
    }
    let mut launched = false;
    for (at, line) in text.strip_suffix('\n')?.split('\n').enumerate() {
        let bound = line
            .split_once(' ')
            .is_some_and(|(dev, ino)| dev.parse::<u64>().is_ok() && ino.parse::<u64>().is_ok());
        match line {
            LAUNCHED if !launched => launched = true,
            _ if at == 0 && bound => {}
            _ => return None,
        }
    }
    Some(launched)
}

/// Whether anything is at `path`, or can't be told: only what's seen not to be there isn't.
fn something_at(path: &Path) -> bool {
    !std::fs::symlink_metadata(path).is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
}

/// The first of `names` that's free in `folder`, taken: its lock is made there, which only one
/// can make. A name with a socket or notes at it, from a Cellix before names were locked or a
/// start that never finished, or one where that can't be told, is passed over and left as it
/// is.
fn reserve(
    folder: &Path,
    names: impl IntoIterator<Item = String>,
    id: &str,
) -> io::Result<Reservation> {
    for name in names.into_iter().take(NAMES_TRIED) {
        let socket = folder.join(format!("{name}.sock"));
        let lock = match make_lock(&socket.with_extension(LOCK)) {
            Ok(lock) => lock,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let used = ["sock", "json"]
            .iter()
            .any(|extension| something_at(&socket.with_extension(extension)))
            || kept_at(&folder.join(super::STOPPED), &name);
        let reservation = Reservation {
            socket,
            lock: Locked(lock),
            id: id.to_string(),
        };
        if used {
            // Only the lock: what's beside it is another's.
            if reservation.ours() {
                let _ = std::fs::remove_file(reservation.socket.with_extension(LOCK));
            }
            continue;
        }
        return Ok(reservation);
    }
    Err(io::Error::new(
        io::ErrorKind::AddrInUse,
        format!("no name was free in {}", folder.display()),
    ))
}

/// Whether anything of a stopped record is in `aside` under `name`, or can't be told: its notes,
/// or only a mark or a side file that a quit or a clean-up cut short left. An agent given that
/// name couldn't be kept by a later quit, which then left it running (codex-review on #360, 2).
fn kept_at(aside: &Path, name: &str) -> bool {
    let mut entries = match std::fs::read_dir(aside) {
        Ok(entries) => entries,
        Err(e) => return e.kind() != io::ErrorKind::NotFound,
    };
    entries.any(|entry| {
        entry.map_or(true, |entry| {
            let file = entry.file_name();
            let rest = file.as_encoded_bytes().strip_prefix(name.as_bytes());
            rest.is_some_and(|rest| rest.starts_with(b"."))
        })
    })
}

/// Makes the lock at `path`, which must not be there yet: a name's, taken.
fn make_lock(path: &Path) -> io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
}

/// The sessions left running for a project, with what each is called.
pub fn left_running(folder: &Path) -> Vec<(String, PathBuf)> {
    let mut found = Vec::new();
    if !own_store(folder) {
        return found;
    }
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "sock") {
            continue;
        }
        // Never through a link, which leads to another's host: that workspace's Stop then
        // ended it (noend final review, 3). Left as it is.
        if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
            continue;
        }
        let seen = file_of(&path);
        if !answers(&path) {
            // Its host is gone without finishing, as when the machine restarted, so what it
            // held is put aside to be offered again. A job that can't be read is forgotten.
            // Only once that's known: the lock its host holds while it lives is free, which
            // the system does only as the host ends, and says it bound this very socket. A
            // refused connect isn't (macOS refuses one when the backlog is full), nor is its
            // program's having ended (a host waits for someone to see that), nor a free lock
            // alone: a host whose bind failed leaves one beside a socket that's another's. So
            // a socket with no lock, from a Cellix before 0.39.0, is left as it is: taking a
            // live host's socket away leaves its program with no one to reach it. One that
            // isn't a socket at all reaches nobody, and is taken away under a lock made for
            // it. The lock is held until the entry is gone, so no host starts at its name
            // meanwhile, and one that can't be told, such as a lock that isn't a file, leaves
            // the entry alone.
            let lock = path.with_extension(LOCK);
            let held = match std::fs::symlink_metadata(&lock) {
                Ok(_) => open_lock(&lock)
                    .and_then(|file| locked(file, &lock))
                    .filter(|file| seen.is_some() && bound_by(file) == seen),
                Err(e) if e.kind() == io::ErrorKind::NotFound && !a_socket(&path) => {
                    make_lock(&lock).ok().and_then(|file| locked(file, &lock))
                }
                Err(_) => None,
            };
            // Taken away only once what it held is aside: else the next look tries again, where
            // taken away, the notes left were in neither list (Codex's 68ef337a review, 9).
            if held.is_some() && file_of(&path) == seen && put_aside(&path, true) {
                let _ = std::fs::remove_file(&path);
                let _ = std::fs::remove_file(&lock);
            }
            continue;
        }
        // One whose notes can't be read runs all the same, and is listed as unknown, never
        // passed over: a look that skipped it asked nobody about it (972979ce review, 1).
        match notes_of(&path) {
            Ok(notes) => found.push((notes.job.name, path)),
            Err(_) => found.push((UNREAD.to_string(), path)),
        }
    }
    found.sort();
    found
}

/// What `look_running` saw in a project's sessions folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// The hosts that answered, by what each runs, as `left_running` lists them.
    pub running: Vec<(String, PathBuf)>,
    /// What's there and didn't answer, by name where its notes say: a host that's busy, or
    /// one that ended. Left as it is.
    pub silent: Vec<(String, PathBuf)>,
    /// Whether the folder could be read whole: false where it isn't this user's own all the
    /// way down, or couldn't be listed, so what runs there can't all be told.
    pub whole: bool,
}

/// What runs in a project's sessions folder, looked at without changing anything: nothing is
/// put aside nor taken away, as `left_running` does for an entry whose host is gone. A look
/// that only lists, as `cellix server ls`, `stop` and `restart` take, never decides that a
/// host which didn't answer has ended: it may only be busy (#132; orphans review, 1).
pub fn look_running(folder: &Path) -> Look {
    let mut look = Look::default();
    // No folder: nothing ever ran there, and that's all of it.
    if std::fs::symlink_metadata(folder).is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
        look.whole = true;
        return look;
    }
    if !own_store(folder) {
        return look;
    }
    let Ok(entries) = std::fs::read_dir(folder) else {
        return look;
    };
    look.whole = true;
    for entry in entries {
        let Ok(entry) = entry else {
            look.whole = false;
            continue;
        };
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "sock") {
            continue;
        }
        if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
            continue;
        }
        let named = notes_of(&path).map(|notes| super::shown(&notes.job.name));
        if answers(&path) {
            look.running
                .push((named.unwrap_or_else(|_| UNREAD.to_string()), path));
        } else {
            let file = path.file_stem().map(|s| s.to_string_lossy().into_owned());
            look.silent
                .push((named.ok().or(file).unwrap_or_default(), path));
        }
    }
    look.running.sort();
    look.silent.sort();
    look
}

/// The lock a host holds on its name while it lives, beside its socket.
const LOCK: &str = "lock";

/// Whether what's at `path` is a socket, or can't be looked at: only what's seen not to be one
/// is taken for a placeholder.
fn a_socket(path: &Path) -> bool {
    use std::os::unix::fs::FileTypeExt;
    std::fs::symlink_metadata(path)
        .ok()
        .is_none_or(|m| m.file_type().is_socket())
}

/// The lock file at `path`, opened: only a plain file, never one a link leads to, and never
/// waiting, as opening a FIFO with no writer does, which held up the broker's look for good
/// (noend fixes' review, 4).
fn open_lock(path: &Path) -> Option<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)
        .ok()?;
    file.metadata().ok()?.is_file().then_some(file)
}

/// The socket a host's lock says it bound, as (device, inode), on its first line: written once
/// it had, so a lock with nothing in it, or another socket, is from a host whose bind failed.
fn bound_by(lock: &std::fs::File) -> Option<(u64, u64)> {
    use std::os::unix::fs::FileExt;
    let mut text = [0; 128];
    let read = lock.read_at(&mut text, 0).ok()?;
    let text = std::str::from_utf8(&text[..read]).ok()?;
    let (dev, ino) = text.lines().next()?.trim().split_once(' ')?;
    Some((dev.parse().ok()?, ino.parse().ok()?))
}

/// A lock's file, unlocked as it's let go of: closed alone, it stays locked while a process being
/// started here has it open still, and the next look takes an ended host for a living one. A host
/// that's killed can't say so; the system lets go of its lock.
#[derive(Debug)]
pub(crate) struct Locked(pub(crate) std::fs::File);

impl std::ops::Deref for Locked {
    type Target = std::fs::File;

    fn deref(&self) -> &std::fs::File {
        &self.0
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// `file`, once it holds the exclusive lock on itself and is still the file at `path`: one
/// taken away and made again meanwhile is another's.
fn locked(file: std::fs::File, path: &Path) -> Option<Locked> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::MetadataExt;
    // SAFETY: a lock on a descriptor this function owns; it goes with the descriptor.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return None;
    }
    let own = file.metadata().ok().map(|m| (m.dev(), m.ino()));
    let file = Locked(file);
    (own.is_some() && file_of(path) == own).then_some(file)
}

/// Takes `socket`'s name for this host, for as long as it runs: nothing else here touches the
/// files of a name whose lock is held. Closed on exec, so the program never holds it.
fn take_name(socket: &Path) -> io::Result<Locked> {
    use std::os::unix::fs::OpenOptionsExt;
    let path = socket.with_extension(LOCK);
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(&path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} isn't a file", path.display()),
        ));
    }
    locked(file, &path).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::AddrInUse,
            format!("{} is held", path.display()),
        )
    })
}

/// This host's lock on its name, held until it exits.
static NAME: std::sync::OnceLock<Locked> = std::sync::OnceLock::new();

/// The files a host keeps beside its socket, by extension.
const BESIDE: [&str; 8] = [
    "json",
    "log",
    "agent",
    "pid",
    TEST_NAME,
    super::ROLE,
    super::UNDER,
    super::LEAD,
];

/// Beside a host a test started, the test's name, from what its test helpers set in
/// [`TEST_NAME_VAR`] on what they start: a host a test left running says which one in the
/// guard's log (`harness/reap.py`), where only the folder it held said anything.
const TEST_NAME: &str = "test";
const TEST_NAME_VAR: &str = "CELLIX_TEST_NAME";

/// Moves what a host left beside its socket into the stopped folder, and says whether all of
/// it got there. What can't be moved stays where it is: taken away, it was lost, and a move
/// went on without what resumes it (9502151b review, 5). A `dead` host's notes that are gone
/// or say nothing resume nothing, and the rest goes; a live one's are never taken away, and
/// nothing is kept, as nothing would resume it: one whose notes proved it but said nothing of
/// what it runs was stopped to move with nothing kept (Codex's 68ef337a review, 2). Notes
/// that can't be read now, as for a moment, are no proof of that, and leave all as it is.
/// The notes go last, and only once all else has: where anything can't, what went is put
/// back, so the next look finds them beside the rest still. Moved first, a failure after
/// them left the rest with nothing that proved it, and the next look took it away (Codex's
/// 0efc280e review, 8).
fn put_aside(socket: &Path, dead: bool) -> bool {
    let (Some(folder), Some(name)) = (socket.parent(), socket.file_name()) else {
        return false;
    };
    let aside = folder.join(super::STOPPED);
    let kept = aside.join(name);
    if let Err(e) = notes_of(socket) {
        let said_nothing = matches!(
            e.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
        );
        // Gone already as a move of it from an earlier Cellix stopped short: the rest follows.
        let gone_ahead = e.kind() == io::ErrorKind::NotFound
            && own_store(&aside)
            && something_at(&kept.with_extension("json"));
        if !dead || !said_nothing {
            return false;
        }
        if !gone_ahead {
            for extension in BESIDE {
                let _ = std::fs::remove_file(socket.with_extension(extension));
            }
            return true;
        }
    }
    if ensure_private(&aside).is_err() {
        return false;
    }
    let mut moved = Vec::new();
    let order = (BESIDE.iter())
        .filter(|e| **e != "json")
        .chain(std::iter::once(&"json"));
    for extension in order {
        let from = socket.with_extension(extension);
        let to = kept.with_extension(extension);
        if !something_at(&from) {
            continue;
        }
        if std::fs::rename(&from, &to).is_err() {
            for (from, to) in moved {
                let _ = std::fs::rename(to, from);
            }
            return false;
        }
        moved.push((from, to));
    }
    true
}

/// Keeps a running session's job, log and agent's session id aside, as a host that died
/// leaves them, before Stop and Quit ends it: the next Cellix here then offers to resume it
/// as it does after a restart. Marked as stopped by quitting. The host, ending, takes away
/// only what's left beside its socket. Says whether it's all kept: where it isn't, what was
/// moved is put back, and nothing should stop it (9502151b review, 5).
pub fn keep_to_resume(socket: &Path) -> Result<(), String> {
    let (Some(folder), Some(name)) = (socket.parent(), socket.file_name()) else {
        return Err(format!("couldn't find the folder of {}", socket.display()));
    };
    if !own_store(folder) {
        return Err(format!(
            "{} isn't a folder of this user's own",
            folder.display()
        ));
    }
    // Notes that say nothing of what it runs keep nothing, and nothing aside is brought back
    // for them: what's aside at that name is another's to bring back.
    if notes_of(socket).is_err() {
        let notes = socket.with_extension("json");
        return Err(format!("couldn't read {}", notes.display()));
    }
    if !put_aside(socket, false) {
        bring_back(socket);
        let aside = folder.join(super::STOPPED);
        return Err(format!("couldn't write in {}", aside.display()));
    }
    let kept = folder
        .join(super::STOPPED)
        .join(name)
        .with_extension("json");
    if kept.exists() {
        let _ = std::fs::write(kept.with_extension(super::QUIT), "");
    }
    Ok(())
}

/// A new file beside `path` that says `words`, to be put in its place whole: under a name of its
/// own each time. One fixed name could be another's file, or, after a crash, a second name of the
/// mark itself, which the next words were then written into (codex-review on #360, 3).
fn scratch(path: &Path, words: &[u8]) -> io::Result<PathBuf> {
    use std::os::unix::fs::OpenOptionsExt;
    let making = path.with_extension(format!("{}.making", cellix_agent::new_token()?));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&making)?;
    file.write_all(words).inspect_err(|_| {
        let _ = std::fs::remove_file(&making);
    })?;
    Ok(making)
}

/// Makes the file `path`, saying `words`, whole or not at all, and never over one that's there.
fn place_new(path: &Path, words: &[u8]) -> io::Result<()> {
    let making = scratch(path, words)?;
    let made = std::fs::hard_link(&making, path);
    let _ = std::fs::remove_file(&making);
    made
}

/// `keep_to_resume`, for Stop and Quit, before the host that said `id` is told to stop: the
/// record is marked first as what may still run here (`UNSURE`), by the name of its `launch`,
/// and the mark is read back, `wrote` having been called between. Unmarked, one the word to stop
/// didn't reach was offered to resume beside the agent that ran on (#360). The host takes the
/// mark away as its program ends (`settle_own`).
///
/// Only its own notes are kept, by their token, and nothing that's aside at that name already is
/// written over but by the same launch: a stale connection kept another host's notes as its own,
/// and a name given out again took an earlier record with it (codex-review on #360, 2). Its own
/// earlier record, as of an agent joined again, stays as it is, with a newer word of what
/// resumes it.
fn keep_to_quit(
    socket: &Path,
    id: Option<&str>,
    launch: &str,
    wrote: impl FnOnce(&Path),
) -> Result<(), String> {
    let (Some(folder), Some(name)) = (socket.parent(), socket.file_name()) else {
        return Err(format!("couldn't find the folder of {}", socket.display()));
    };
    let aside = folder.join(super::STOPPED);
    if !own_store(folder) || ensure_private(&aside).is_err() {
        return Err(format!("couldn't write in {}", aside.display()));
    }
    let notes = socket.with_extension("json");
    match token_of(socket) {
        Err(_) => return Err(format!("couldn't read {}", notes.display())),
        Ok(live) if live.as_deref() != id => {
            return Err(format!(
                "found another session's notes in {}",
                notes.display()
            ));
        }
        Ok(_) => {}
    }
    let kept = aside.join(name);
    let anothers = || {
        format!(
            "couldn't write in {}: what's there at its name isn't known to be its own",
            aside.display()
        )
    };
    let earlier = something_at(&kept.with_extension("json"));
    let own = if earlier {
        id.is_some() && token_of(&kept).is_ok_and(|token| token.as_deref() == id)
    } else {
        !(BESIDE.iter().chain([&super::CLAIMED]))
            .any(|extension| something_at(&kept.with_extension(extension)))
    };
    let mark = kept.with_extension(super::UNSURE);
    let ours = Asked::Quit(launch.to_string());
    let said = Asked::at(&mark);
    let markable = match &said {
        None => true,
        // Its own, joined again since: only that move's end, seen, settles it.
        Some(Asked::Move) => earlier,
        Some(said) => *said == ours,
    };
    if !own || !markable {
        return Err(anothers());
    }
    if said.is_none() {
        if place_new(&mark, format!("quit {launch}").as_bytes()).is_err() {
            return Err(format!("couldn't mark its record in {}", aside.display()));
        }
        wrote(&mark);
        // Gone meanwhile proves no end by itself, so its notes stay where they are.
        if Asked::at(&mark) != Some(ours) {
            quit_ended(socket, launch);
            return Err(format!(
                "couldn't read back the mark on its record in {}",
                aside.display()
            ));
        }
    }
    let kept = if earlier {
        freshen(socket, &kept).map_err(|_| format!("couldn't write in {}", aside.display()))
    } else {
        keep_to_resume(socket)
    };
    if kept.is_err() && said.is_none() {
        quit_ended(socket, launch);
    }
    kept
}

/// Gives the record `kept` aside of the agent at `socket` the word beside that socket of what
/// resumes it now, whole or not at all, and says a quit stopped it.
fn freshen(socket: &Path, kept: &Path) -> io::Result<()> {
    match read_plain(&socket.with_extension("agent"), NOTES_MOST) {
        Ok(word) => {
            let making = scratch(kept, &word)?;
            std::fs::rename(&making, kept.with_extension("agent")).inspect_err(|_| {
                let _ = std::fs::remove_file(&making);
            })?;
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    write_plain(&kept.with_extension(super::QUIT), b"")
}

/// Takes away the mark a quit of `launch` left, whose program is proven to have ended: only one
/// read to be that, never another launch's at that name, a move's, or one that can't be read; nor
/// one beside another launch's record, whose own end this doesn't prove.
fn quit_ended(socket: &Path, launch: &str) {
    if let Ok(kept) = kept_aside(socket) {
        let mark = kept.with_extension(super::UNSURE);
        if Asked::at(&mark) == Some(Asked::Quit(launch.to_string())) && no_others(&kept, launch) {
            let _ = std::fs::remove_file(mark);
        }
    }
}

/// Whether the record `kept` aside is the one of `launch`, or none is there yet.
fn no_others(kept: &Path, launch: &str) -> bool {
    match token_of(kept) {
        Ok(Some(id)) => id == launch,
        // One from before tokens, which the mark's name for its connection alone tells.
        Ok(None) => launch.starts_with('-'),
        Err(e) => e.kind() == io::ErrorKind::NotFound,
    }
}

/// Whether the host of `launch` at `socket` is known to be gone and its record put aside to be
/// resumed: a look that held that host's own lock did so (`left_running`), taking the socket and
/// then the lock away last. That doesn't prove its program ended, only that nothing holds it here
/// any more. One marked as what may still run isn't that.
pub(crate) fn left_aside(socket: &Path, launch: &str) -> bool {
    let Ok(kept) = kept_aside(socket) else {
        return false;
    };
    !something_at(&socket.with_extension(LOCK))
        && !something_at(socket)
        && !something_at(&kept.with_extension(super::UNSURE))
        && token_of(&kept).is_ok_and(|id| id.as_deref() == Some(launch))
}

/// How the record of an agent a quit told to stop stands.
#[derive(Clone, Copy, PartialEq)]
enum Standing {
    /// Marked by that quit as what may still run.
    Asked,
    /// Its mark is gone and it's there: only its own end, proven, does that.
    Settled,
    /// It was closed or resumed.
    Gone,
    /// It can't be told now, or its mark and its notes disagree: nobody is told to stop.
    Unclear,
}

/// How the record of `launch` beside `socket` stands: its mark and its notes must both name it.
fn standing(socket: &Path, launch: &str) -> Standing {
    let Ok(kept) = kept_aside(socket) else {
        return Standing::Unclear;
    };
    // The mark first: a record that's forgotten loses its notes before its mark.
    let asked = Asked::at(&kept.with_extension(super::UNSURE));
    let own = match token_of(&kept) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            // Taken for a moment, to be looked at again.
            return match something_at(&kept.with_extension(super::CLAIMED)) {
                true => Standing::Unclear,
                false => Standing::Gone,
            };
        }
        token => token.is_ok_and(|id| id.as_deref() == Some(launch)),
    };
    match asked {
        None if own => Standing::Settled,
        Some(Asked::Quit(said)) if own && said == launch => Standing::Asked,
        _ => Standing::Unclear,
    }
}

/// What has come of telling an agent to stop again (`stop_again`).
#[derive(Default)]
pub(crate) struct Again {
    /// When it was first due to be told again.
    asked: std::sync::OnceLock<std::time::Instant>,
    /// Whether the word was sent again, whatever was heard after.
    told: AtomicBool,
    /// Whether it was known to run as it was told again.
    ran_on: AtomicBool,
    /// Whether it's proven to have ended: heard, or settled by its host.
    over: AtomicBool,
}

impl Again {
    pub(crate) fn told(&self) -> bool {
        self.told.load(Ordering::SeqCst)
    }

    pub(crate) fn ran_on(&self) -> bool {
        self.ran_on.load(Ordering::SeqCst)
    }

    pub(crate) fn over(&self) -> bool {
        self.over.load(Ordering::SeqCst)
    }

    /// Whether it has had its time to end since it was due, and isn't known to have.
    pub(crate) fn silent(&self) -> bool {
        !self.over() && (self.asked.get()).is_some_and(|at| at.elapsed() > STOP_GRACE + SETTLING)
    }
}

/// What a host needs beside `STOP_GRACE` to have settled its record, once its program ended.
const SETTLING: Duration = Duration::from_secs(1);
/// How long a host's kept output may take to come before it's told to stop all the same.
const CAUGHT_UP: Duration = Duration::from_secs(10);

/// Tells the agent `name`, which a quit of `launch` told to stop at `socket` and isn't known to
/// have reached, to stop again, on a thread of its own, until it's proven to have ended or its
/// record is gone: a word that was written may never have been read (codex-review on #360, 1).
/// Only while the record, its mark and the host all name that launch, and `going` is held, which
/// hears what comes of it; what can't be read for a moment is looked at again. The quit's own
/// word has its time first. Says whether that thread runs.
pub(crate) fn stop_again(
    socket: PathBuf,
    launch: String,
    name: String,
    going: std::sync::Weak<Again>,
) -> bool {
    let telling = move || tell_again(&socket, &launch, &name, &going, || {});
    std::thread::Builder::new().spawn(telling).is_ok()
}

/// `stop_again`, on this thread, `joined` being called just before it's looked at whether the
/// word may be sent.
fn tell_again(
    socket: &Path,
    launch: &str,
    name: &str,
    going: &std::sync::Weak<Again>,
    joined: impl Fn(),
) {
    let young = || {
        let mark = kept_aside(socket).map(|kept| kept.with_extension(super::UNSURE));
        let made = mark.and_then(|mark| std::fs::symlink_metadata(mark)?.modified());
        let age = made.ok().and_then(|made| made.elapsed().ok());
        age.is_some_and(|age| age < STOP_GRACE + SETTLING)
    };
    let mut gone = false;
    loop {
        let stands = standing(socket, launch);
        let mut due = false;
        {
            let Some(again) = going.upgrade() else {
                return;
            };
            match stands {
                Standing::Settled => {
                    again.over.store(true, Ordering::SeqCst);
                    return;
                }
                // Twice, as it's renamed for a moment where it's looked at to be resumed.
                Standing::Gone if gone => return,
                Standing::Asked if young() => {}
                Standing::Asked => {
                    due = true;
                    let _ = again.asked.set(std::time::Instant::now());
                }
                Standing::Gone | Standing::Unclear => {}
            }
        }
        gone = stands == Standing::Gone;
        if due && something_at(socket) && heard_to_end(socket, launch, name, going, &joined) {
            quit_ended(socket, launch);
            if let Some(again) = going.upgrade() {
                again.over.store(true, Ordering::SeqCst);
            }
            return;
        }
        std::thread::sleep(match stands {
            Standing::Asked if !due => Duration::from_millis(100),
            _ => Duration::from_secs(1),
        });
    }
}

/// Lets go of a program's output as it comes: queued for nobody, a busy one's filled the memory
/// (codex-review on #360).
struct Discards;

impl super::Sink for Discards {
    fn put(&self, _: Vec<u8>) -> bool {
        true
    }
}

/// Joins the host of `launch` and tells it to stop its agent, unless that had ended already:
/// says whether it was heard to have ended, before or after. Lets the host go once nobody holds
/// `going`, however long it stays without a word.
fn heard_to_end(
    socket: &Path,
    launch: &str,
    name: &str,
    going: &std::sync::Weak<Again>,
    joined: &impl Fn(),
) -> bool {
    let Ok(held) = Held::connect_as(socket, Some(launch)) else {
        return false;
    };
    let closed = Arc::new(AtomicBool::new(false));
    let closing = closed.clone();
    if (held.listen(Discards, move || closing.store(true, Ordering::SeqCst))).is_err() {
        return false;
    }
    // A host says that its program had ended right after what it kept and `SETTLES`, however
    // long all that takes: before then it isn't known whether it runs.
    let began = std::time::Instant::now();
    let caught_up = || held.settles.load(Ordering::SeqCst);
    while !closed.load(Ordering::SeqCst)
        && !caught_up()
        && began.elapsed() < CAUGHT_UP
        && going.strong_count() > 0
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    for _ in 0..10 {
        if held.program_ended() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    // Gone before it could be told: it's looked for again.
    if closed.load(Ordering::SeqCst) {
        return held.program_ended();
    }
    joined();
    // Once more, as its host may have settled it meanwhile, or the person closed it.
    let may = standing(socket, launch) == Standing::Asked;
    let Some(again) = going.upgrade().filter(|_| may) else {
        let _ = held.stream.shutdown(std::net::Shutdown::Both);
        return false;
    };
    let running = caught_up() && program_runs(socket);
    if held.program_ended() {
        return true;
    }
    again.told.store(true, Ordering::SeqCst);
    if running {
        again.ran_on.store(true, Ordering::SeqCst);
    }
    drop(again);
    held.stop(name);
    // Until the host lets go, or nobody here waits for it any more.
    while !closed.load(Ordering::SeqCst) {
        if going.strong_count() == 0 {
            let _ = held.stream.shutdown(std::net::Shutdown::Both);
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    held.program_ended()
}

/// Whether the program whose number is kept with the record of `socket`, or beside it, is there.
fn program_runs(socket: &Path) -> bool {
    let kept = kept_aside(socket).map(|kept| kept.with_extension("pid"));
    let said = (kept.and_then(|kept| read_plain(&kept, 32)))
        .or_else(|_| read_plain(&socket.with_extension("pid"), 32));
    let pid = said.ok().and_then(|said| String::from_utf8(said).ok());
    let pid = pid.and_then(|pid| pid.trim().parse::<i32>().ok());
    // SAFETY: signal 0 only asks whether it's there.
    pid.is_some_and(|pid| pid > 0 && unsafe { libc::kill(pid, 0) } == 0)
}

/// `keep_to_resume`, for a move to `machine`: the record is marked first as what may still run
/// here (`UNSURE`) and as moving there (`MOVING`), and both marks are read back, before
/// anything is kept aside where a Cellix would find it. Kept aside first, a Cellix that looked
/// before they were written, or once this one was killed meanwhile, offered it to resume as
/// though nothing ran anywhere (Codex's 0efc280e review, 5). Each goes only on proof: the first
/// once its end is seen here (`seen_ended`), the second once the other side refuses it.
pub fn keep_to_move(socket: &Path, machine: &str) -> Result<(), String> {
    let (Some(folder), Some(name)) = (socket.parent(), socket.file_name()) else {
        return Err(format!("couldn't find the folder of {}", socket.display()));
    };
    let aside = folder.join(super::STOPPED);
    if !own_store(folder) || ensure_private(&aside).is_err() {
        return Err(format!("couldn't write in {}", aside.display()));
    }
    let kept = aside.join(name);
    let unsure = kept.with_extension(super::UNSURE);
    let moving = kept.with_extension(super::MOVING);
    // One whose earlier move or stop left anything aside isn't moved again: that may still be
    // unsettled, and a retry that failed took the earlier marks with it (Codex's 7a1f2d18
    // review, 3).
    let earlier = ["json", super::UNSURE, super::MOVING]
        .iter()
        .any(|extension| something_at(&kept.with_extension(extension)));
    if earlier {
        return Err(format!(
            "found an earlier move of it still unsettled in {}",
            aside.display()
        ));
    }
    let marked = write_plain(&unsure, b"").is_ok()
        && write_plain(&moving, machine.as_bytes()).is_ok()
        && read_plain(&unsure, 128).is_ok()
        && read_plain(&moving, 1024).is_ok_and(|m| m == machine.as_bytes());
    let unmark = || {
        let _ = std::fs::remove_file(&unsure);
        let _ = std::fs::remove_file(&moving);
    };
    if !marked {
        unmark();
        return Err(format!("couldn't mark its record in {}", aside.display()));
    }
    if let Err(why) = keep_to_resume(socket) {
        unmark();
        return Err(why);
    }
    Ok(())
}

/// Takes the mark that the agent at `socket` may still run here away, a move's or its own
/// quit's, once `launch` is seen to have ended. Another launch's quit's stays, and so does one
/// that can't be read, which may be another's (codex-review on #360, 3).
pub(crate) fn seen_ended(socket: &Path, launch: &str) {
    if let Ok(kept) = kept_aside(socket) {
        let mark = kept.with_extension(super::UNSURE);
        match Asked::at(&mark) {
            Some(Asked::Move) if no_others(&kept, launch) => {
                let _ = std::fs::remove_file(mark);
            }
            Some(Asked::Quit(_)) => quit_ended(socket, launch),
            Some(Asked::Move | Asked::Unknown) | None => {}
        }
    }
}

/// Held while one move of the agent at `socket` goes on, from this Cellix or another, and
/// taken away as it ends: another move of it is refused meanwhile. Two at once each stopped
/// it, and each sent its conversation (Codex's 68ef337a review, 4).
#[derive(Debug)]
pub struct Moving {
    _held: Locked,
    path: PathBuf,
}

impl Drop for Moving {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// A move of the agent at `socket`, claimed: none while another holds it.
pub fn claim_move(socket: &Path) -> Option<Moving> {
    use std::os::unix::fs::OpenOptionsExt;
    let path = socket.with_extension(MOVE);
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(&path)
        .ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    Some(Moving {
        _held: locked(file, &path)?,
        path,
    })
}

/// What marks a move of a host's agent under way, beside its socket.
const MOVE: &str = "move";

/// Where `keep_to_resume` keeps what the host at `socket` left, without its extension: only
/// in the store, never through a link.
fn kept_aside(socket: &Path) -> io::Result<PathBuf> {
    let refused = || io::Error::new(io::ErrorKind::PermissionDenied, "not the store's own");
    let (Some(folder), Some(name)) = (socket.parent(), socket.file_name()) else {
        return Err(refused());
    };
    let aside = folder.join(super::STOPPED);
    if !own_store(folder) || !own_store(&aside) {
        return Err(refused());
    }
    Ok(aside.join(name))
}

/// Marks what a move kept aside of the agent at `socket` as moving to `machine`, before its
/// conversation goes: until the answer comes it isn't offered as though nothing had started
/// there, even by a Cellix started again meanwhile (Codex's 68ef337a review, 3).
pub fn mark_moving(socket: &Path, machine: &str) -> io::Result<()> {
    let kept = kept_aside(socket)?;
    write_plain(&kept.with_extension(super::MOVING), machine.as_bytes())
}

/// Takes `mark_moving`'s mark away, as the other side said nothing started there.
pub fn unmark_moving(socket: &Path) {
    if let Ok(kept) = kept_aside(socket) {
        let _ = std::fs::remove_file(kept.with_extension(super::MOVING));
    }
}

/// Keeps what a move kept aside for a host told to end that didn't say it had: it may still
/// run, or end a moment later. It stays aside, as `keep_to_move` marked it, which is never
/// made again here: a host that ended meanwhile and was seen to took the mark (`seen_ended`)
/// (Codex's 4c03eaff review, 2). A copy of its notes goes beside its socket, while that's
/// there, for a Cellix to join it by meanwhile. Put back beside it alone, a host that then
/// ended took it with it (Codex's 68ef337a review, 5).
pub fn keep_unsure(socket: &Path) {
    let Ok(kept) = kept_aside(socket) else {
        return;
    };
    if !something_at(socket) {
        return;
    }
    for extension in ["json", "agent"] {
        let to = socket.with_extension(extension);
        if !something_at(&to)
            && let Ok(bytes) = read_plain(&kept.with_extension(extension), NOTES_MOST)
        {
            let _ = write_plain(&to, &bytes);
        }
    }
}

/// Puts back beside `socket` what `keep_to_resume` kept aside, for a host that didn't end as
/// it was told: it runs on, and nothing is offered to resume it in its place.
pub fn bring_back(socket: &Path) {
    let (Some(folder), Some(name)) = (socket.parent(), socket.file_name()) else {
        return;
    };
    let aside = folder.join(super::STOPPED);
    if !own_store(folder) || !own_store(&aside) {
        return;
    }
    let kept = aside.join(name);
    for extension in BESIDE {
        let to = socket.with_extension(extension);
        if !something_at(&to) {
            let _ = std::fs::rename(kept.with_extension(extension), to);
        }
    }
    let _ = std::fs::remove_file(kept.with_extension(super::QUIT));
}

/// How many records kept to resume in `folder` can't be read now, and are left as they are.
pub fn unread_stopped(folder: &Path) -> usize {
    let aside = folder.join(super::STOPPED);
    if !own_store(folder) || !own_store(&aside) {
        return 0;
    }
    (std::fs::read_dir(&aside).into_iter().flatten().flatten())
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .filter(|path| {
            read_plain(path, NOTES_MOST).is_err_and(|e| e.kind() != io::ErrorKind::NotFound)
        })
        .count()
}

/// What stopped without finishing, as when the machine restarted, oldest first. Each has the
/// job it ran, what it last showed, and how to resume it if an agent left word.
pub fn stopped(folder: &Path) -> Vec<Stopped> {
    stopped_by(folder, |_| {})
}

/// `stopped`, calling `looked` for each record once its mark has been read.
fn stopped_by(folder: &Path, looked: impl Fn(&Path)) -> Vec<Stopped> {
    let aside = folder.join(super::STOPPED);
    // Anything still in the folder whose host is gone is put aside first.
    left_running(folder);
    let mut found = Vec::new();
    // Nothing is read, nor taken away, but in a folder that's this user's own all the way
    // down: one through a link is another workspace's (972979ce review, 5).
    if !own_store(folder) || !own_store(&aside) {
        return Vec::new();
    }
    for entry in std::fs::read_dir(&aside).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        // One whose host was told to end as it moved, and wasn't seen to, may still run here:
        // it's listed so, and nothing here settles that, not its host's lock nor its names
        // gone, as a program can outlive its host; only its end seen does (`seen_ended`), or,
        // for one a quit stopped, its host's own word that it ended (`settle_own`)
        // (Codex's 4c03eaff review, 2). A mark that can't be looked at is there (Codex's
        // 0efc280e review, 5).
        let mark = path.with_extension(super::UNSURE);
        let last_seen = (std::fs::symlink_metadata(&mark).ok()).and_then(|m| m.modified().ok());
        let asked = Asked::at(&mark);
        let unsure = asked.is_some();
        looked(&path);
        // One that can't be read now, as for a moment, or as a FIFO, is unknown, not gone: it's
        // left as it is (`unread_stopped` says so). Only notes read whole that say nothing are
        // taken away (Codex's d5cca529 review, 3).
        let Ok(notes) = read_plain(&path, NOTES_MOST) else {
            continue;
        };
        let Some(job) = serde_json::from_slice::<Job>(&notes).ok() else {
            let _ = std::fs::remove_file(&path);
            continue;
        };
        // Only the launch its own notes name may be told to stop by it.
        let asked = asked.map(|asked| asked.beside(token_in(&notes, &path)));
        let when = entry.metadata().and_then(|m| m.modified()).ok();
        let log = path.with_extension("log");
        let ended = std::fs::metadata(&log)
            .and_then(|m| m.modified())
            .ok()
            .or(when);
        let output = read_plain(&log, 4 * KEPT as u64).unwrap_or_default();
        let agent = read_plain(&path.with_extension("agent"), NOTES_MOST)
            .ok()
            .and_then(|a| serde_json::from_slice(&a).ok());
        let by_quit = path.with_extension(super::QUIT).exists();
        // A move's mark that can't be read says it may run somewhere all the same.
        let mark = path.with_extension(super::MOVING);
        let marked = !matches!(
            std::fs::symlink_metadata(&mark),
            Err(e) if e.kind() == io::ErrorKind::NotFound
        );
        let moving = marked.then(|| {
            read_plain(&mark, 1024)
                .ok()
                .map(|m| String::from_utf8_lossy(&m).trim().to_string())
                .filter(|m| !m.is_empty())
                .unwrap_or_else(|| "another machine".to_string())
        });
        found.push((
            when,
            Stopped {
                job,
                output,
                agent,
                ended,
                started: when,
                by_quit,
                moving,
                unsure,
                asked,
                last_seen,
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
    /// The token the host said, which its start made for it: none from a host from before.
    id: Option<String>,
    /// Whether the host said its program ended: only that proves it did, as a connection that
    /// went says nothing of the program.
    ended: Arc<std::sync::atomic::AtomicBool>,
    /// Whether the host said it takes its own quit's mark away (`SETTLES`).
    settles: Arc<std::sync::atomic::AtomicBool>,
    /// What a quit's mark calls this launch: the token, or, of a host from before them, a name
    /// this connection alone has.
    launch: String,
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
    /// A connection to the host at `socket`, taken for the one its notes beside it name, as
    /// `connect_in` its own folder: one whose notes can't be read isn't.
    pub fn connect(socket: &Path) -> io::Result<Self> {
        let folder = socket.parent().ok_or(io::ErrorKind::InvalidInput)?;
        Self::connect_in(socket, folder)
    }

    /// A connection to the host at `socket`, in `folder`, a workspace's own hold folder, taken
    /// for the one its notes name. A host from before tokens says none, and its notes have
    /// none at all: refusing it would leave its program, which the person started, with
    /// nobody to reach it. So it's joined without one, but only where it can be nobody else's:
    /// a socket itself, of this user's, right in `folder`, itself of this user's and private.
    /// It's then said to be from an earlier Cellix (`left_by_earlier`), and nothing stops it
    /// without asking the person.
    pub fn connect_in(socket: &Path, folder: &Path) -> io::Result<Self> {
        if socket.parent() != Some(folder) || !own_store(folder) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "{} isn't in a hold folder of this user's itself",
                    socket.display()
                ),
            ));
        }
        if let Some(id) = token_of(socket)? {
            return Self::connect_as(socket, Some(&id));
        }
        // SAFETY: geteuid only reads this process's user.
        let me = unsafe { libc::geteuid() };
        let ours = Unproven::of(socket, folder).is_some_and(|seen| seen.joins(me));
        if !ours {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "{} was left by an earlier Cellix, and not where one leaves it",
                    socket.display()
                ),
            ));
        }
        Self::connect_as(socket, None)
    }

    /// Whether its host is from a Cellix from before tokens: joined without one, never
    /// stopped without asking the person.
    pub fn left_by_earlier(&self) -> bool {
        self.id.is_none()
    }

    /// A connection to the host at `socket` that says `id` first: only a socket itself, never a
    /// link, made and answered within `IDENT_WAIT`, as a connection to a full queue waited for
    /// good on Linux (noend final review, 8). Anything else there, another listening at the
    /// path or another's host linked or bound there, is refused, and never sent a thing (noend
    /// final review, 2 and 3).
    pub fn connect_as(socket: &Path, id: Option<&str>) -> io::Result<Self> {
        use std::os::unix::fs::FileTypeExt;
        if !std::fs::symlink_metadata(socket)?.file_type().is_socket() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{} isn't a socket", socket.display()),
            ));
        }
        // One deadline for the connect and all the token, however slowly it comes: a timeout
        // for each read let one a byte at a time take minutes (noend d7a28be9 review, 7).
        let deadline = std::time::Instant::now() + IDENT_WAIT;
        let mut stream = connect_within(socket, IDENT_WAIT)?;
        if let Some(id) = id {
            let said = read_ident(&mut stream, id.len(), deadline);
            cellix_agent::route::wait_at_most(&stream, None)?;
            if said?.as_slice() != id.as_bytes() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!("the host at {} is another's", socket.display()),
                ));
            }
        }
        // Had as anything else here is, without panicking: a joining side that couldn't have
        // its writer brought the workspace down with what it holds (972979ce review, 5).
        let out = Outbox::try_new(Box::new(stream.try_clone()?))?;
        Ok(Self {
            stream,
            socket: socket.to_path_buf(),
            at_prompt: Arc::new(Mutex::new(true)),
            foreground: Arc::default(),
            size: Arc::default(),
            replayed: Arc::default(),
            out,
            id: id.map(str::to_string),
            ended: Arc::default(),
            settles: Arc::default(),
            launch: id.map_or_else(
                || format!("-{}", cellix_agent::new_token().unwrap_or_default()),
                str::to_string,
            ),
        })
    }

    /// Whether the host said its program ended, as `listen` heard.
    pub fn program_ended(&self) -> bool {
        self.ended.load(Ordering::SeqCst)
    }

    /// The token this host said, which its start made for it.
    pub fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }

    /// The host's process, as the system says of this very connection.
    pub fn peer_pid(&self) -> Option<u32> {
        cellix_agent::route::stream_peer(&self.stream)
    }

    /// Something that tells this host to stop, as `kill` does, through this connection however
    /// long it's kept.
    pub fn stopper(&self) -> impl Fn() + Send + 'static {
        let out = self.out.clone();
        move || {
            let _ = send_frame(&mut out.clone(), KILL, &[]);
        }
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
        let settles = self.settles.clone();
        let (replies, to) = (self.out.clone(), self.to());
        let mut trace = PtyTrace::start(&self.socket, "received");
        // From before the thread runs until it's read all there is, or nobody takes it.
        let reading = crate::last_words::reads(&to);
        std::thread::Builder::new().spawn(move || {
            let reading = reading;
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
                        // Use the same queue as WATCH so the host sees the role first. The end
                        // is known here (`ended`) with that word, as a process that knows it
                        // may end at once.
                        crate::last_words::seen(&replies, to, &frame(SEEN, &[]));
                        break;
                    }
                    SETTLES => settles.store(true, Ordering::SeqCst),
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
            drop(reading);
            // It ended, or the host went away and took the program with it.
            ended();
        })?;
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

    /// Asks for a size for the program. Says whether that was queued: it isn't while too much
    /// waits to be sent, as a huge paste to a host that isn't reading.
    pub fn resize(&self, size: (u16, u16), pixels: (u16, u16)) -> bool {
        let mut payload = Vec::with_capacity(8);
        for number in [size.0, size.1, pixels.0, pixels.1] {
            payload.extend(number.to_be_bytes());
        }
        send_frame(&mut self.out.clone(), RESIZE, &payload).is_ok()
    }

    /// Leaves it running, as a window closing does: the connection ends for every copy of it.
    pub fn leave(&self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }

    /// Bytes queued to the host and not yet written.
    #[cfg(test)]
    pub(crate) fn unwritten(&self) -> usize {
        self.out.waiting()
    }

    /// Who a last word to this host is for.
    fn to(&self) -> crate::last_words::To {
        crate::last_words::To {
            socket: self.socket.clone(),
            id: self.id.clone(),
            ended: self.ended.clone(),
            settles: self.settles.clone(),
            launch: self.launch.clone(),
        }
    }

    /// Keeps its record to resume, before Stop and Quit tells it to stop, marked as what may
    /// still run here until it's known to have ended. Refused where it can't be proven to be
    /// this one's record.
    pub fn keep_to_quit(&self) -> Result<(), String> {
        keep_to_quit(&self.socket, self.id(), &self.launch, |_| {})?;
        crate::last_words::kept(self.to());
        Ok(())
    }

    /// Takes the mark that it may still run here away, as its end was heard here.
    pub fn settle_seen(&self) {
        seen_ended(&self.socket, &self.launch);
    }

    pub fn kill(&self) {
        crate::last_words::stop(&self.out, self.to(), None, &frame(KILL, &[]));
    }

    /// Tells it to stop what it runs, called `name`: queued, as all that's sent it is, so a
    /// server that ends waits for it to be written first (`last_words::finish`).
    pub fn stop(&self, name: &str) {
        crate::last_words::stop(&self.out, self.to(), Some(name), &frame(KILL, &[]));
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
    /// several asking, whoever types last decides, as in tmux. A connection that has asked for
    /// none, as the broker's looks at whether the host answers, isn't one of them: a window's
    /// new size that came during a look was never the program's.
    fn wants_size(&mut self, visit: u64, size: Vec<u8>) -> Option<Vec<u8>> {
        // One that only watches has no say, and isn't counted against one that has.
        if self.watcher(visit) {
            return None;
        }
        let alone =
            !(self.clients.iter()).any(|c| c.visit != visit && !c.watching && c.size.is_some());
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

    /// The size of the one client left that asks for one, if the program hasn't it, once
    /// another has gone or only watches: nobody else is left to type for it.
    fn left_alone(&mut self) -> Option<Vec<u8>> {
        let mut asking = (self.clients.iter())
            .filter(|c| !c.watching)
            .filter_map(|c| c.size.as_ref());
        let size = asking.next()?.clone();
        if asking.next().is_some() || size == self.size {
            return None;
        }
        Some(self.take_size(size))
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
    /// The log at `path`, made empty: only a plain file, opened without waiting and never
    /// through a link, or none, and the host serves without one.
    fn open(path: &Path) -> Option<Self> {
        use std::os::unix::fs::OpenOptionsExt;
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
            .open(path)
            .ok()?;
        if !file.metadata().ok()?.is_file() {
            return None;
        }
        file.set_len(0).ok()?;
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

/// Gives the program the size `change` finds it should have, if any. Under the lock, so that of
/// two found at once, as one viewer goes and another is resized, the last found is the last given.
fn size_program(
    shared: &Mutex<Shared>,
    master: &Arc<Mutex<Box<dyn MasterPty + Send>>>,
    change: impl FnOnce(&mut Shared) -> Option<Vec<u8>>,
) {
    if let Ok(mut shared) = shared.lock()
        && let Some(size) = change(&mut shared)
    {
        resize(master, &size);
    }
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
    program: &Arc<Program>,
    socket: &Path,
) {
    while let Ok((kind, payload)) = read_frame(&mut stream) {
        match kind {
            WATCH => {
                size_program(shared, master, |shared| {
                    if let Some(client) = shared.clients.iter_mut().find(|c| c.visit == visit) {
                        client.watching = true;
                        client.size = None;
                    }
                    shared.tell_size();
                    shared.left_alone()
                });
            }
            INPUT => {
                size_program(shared, master, |s| s.typing(visit));
                // Queued, so a program not reading its input can't stop this reading what
                // comes next, such as the word to stop.
                let _ = writer.clone().write_all(&payload);
            }
            RESIZE if payload.len() == 8 => {
                size_program(shared, master, |s| s.wants_size(visit, payload));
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
                if program.signal(libc::SIGHUP) {
                    // One that doesn't end on a hang-up, a shell that traps it or a program
                    // that ignores it, is ended all the same a moment later, unless it was
                    // waited for meanwhile.
                    let program = program.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(STOP_GRACE);
                        program.signal(libc::SIGKILL);
                    });
                }
            }
            _ => {}
        }
    }
}

/// Runs a job, serving its socket until the program has ended and someone has been told.
pub fn serve(socket: &Path) -> io::Result<()> {
    // The name first, before anything is made at it; then the socket, before anything is
    // started: a host that couldn't bind had started its program and written its pid at a
    // name that was another's (noend fixes' review, 2). It listens only once its program's
    // pid is written: a start reads it as soon as the host answers.
    let name = take_name(socket)?;
    if std::fs::symlink_metadata(socket).is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            format!("{} is another's", socket.display()),
        ));
    }
    let (quiet, bound) = bind_in_place(socket)?;
    let bound = Some(bound);
    let _ = BOUND.set(bound);
    // Said in the lock: what a look takes as this host's word that the socket is its own.
    if let Some((dev, ino)) = bound {
        use std::os::unix::fs::FileExt;
        let _ = name.write_all_at(format!("{dev} {ino}\n").as_bytes(), 0);
    }
    let _ = NAME.set(name);
    let served = run(socket, quiet);
    if served.is_err() {
        // Before it answered, and with nothing it started left running: only its socket goes.
        // The name, its notes and its lock, are its start's to let go once it has seen this:
        // taken away here, the name was free while the start still looked there (noend
        // 259c30a9 review, 1).
        if BOUND
            .get()
            .copied()
            .flatten()
            .is_some_and(|own| file_of(socket) == Some(own))
        {
            let _ = std::fs::remove_file(socket);
        }
    }
    served
}

/// The address of the socket at `path`, and its length.
fn socket_address(path: &Path) -> io::Result<(libc::sockaddr_un, libc::socklen_t)> {
    use std::os::unix::ffi::OsStrExt;
    let bytes = path.as_os_str().as_bytes();
    // SAFETY: a zeroed sockaddr_un is a valid, empty address.
    let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    if bytes.len() >= address.sun_path.len() || bytes.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} can't be a socket's path", path.display()),
        ));
    }
    address.sun_family = libc::AF_UNIX as libc::sa_family_t;
    for (to, from) in address.sun_path.iter_mut().zip(bytes) {
        *to = *from as libc::c_char;
    }
    let length = std::mem::offset_of!(libc::sockaddr_un, sun_path) + bytes.len() + 1;
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    {
        address.sun_len = length as u8;
    }
    Ok((address, length as libc::socklen_t))
}

/// A new Unix stream socket, closed on exec: not the program's, which is started while one is
/// open.
fn new_socket() -> io::Result<std::os::fd::OwnedFd> {
    use std::os::fd::FromRawFd;
    // SAFETY: a new socket, owned below.
    let fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the socket just made, owned by nothing else.
    let fd = unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) };
    // SAFETY: flags on a socket this owns.
    if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(fd)
}

/// Whether something listens at `path`, asked without waiting: a connect to a full queue
/// waits for good on Linux, which held up a look at what runs (noend 259c30a9 review, 4). A
/// queue that's full there answers; macOS refuses a connect to one, which a look allows for.
fn answers(path: &Path) -> bool {
    let Ok((address, length)) = socket_address(path) else {
        return false;
    };
    let Ok(fd) = new_socket() else {
        return false;
    };
    // SAFETY: flags on a socket this owns.
    let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFL) };
    // SAFETY: as above.
    if flags < 0
        || unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) } != 0
    {
        return false;
    }
    // SAFETY: the address is filled in to `length`, within its size.
    let connected = unsafe {
        libc::connect(
            fd.as_raw_fd(),
            (&raw const address).cast::<libc::sockaddr>(),
            length,
        )
    };
    connected == 0
        || matches!(
            io::Error::last_os_error().raw_os_error(),
            Some(libc::EAGAIN | libc::EINPROGRESS)
        )
}

/// A connection to the socket at `path`, made within `wait` or given up: a connect to a full
/// queue waits for good on Linux, and says it would on a socket that doesn't wait.
pub(crate) fn connect_within(path: &Path, wait: Duration) -> io::Result<UnixStream> {
    let (address, length) = socket_address(path)?;
    let fd = new_socket()?;
    set_blocking(fd.as_raw_fd(), false)?;
    let deadline = std::time::Instant::now() + wait;
    let timed_out = || {
        io::Error::new(
            io::ErrorKind::TimedOut,
            format!("{} didn't answer in {} s", path.display(), wait.as_secs()),
        )
    };
    loop {
        // SAFETY: the address is filled in to `length`, within its size.
        let connected = unsafe {
            libc::connect(
                fd.as_raw_fd(),
                (&raw const address).cast::<libc::sockaddr>(),
                length,
            )
        };
        if connected == 0 {
            break;
        }
        let error = io::Error::last_os_error();
        match error.raw_os_error() {
            Some(libc::EINTR) => {}
            Some(libc::EAGAIN) => {
                if std::time::Instant::now() >= deadline {
                    return Err(timed_out());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Some(libc::EINPROGRESS) => {
                let left = deadline.saturating_duration_since(std::time::Instant::now());
                let mut ready = libc::pollfd {
                    fd: fd.as_raw_fd(),
                    events: libc::POLLOUT,
                    revents: 0,
                };
                // SAFETY: one pollfd, filled in above.
                let polled = unsafe {
                    libc::poll(
                        &raw mut ready,
                        1,
                        left.as_millis().min(i32::MAX as u128) as i32,
                    )
                };
                if polled == 0 {
                    return Err(timed_out());
                }
                if polled < 0 {
                    return Err(io::Error::last_os_error());
                }
                let mut failed: libc::c_int = 0;
                let mut size = std::mem::size_of_val(&failed) as libc::socklen_t;
                // SAFETY: an int-sized option read into `failed`.
                let asked = unsafe {
                    libc::getsockopt(
                        fd.as_raw_fd(),
                        libc::SOL_SOCKET,
                        libc::SO_ERROR,
                        (&raw mut failed).cast(),
                        &raw mut size,
                    )
                };
                if asked != 0 {
                    return Err(io::Error::last_os_error());
                }
                if failed != 0 {
                    return Err(io::Error::from_raw_os_error(failed));
                }
                break;
            }
            _ => return Err(error),
        }
    }
    set_blocking(fd.as_raw_fd(), true)?;
    Ok(UnixStream::from(fd))
}

/// Sets whether `fd` waits.
fn set_blocking(fd: RawFd, blocking: bool) -> io::Result<()> {
    // SAFETY: flags on a descriptor the caller owns.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 {
        return Err(io::Error::last_os_error());
    }
    let flags = if blocking {
        flags & !libc::O_NONBLOCK
    } else {
        flags | libc::O_NONBLOCK
    };
    // SAFETY: as above.
    if unsafe { libc::fcntl(fd, libc::F_SETFL, flags) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// A socket bound at `path` that doesn't listen yet: it holds the path, and a connect is
/// refused, which a start waits out, until `listen`.
fn bind_quiet(path: &Path) -> io::Result<std::os::fd::OwnedFd> {
    let (address, length) = socket_address(path)?;
    let fd = new_socket()?;
    // SAFETY: the address is filled in to `length`, within its size.
    let bound = unsafe {
        libc::bind(
            fd.as_raw_fd(),
            (&raw const address).cast::<libc::sockaddr>(),
            length,
        )
    };
    if bound != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(fd)
}

/// A socket bound at `path`, not listening yet, and the file it is there, without ever taking
/// another's place: bound at a name beside it of its own making, which nobody can foresee and
/// which the bind makes only where nothing is, then linked at `path`, which fails if anything
/// is there by then. Bound at `path` itself, another's endpoint put there between the bind and
/// the look at what it bound was taken for this host's, and taken away should the host fail
/// (noend final review, 2); at a name beside it anyone could foresee, what another had there was
/// taken away (d7a28be9 review, 4). Only the name it made is taken away, while it's the socket
/// it bound.
fn bind_in_place(path: &Path) -> io::Result<(std::os::fd::OwnedFd, (u64, u64))> {
    const TRIES: usize = 8;
    let mut tried = 0;
    let (quiet, beside) = loop {
        let mark = cellix_agent::new_token()?;
        // Short, as a socket's path has to fit in about a hundred bytes.
        let beside = path.with_extension(format!("b{}", &mark[..6]));
        match bind_quiet(&beside) {
            Ok(quiet) => break (quiet, beside),
            Err(e) if e.kind() == io::ErrorKind::AddrInUse && tried < TRIES => tried += 1,
            Err(e) => return Err(e),
        }
    };
    let bound = file_of(&beside);
    let linked = bound
        .ok_or_else(|| io::Error::other("the socket bound went"))
        .and_then(|bound| {
            std::fs::hard_link(&beside, path)
                .map(|()| bound)
                .map_err(|e| match e.kind() {
                    io::ErrorKind::AlreadyExists => io::Error::new(
                        io::ErrorKind::AddrInUse,
                        format!("{} is another's", path.display()),
                    ),
                    _ => e,
                })
        });
    if bound.is_some() && file_of(&beside) == bound {
        let _ = std::fs::remove_file(&beside);
    }
    Ok((quiet, linked?))
}

/// Runs the job at `socket`, whose name is held and whose socket is bound, not yet listening.
/// All that can fail is done before the program starts, and once it has, only the threads it
/// serves with and what a start reads as soon as the host answers are left before it does,
/// the log included, opened without waiting (noend final review, 5): a failure after left the program
/// running with nobody to reach it, its socket taken away, and its start free to run it again
/// (noend 259c30a9 review, 2). An error is only ever of a host that never answered, with nothing
/// it started running.
fn run(socket: &Path, quiet_socket: std::os::fd::OwnedFd) -> io::Result<()> {
    let notes = socket.with_extension("json");
    let Notes { job, id } = notes_of(socket)?;
    let _ = OWN_ID.set(id.clone());
    if let Some(test) = std::env::var_os(TEST_NAME_VAR).filter(|t| !t.is_empty()) {
        let _ = write_plain(&socket.with_extension(TEST_NAME), test.as_encoded_bytes());
    }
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
    let reader = pair.master.try_clone_reader().map_err(io::Error::other)?;
    let fd = pair.master.as_raw_fd().ok_or(io::ErrorKind::Unsupported)?;
    let (exit, notify) = UnixStream::pair()?;
    let writer = Outbox::try_new(pair.master.take_writer().map_err(io::Error::other)?)?;
    // With the job read, its environment needn't sit on disk.
    let quiet = Job {
        env: Vec::new(),
        ..job
    };
    let said = Notes {
        job: quiet.clone(),
        id: id.clone(),
    };
    write_plain(&notes, &serde_json::to_vec(&said)?)?;
    // What it printed, on disk too, if that can be had without waiting: a FIFO there, with
    // nobody reading, held the host up after it answered, and it never served (noend final
    // review, 5).
    let log = Log::open(&socket.with_extension("log"));
    let mut started_at = Vec::with_capacity(8);
    for number in [quiet.size.0, quiet.size.1, quiet.pixels.0, quiet.pixels.1] {
        started_at.extend(number.to_be_bytes());
    }
    let shared = Arc::new(Mutex::new(Shared {
        log,
        started_at,
        ..Shared::default()
    }));
    // Said in the lock, which its start holds open, before the program can start: a start
    // whose host then fails, or doesn't answer in time, knows the program may have run, and
    // never runs it again in its place. One that can't be said starts nothing (noend final
    // review, 1).
    let name = NAME
        .get()
        .ok_or_else(|| io::Error::other("the host holds no name"))?;
    let unmarked = name.metadata()?.len();
    {
        use std::os::unix::fs::FileExt;
        name.write_all_at(format!("{LAUNCHED}\n").as_bytes(), unmarked)?;
    }
    let mut child = match pair.slave.spawn_command(command) {
        Ok(child) => child,
        Err(e) => {
            // Nothing started. A mark that can't be taken back leaves the start cautious.
            let _ = name.set_len(unmarked);
            return Err(io::Error::other(e));
        }
    };
    drop(pair.slave);
    let pid = child.process_id();
    let program = Arc::new(Program {
        pid,
        reaped: Mutex::new(false),
    });
    let master = Arc::new(Mutex::new(pair.master));
    // Everything the host serves with is running before it answers: a thread that couldn't
    // be had after left a host that answered and never served (noend final review, 5). Until
    // it answers, the program is ended, and waited for, on any failure.
    let from_program = shared.clone();
    let mut trace = PtyTrace::start(socket, "pty");
    let output = std::thread::Builder::new()
        .spawn(move || {
            drain_program(reader, fd, exit, |bytes| {
                take_output(&from_program, bytes, trace.as_mut());
            });
        })
        .map_err(|e| ended_with(child.as_mut(), e))?;
    let (serving, served) = std::sync::mpsc::channel::<()>();
    let looking = shared.clone();
    let front = master.clone();
    let reached_at = socket.to_path_buf();
    std::thread::Builder::new()
        .spawn(move || {
            // Only once the host serves: one that failed before that ends by itself.
            if served.recv().is_err() {
                return;
            }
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
        })
        .map_err(|e| ended_with(child.as_mut(), e))?;

    let ended = shared.clone();
    let place = socket.to_path_buf();
    let waited = program.clone();
    // Handed the program once it runs, so a waiter that couldn't be had leaves it here to end.
    let (handing, handed) =
        std::sync::mpsc::channel::<Box<dyn portable_pty::Child + Send + Sync>>();
    let waiter = std::thread::Builder::new()
        .spawn(move || {
            let Ok(mut child) = handed.recv() else {
                return;
            };
            waited.wait(|| ended_by(child.try_wait().map(|status| status.is_some())));
            // A child can exit before the reader has run. Wake the reader
            // and wait for its last call to take_output, however long that takes.
            drop(notify);
            let _ = output.join();
            // Before anyone is told, so who hears of its end finds the record settled.
            settle_own(&place);
            if let Ok(mut shared) = ended.lock() {
                shared.exited = true;
                shared.tell(EXITED, &[]);
                if shared.stopping {
                    shared.finish(&place);
                }
            }
        })
        .map_err(|e| ended_with(child.as_mut(), e))?;
    if let Err(std::sync::mpsc::SendError(mut child)) = handing.send(child) {
        return Err(ended_with(
            child.as_mut(),
            io::Error::other("the program's waiter went"),
        ));
    }
    // Which process is the program held here, so a hook can tell it from an agent that
    // program started, which inherits where it's held. Only then does a start reach it, so
    // what it reads beside the socket is there; a start that answered with no pid there left
    // a lead's receipt without one.
    let settled = pid
        .ok_or_else(|| io::Error::other("the program has no process number"))
        .and_then(|pid| write_plain(&socket.with_extension("pid"), pid.to_string().as_bytes()))
        .and_then(|()| {
            // SAFETY: the bound socket this owns.
            match unsafe { libc::listen(quiet_socket.as_raw_fd(), 128) } {
                0 => Ok(()),
                _ => Err(io::Error::last_os_error()),
            }
        });
    if let Err(e) = settled {
        // Ended, and waited for by its waiter, before the host goes: nothing it started runs
        // on with nobody to reach it.
        program.signal(libc::SIGKILL);
        let _ = waiter.join();
        return Err(e);
    }
    let _ = serving.send(());
    let listener = UnixListener::from(quiet_socket);

    let serving = Serving {
        shared,
        writer,
        master,
        program,
        socket: socket.to_path_buf(),
        id,
    };
    for stream in listener.incoming().flatten() {
        // One that can't be served is let go, and the host goes on (noend d7a28be9 review, 5).
        let _ = serving.attach(stream);
    }
    Ok(())
}

/// What a host serves each connection with.
struct Serving {
    shared: Arc<Mutex<Shared>>,
    writer: Outbox,
    master: Arc<Mutex<Box<dyn MasterPty + Send>>>,
    program: Arc<Program>,
    socket: PathBuf,
    /// The token its start made for it, which it says first.
    id: Option<String>,
}

impl Serving {
    /// Serves a connection: its threads first, each of which may not be had, and only then is
    /// it told who answered, what's kept and how the program stands. A thread that couldn't be
    /// had once brought the host down with its program, and a token said before the reader ran
    /// left a connection that was answered and never served (noend d7a28be9 review, 5).
    fn attach(&self, stream: UnixStream) -> io::Result<()> {
        let outgoing = stream.try_clone()?;
        let ending = stream.try_clone()?;
        refused(&self.socket, 1)?;
        let mut out = Outbox::try_new(Box::new(outgoing))?;
        refused(&self.socket, 2)?;
        let (go, gone) = std::sync::mpsc::channel::<u64>();
        let (writer, master, leaving) = (
            self.writer.clone(),
            self.master.clone(),
            self.shared.clone(),
        );
        let (place, program) = (self.socket.clone(), self.program.clone());
        std::thread::Builder::new().spawn(move || {
            // Only once it's been told who answered; never, where that failed.
            let Ok(visit) = gone.recv() else {
                return;
            };
            serve_client(
                stream,
                (&leaving, visit),
                &writer,
                &master,
                &program,
                &place,
            );
            size_program(&leaving, &master, |shared| {
                shared.clients.retain(|c| c.visit != visit);
                shared.left_alone()
            });
        })?;
        let mut shared = self
            .shared
            .lock()
            .map_err(|_| io::Error::other("the host's state was lost"))?;
        // Set before what's kept begins, a mode is set again ahead of it; set or taken back
        // since, what's kept says so after.
        let modes = shared.head.prelude();
        let (front, back) = shared.kept.as_slices();
        // Who it is, first.
        self.id
            .as_deref()
            .map_or(Ok(()), |id| send_frame(&mut out, IDENT, id.as_bytes()))
            .and_then(|()| send_frame(&mut out, OUTPUT, &modes))
            .and_then(|()| send_frame(&mut out, OUTPUT, front))
            .and_then(|()| send_frame(&mut out, OUTPUT, back))
            .and_then(|()| send_frame(&mut out, AT_PROMPT, &[u8::from(shared.at_prompt)]))
            .and_then(|()| send_frame(&mut out, FOREGROUND, &shared.foreground))
            .and_then(|()| send_frame(&mut out, SETTLES, &[]))?;
        if shared.exited {
            send_frame(&mut out, EXITED, &[])?;
        }
        shared.visit += 1;
        let visit = shared.visit;
        shared.clients.push(Client {
            visit,
            out,
            stream: ending,
            size: None,
            watching: false,
        });
        drop(shared);
        if go.send(visit).is_err()
            && let Ok(mut shared) = self.shared.lock()
        {
            shared.clients.retain(|c| c.visit != visit);
        }
        Ok(())
    }
}

/// In debug builds, for tests: fails the thread for a connection, `thread` (1 its writer, 2 its
/// reader), that the file `<name>.refuse` beside the socket names, once.
fn refused(socket: &Path, thread: u8) -> io::Result<()> {
    #[cfg(debug_assertions)]
    {
        let file = socket.with_extension("refuse");
        if read_plain(&file, 16)
            .is_ok_and(|said| said.trim_ascii() == thread.to_string().as_bytes())
        {
            let _ = std::fs::remove_file(&file);
            return Err(io::Error::other("a thread for the connection was refused"));
        }
    }
    let _ = (socket, thread);
    Ok(())
}

/// Ends `child`, which the host started and nobody reaches yet, and waits for it, on `error`:
/// nothing a host that failed started runs on with nobody to reach it.
fn ended_with(child: &mut (dyn portable_pty::Child + Send + Sync), error: io::Error) -> io::Error {
    let _ = child.kill();
    let _ = child.wait();
    error
}

/// The program this host started, signalled only while it's held unreaped: until it's waited
/// for, its number, and its group's, can't be another's. The waiter reaped it before the rest
/// of the host heard it had ended, and a stop meanwhile signalled a number free to be reused
/// (noend fixes' review, 3).
struct Program {
    pid: Option<u32>,
    reaped: Mutex<bool>,
}

impl Program {
    /// Sends `signal` to the program and its group, unless it has been reaped. Says whether it
    /// was sent.
    fn signal(&self, signal: libc::c_int) -> bool {
        let Some(pid) = self.pid.and_then(|pid| i32::try_from(pid).ok()) else {
            return false;
        };
        let Ok(reaped) = self.reaped.lock() else {
            return false;
        };
        if *reaped {
            return false;
        }
        // SAFETY: the process this host started and its group, which it holds unreaped, so the
        // numbers are still theirs.
        unsafe {
            libc::kill(-pid, signal);
            libc::kill(pid, signal);
        }
        true
    }

    /// Waits for the program to end, then reaps it with `try_reap`, which says whether it had
    /// ended, under the lock a signal takes: no signal goes out once it has been.
    fn wait(&self, try_reap: impl FnMut() -> bool) {
        self.wait_with(ended_unreaped, try_reap);
    }

    /// `wait`, told the program has ended by `ended`. Nothing waits under the lock a signal
    /// takes: where `ended` can't tell, it's asked again in a moment, and a stop meanwhile
    /// still reaches the program. Waiting for it under the lock kept any stop from it for good
    /// (noend 259c30a9 review, earlier 3).
    fn wait_with(&self, ended: impl Fn(u32) -> io::Result<()>, mut try_reap: impl FnMut() -> bool) {
        let mut told = self.pid.is_some();
        loop {
            if let (true, Some(pid)) = (told, self.pid) {
                match ended(pid) {
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => told = false,
                    Ok(()) => {}
                }
            }
            {
                let mut reaped = self.reaped.lock().unwrap_or_else(|e| e.into_inner());
                if try_reap() {
                    *reaped = true;
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Whether a look at whether the program has ended, `tried`, says it has been reaped: only an
/// end, or the system's saying there's no such child of this host's. A look that failed
/// otherwise is no end, and is made again: one taken for it told viewers a program that ran
/// had ended, and the host could finish with it running (noend final review, 5).
fn ended_by(tried: io::Result<bool>) -> bool {
    match tried {
        Ok(ended) => ended,
        Err(e) => e.raw_os_error() == Some(libc::ECHILD),
    }
}

/// Waits for process `pid`, this host's own child, to end, leaving it to be reaped.
fn ended_unreaped(pid: u32) -> io::Result<()> {
    // SAFETY: a zeroed siginfo_t is valid for waitid to fill.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    // SAFETY: waits on this host's own child, leaving it to be reaped.
    let waited = unsafe {
        libc::waitid(
            libc::P_PID,
            pid as libc::id_t,
            &mut info,
            libc::WEXITED | libc::WNOWAIT,
        )
    };
    if waited == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// How long a program asked to stop has to end on its hang-up before it's killed.
const STOP_GRACE: Duration = Duration::from_secs(3);

/// The socket this host bound, as (device, inode): what at its path is its own.
static BOUND: std::sync::OnceLock<Option<(u64, u64)>> = std::sync::OnceLock::new();

/// The token this host's start made for it.
static OWN_ID: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();

/// Takes away the mark a quit left on this host's own record, as its program has ended: the
/// host alone is sure to be there for an end that comes late, with no server (#360).
fn settle_own(socket: &Path) {
    if let Some(Some(id)) = OWN_ID.get() {
        quit_ended(socket, id);
    }
}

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
    // Again: a quit may have marked it since its program ended.
    settle_own(socket);
    take_away(socket);
    crate::apart::release();
    std::process::exit(0);
}

/// What `finish` takes away, and a host that failed after binding.
fn take_away(socket: &Path) {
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
            // As its host says once it bound the socket.
            let (dev, ino) = file_of(&socket).unwrap();
            (&file)
                .write_all(format!("{dev} {ino}\n").as_bytes())
                .unwrap();
            file
        });
        (socket, held)
    }

    /// A host that said who it is, and what it had, is heard though it closed at once: macOS
    /// takes no timeout for a socket whose peer has closed.
    #[test]
    fn a_host_that_has_closed_is_heard_whole() {
        let (mut asker, mut host) = UnixStream::pair().unwrap();
        for (tag, payload) in [(IDENT, b"token"), (OUTPUT, b"words")] {
            host.write_all(&[tag, 0, 0, 0, 5]).unwrap();
            host.write_all(payload).unwrap();
        }
        drop(host);
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        assert_eq!(read_ident(&mut asker, 5, deadline).unwrap(), b"token");
        cellix_agent::route::wait_at_most(&asker, None).unwrap();
        let (tag, payload) = read_frame(&mut asker).unwrap();
        assert_eq!((tag, &payload[..]), (OUTPUT, &b"words"[..]));
    }

    /// A harness role is the member's from its start, then whatever was linked since, kept
    /// beside the socket without touching the notes that hold the host's token; it goes aside
    /// with them when the host stops, so a resume still knows it (#198).
    #[test]
    fn a_role_linked_later_outlasts_the_start_and_goes_aside_with_the_notes() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("sessions");
        ensure_private(&folder).unwrap();
        let socket = folder.join("1-2.sock");
        let started_as = |role: Option<&str>| super::super::Member {
            name: "claude-1".into(),
            kind: "claude".into(),
            role: role.map(str::to_string),
            ..Default::default()
        };
        let job = Job {
            name: "Claude Code".into(),
            argv: vec!["claude".into()],
            env: Vec::new(),
            folder: folder.clone(),
            size: (80, 24),
            pixels: (0, 0),
            member: Some(started_as(Some("reviewer"))),
        };
        let notes = serde_json::to_vec(&Notes {
            job: job.clone(),
            id: Some("token".into()),
        })
        .unwrap();
        write_plain(&socket.with_extension("json"), &notes).unwrap();
        let role = |socket: &Path| super::super::role_of(socket, &job);
        assert_eq!(role(&socket).as_deref(), Some("reviewer"));

        super::super::set_role(&socket, Some("designer")).unwrap();
        assert_eq!(role(&socket).as_deref(), Some("designer"));
        let member = super::super::member_of(&socket, &job).unwrap();
        assert_eq!(member, started_as(Some("designer")));
        // The notes, token and all, are as the host wrote them.
        assert_eq!(std::fs::read(socket.with_extension("json")).unwrap(), notes);
        assert_eq!(token_of(&socket).unwrap().as_deref(), Some("token"));

        // Unlinked, it goes by no role, not the one it started as.
        super::super::set_role(&socket, None).unwrap();
        assert_eq!(role(&socket), None);
        // A name that isn't a role's is refused, and what was there stays.
        for bad in ["../lead", "", "a b", "-x"] {
            assert!(super::super::set_role(&socket, Some(bad)).is_err(), "{bad}");
        }
        assert_eq!(role(&socket), None);
        let left: Vec<_> = (std::fs::read_dir(&folder).unwrap())
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains("role-"))
            .collect();
        assert!(left.is_empty(), "{left:?}");

        super::super::set_role(&socket, Some("designer")).unwrap();
        assert!(put_aside(&socket, true), "not all of it was put aside");
        let kept = folder.join(super::super::STOPPED).join("1-2.json");
        assert!(!socket.with_extension(super::super::ROLE).exists());
        assert_eq!(role(&kept).as_deref(), Some("designer"));
    }

    /// Whom the person put an agent under is kept beside its host, by that one's key: read as
    /// its member's, taken out again, refused where it's no key, and put aside with its notes
    /// when it stops, so a resume still knows it (#250).
    #[test]
    fn whom_an_agent_is_put_under_is_kept_beside_its_host() {
        use super::super::{UNDER, member_of, set_under, under_kept};
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("sessions");
        let (socket, _held) = left_entry(&folder, true);
        let job = Job {
            name: "Claude Code".into(),
            argv: vec!["claude".into()],
            env: Vec::new(),
            folder: folder.clone(),
            size: (80, 24),
            pixels: (0, 0),
            member: Some(super::super::Member {
                name: "gate".into(),
                kind: "claude".into(),
                parent: Some("claude-2".into()),
                ..Default::default()
            }),
        };
        let member = |socket: &Path| member_of(socket, &job).unwrap();
        assert_eq!(under_kept(&socket), None, "nothing kept");
        set_under(&socket, Some("99434-882482000")).unwrap();
        assert_eq!(member(&socket).under.as_deref(), Some("99434-882482000"));
        assert_eq!(member(&socket).parent.as_deref(), Some("claude-2"));
        for bad in ["../lead", "", "a b", ".x", "a/b"] {
            assert!(set_under(&socket, Some(bad)).is_err(), "{bad}");
        }
        assert_eq!(member(&socket).under.as_deref(), Some("99434-882482000"));
        // What's there but names nothing is as one taken out.
        std::fs::write(socket.with_extension(UNDER), "../../etc").unwrap();
        assert_eq!(under_kept(&socket), Some(None));
        set_under(&socket, None).unwrap();
        assert_eq!(under_kept(&socket), Some(None));
        // Its colour and fold as a lead, beside that and apart from it.
        let look = super::super::LeadLook {
            colour: Some(1),
            folded: true,
        };
        assert_eq!(member(&socket).lead, Default::default());
        super::super::set_lead(&socket, look).unwrap();
        assert_eq!(member(&socket).lead, look);
        std::fs::write(socket.with_extension(super::super::LEAD), "half a").unwrap();
        assert_eq!(
            super::super::lead_kept(&socket),
            None,
            "nothing it says is taken"
        );
        assert_eq!(member(&socket).under, None);

        set_under(&socket, Some("1-1")).unwrap();
        assert!(put_aside(&socket, true), "not all of it was put aside");
        let kept = folder.join(super::super::STOPPED).join("1-2.json");
        assert!(!socket.with_extension(UNDER).exists());
        assert_eq!(member(&kept).under.as_deref(), Some("1-1"));
    }

    /// How an agent is shown never costs it its resume: a value there that can't be read is as
    /// none, whichever it is, and the rest of its job is read as ever. Refusing the whole job
    /// for one took the record away, and a dead host's log with it (codex-review on #250).
    #[test]
    fn a_display_value_that_cant_be_read_never_costs_a_stopped_session() {
        use serde_json::json;
        let bad = [
            json!(256),
            json!(-1),
            json!("yes"),
            json!({"a": 1}),
            json!([[1]]),
            json!(1.5),
            json!(null),
        ];
        let fields = ["under", "lead", "colour", "folded"];
        for (field, value) in fields.iter().flat_map(|f| bad.iter().map(move |v| (*f, v))) {
            if field == "under" && value.is_string() {
                continue;
            }
            let dir = tempfile::tempdir().unwrap();
            let folder = dir.path().join("sessions");
            let (socket, _held) = left_entry(&folder, true);
            let mut member = json!({
                "name": "gate", "kind": "claude", "parent": "claude-2", "later": {"b": 2},
                "under": "7-7", "lead": {"colour": 1, "folded": true, "later": 3},
            });
            match field {
                "under" | "lead" => member[field] = value.clone(),
                _ => member["lead"][field] = value.clone(),
            }
            let notes = socket.with_extension("json");
            let mut job: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&notes).unwrap()).unwrap();
            job["member"] = member;
            std::fs::write(&notes, job.to_string()).unwrap();
            std::fs::write(socket.with_extension("log"), "what it said").unwrap();

            assert!(put_aside(&socket, true), "{field} {value}: not put aside");
            let listed = stopped(&folder);
            assert_eq!(listed.len(), 1, "{field} {value}: still there to resume");
            let aside = folder.join(super::super::STOPPED).join("1-2.json");
            assert!(aside.exists(), "{field} {value}: its notes survive");
            let log = std::fs::read_to_string(aside.with_extension("log")).unwrap();
            assert_eq!(log, "what it said", "{field} {value}: and its log");
            let member = listed[0].member().expect("who it was");
            assert_eq!(
                (&*member.name, member.parent.as_deref()),
                ("gate", Some("claude-2"))
            );
            // Only the one that can't be read is none.
            let under = (field != "under").then_some("7-7");
            assert_eq!(member.under.as_deref(), under, "{field} {value}");
            let colour = (!["lead", "colour"].contains(&field)).then_some(1);
            assert_eq!(member.lead.colour, colour, "{field} {value}");
            let folded = !["lead", "folded"].contains(&field);
            assert_eq!(member.lead.folded, folded, "{field} {value}");
            // What's written next holds good values alone.
            let mut again = listed[0].job.clone();
            again.member = Some(member.clone());
            let again = serde_json::to_value(&again).unwrap();
            let kept = &again["member"];
            assert!(kept["under"].is_null() || kept["under"] == "7-7");
            let look = &kept["lead"];
            assert!(look.is_null() || look["folded"].is_boolean());
            assert!(look["colour"].is_null() || look["colour"] == 1);
            assert_eq!(
                serde_json::from_value::<super::super::Member>(kept.clone()).unwrap(),
                member
            );

            // The same beside a live host's socket.
            if ["colour", "folded"].contains(&field) {
                let mut look = json!({"colour": 1, "folded": true});
                look[field] = value.clone();
                let beside = socket.with_extension(super::super::LEAD);
                std::fs::write(&beside, look.to_string()).unwrap();
                let look = super::super::lead_kept(&socket).expect("the other value is read");
                assert_eq!(
                    (look.colour, look.folded),
                    (colour, folded),
                    "{field} {value}"
                );
            }
        }
    }

    /// A lock come free says its host ended, but not that the socket beside it was that host's:
    /// one whose bind failed, at a name a host from before locks still listens at, leaves a free
    /// lock there that never said it bound anything. Taking the entry away then cost a live
    /// program its socket (noend fixes' review, 2).
    #[test]
    fn a_free_lock_that_never_said_it_bound_the_socket_leaves_the_entry() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("sessions");
        let (socket, _) = left_entry(&folder, false);
        std::fs::write(socket.with_extension("lock"), "").unwrap();
        left_running(&folder);
        assert!(socket.exists(), "the socket was taken away");
        assert!(socket.with_extension("json").exists(), "its notes went");

        // Nor one that says it bound another socket.
        std::fs::write(socket.with_extension("lock"), "1 2\n").unwrap();
        left_running(&folder);
        assert!(socket.exists(), "the socket was taken away");
    }

    /// A look at what's left never waits on its lock: a FIFO there with no writer held the
    /// broker's look for good, as opening one waits for a writer (noend fixes' review, 4).
    #[test]
    fn a_fifo_at_a_lock_never_holds_up_the_look() {
        use std::os::unix::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("sessions");
        let (socket, _) = left_entry(&folder, false);
        let fifo = std::ffi::CString::new(
            socket
                .with_extension("lock")
                .into_os_string()
                .into_encoded_bytes(),
        )
        .unwrap();
        // SAFETY: makes a FIFO at a path of this test's own.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        let (done, looked) = std::sync::mpsc::channel();
        let at = folder.clone();
        std::thread::spawn(move || {
            let _ = done.send(left_running(&at));
        });
        let found = looked.recv_timeout(Duration::from_secs(5));
        assert!(found.is_ok(), "the look waited on the FIFO");
        assert!(
            socket.exists(),
            "an entry that can't be told was taken away"
        );
        // Whatever still waits on it is let go.
        let _ = std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(socket.with_extension("lock"));
    }

    /// Once the program is reaped, its number is free for the system to give another, and its
    /// group's with it: a stop or its later kill then signals nothing (noend fixes' review, 3).
    #[test]
    fn a_reaped_program_is_never_signalled() {
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let program = Program {
            pid: Some(child.id()),
            reaped: Mutex::new(false),
        };
        program.wait(|| !matches!(child.try_wait(), Ok(None)));
        assert!(!program.signal(0), "a reaped program was signalled");

        // One still running is.
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let program = Program {
            pid: Some(child.id()),
            reaped: Mutex::new(false),
        };
        assert!(program.signal(libc::SIGKILL));
        program.wait(|| !matches!(child.try_wait(), Ok(None)));
    }

    /// A program whose end can't be waited for is still stopped: the waiter waited for it under
    /// the lock a signal takes, which kept every stop from it (noend 259c30a9 review, earlier 3).
    /// A look at whether the program has ended that fails is no end: the program was taken
    /// for reaped while it ran, and no stop reached it again (noend final review, 5).
    #[test]
    fn a_failed_look_at_the_program_is_no_end() {
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let program = Arc::new(Program {
            pid: Some(child.id()),
            reaped: Mutex::new(false),
        });
        let waiter = program.clone();
        let failed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let failing = failed.clone();
        let waited = std::thread::spawn(move || {
            waiter.wait_with(
                |_| Err(io::Error::from_raw_os_error(libc::EINVAL)),
                || {
                    // The first look fails, the program still running.
                    let first = !failing.swap(true, Ordering::SeqCst);
                    let tried = child.try_wait().map(|status| status.is_some());
                    ended_by(if first {
                        Err(io::Error::from_raw_os_error(libc::EINTR))
                    } else {
                        tried
                    })
                },
            );
        });
        let began = Instant::now();
        while !failed.load(Ordering::SeqCst) {
            assert!(began.elapsed() < Duration::from_secs(5), "never looked");
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(50));
        assert!(
            program.signal(libc::SIGKILL),
            "a failed look was taken for the program's end"
        );
        let began = Instant::now();
        while !waited.is_finished() {
            assert!(
                began.elapsed() < Duration::from_secs(5),
                "the program was never reaped"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_program_whose_end_cant_be_told_is_still_stopped() {
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let program = Arc::new(Program {
            pid: Some(child.id()),
            reaped: Mutex::new(false),
        });
        let waiter = program.clone();
        let waited = std::thread::spawn(move || {
            waiter.wait_with(
                |_| Err(io::Error::from_raw_os_error(libc::EINVAL)),
                || !matches!(child.try_wait(), Ok(None)),
            );
        });
        std::thread::sleep(Duration::from_millis(300));
        let (sent, said) = std::sync::mpsc::channel();
        let stopper = program.clone();
        std::thread::spawn(move || {
            let _ = sent.send(stopper.signal(libc::SIGKILL));
        });
        assert_eq!(
            said.recv_timeout(Duration::from_secs(5)),
            Ok(true),
            "the stop never reached the program"
        );
        let began = Instant::now();
        while !waited.is_finished() {
            assert!(
                began.elapsed() < Duration::from_secs(5),
                "the program was never reaped"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A start answers only for the host at a name that's still its own, and lets go only of
    /// its own: once its host failed and the name was let go, another start's host there was
    /// taken for its, and another's reservation there taken away (noend 259c30a9 review, 1).
    /// A start whose host still holds its name, before it has said it started anything, as
    /// one paused there, is never said to have run nothing: an inconclusive look at whether
    /// the host runs once let its start run the program itself (noend d7a28be9 review, 3).
    #[test]
    fn a_start_whose_host_holds_its_name_is_never_said_to_have_run_nothing() {
        use std::os::fd::AsRawFd;
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("held");
        ensure_private(&folder).unwrap();
        let reservation = reserve(&folder, ["n".to_string()], "token").unwrap();
        let lock = folder.join("n.lock");
        // The host, holding the name.
        let host = std::fs::OpenOptions::new().read(true).open(&lock).unwrap();
        // SAFETY: a lock on a descriptor this test owns.
        assert_eq!(
            unsafe { libc::flock(host.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) },
            0
        );
        let said = without_host(reservation, io::Error::other("it ended"));
        assert!(
            launched(&said),
            "a start whose host held its name was said to have run nothing: {said}"
        );
        assert!(lock.exists(), "the name was let go while its host held it");
    }

    /// A lock whose host's words ran together, as its word on the socket it bound written only
    /// in part and the launch mark after it, is never read as saying nothing started: no line
    /// was the mark, and its start ran the program again in its place (9502151b review, lock).
    #[test]
    fn a_lock_whose_words_ran_together_is_never_taken_to_say_nothing_started() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("held");
        ensure_private(&folder).unwrap();
        let reservation = reserve(&folder, ["n".to_string()], "token").unwrap();
        std::fs::write(folder.join("n.lock"), "123 4launched\n").unwrap();
        let said = without_host(reservation, io::Error::other("it never answered"));
        assert!(
            launched(&said),
            "a lock whose words ran together was read as nothing started: {said}"
        );
    }

    /// A start that couldn't take its notes away is never said to have run nothing, though it
    /// holds its name's lock and the lock says nothing started: a host that comes later, its
    /// launcher only slow, takes the name and runs what the notes say, and App ran it again
    /// itself (972979ce review, 3).
    #[test]
    fn a_start_whose_notes_cant_be_taken_away_is_never_said_to_have_run_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("held");
        ensure_private(&folder).unwrap();
        let reservation = reserve(&folder, ["n".to_string()], "token").unwrap();
        let notes = folder.join("n.json");
        std::fs::write(&notes, "{}").unwrap();
        let private = |mode| {
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        private(0o500);
        let said = without_host(reservation, io::Error::other("it never answered"));
        private(0o700);
        assert!(notes.exists(), "the notes were taken away all the same");
        assert!(
            launched(&said),
            "a start whose notes stayed was said to have run nothing: {said}"
        );
    }

    /// Only a socket and a folder of one's own, the folder private, are joined without a
    /// token (noend d7a28be9 review, 1).
    #[test]
    fn only_a_private_folder_and_socket_of_ones_own_are_joined_without_a_token() {
        let ours = Unproven {
            socket: true,
            socket_owner: 501,
            folder: true,
            folder_owner: 501,
            folder_mode: 0o40700,
        };
        assert!(ours.joins(501));
        for (what, seen) in [
            (
                "another's socket",
                Unproven {
                    socket_owner: 0,
                    ..ours
                },
            ),
            (
                "another's folder",
                Unproven {
                    folder_owner: 0,
                    ..ours
                },
            ),
            (
                "a folder others get into",
                Unproven {
                    folder_mode: 0o40755,
                    ..ours
                },
            ),
            (
                "a link at the socket",
                Unproven {
                    socket: false,
                    ..ours
                },
            ),
            (
                "a link at the folder",
                Unproven {
                    folder: false,
                    ..ours
                },
            ),
        ] {
            assert!(!seen.joins(501), "{what} was joined without a token");
        }
    }

    #[test]
    fn a_start_reaches_and_lets_go_of_only_its_own_name() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("held");
        ensure_private(&folder).unwrap();
        let mine = reserve(&folder, ["n".to_string()], "token").unwrap();
        // Its name let go, and taken by another start, whose host serves there.
        std::fs::remove_file(folder.join("n.lock")).unwrap();
        let theirs = reserve(&folder, ["n".to_string()], "token").unwrap();
        std::fs::write(folder.join("n.json"), "theirs").unwrap();
        let listener = UnixListener::bind(folder.join("n.sock")).unwrap();
        listener.set_nonblocking(true).unwrap();
        assert!(mine.connect().is_err(), "the start took another's host");
        assert!(
            listener
                .accept()
                .is_err_and(|e| e.kind() == io::ErrorKind::WouldBlock),
            "the start reached another's host"
        );
        // Their host gone, with nothing at the socket: the start that failed still lets go of
        // nothing of theirs.
        drop(listener);
        std::fs::remove_file(folder.join("n.sock")).unwrap();
        mine.give_up();
        assert!(
            folder.join("n.json").exists(),
            "their notes were taken away"
        );
        assert!(folder.join("n.lock").exists(), "their lock was taken away");
        theirs.give_up();
        assert!(!folder.join("n.json").exists());
        assert!(!folder.join("n.lock").exists());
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
        // As the system lets go of it when a host ends: free, whatever another test's child has.
        held.unwrap().unlock().unwrap();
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

    /// A look that let go of an ended host's lock leaves it free for the next, though a process
    /// being started has it open still: it has all this one's files till it runs its program. One
    /// open looks twice, and the agent wasn't offered. A second handle stands in for the process.
    #[test]
    fn a_lock_a_look_let_go_of_is_free_though_a_child_has_it_still() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("sessions");
        let (socket, host) = left_entry(&folder, true);
        host.unwrap().unlock().unwrap();
        let path = socket.with_extension(LOCK);
        let look = locked(open_lock(&path).unwrap(), &path).unwrap();
        let child = look.try_clone().unwrap();
        left_running(&folder);
        assert!(socket.exists(), "taken away under another look");
        drop(look);
        left_running(&folder);
        assert!(!socket.exists(), "an entry whose host is gone stayed");
        drop(child);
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

    /// Where the word to stop never got to a host, what it still says is read before its agent is
    /// named as what may still run, however late that comes; and it's named as soon as the host
    /// has gone without a word of its program's end.
    #[test]
    fn an_end_read_long_after_the_word_to_stop_failed_is_still_heard() {
        for ends in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let socket = dir.path().join("9-9.sock");
            let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
            let (go, told) = std::sync::mpsc::channel::<()>();
            let host = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream.write_all(&frame(IDENT, b"itstoken")).unwrap();
                told.recv().unwrap();
                // It reads nothing that's sent, and speaks late.
                std::thread::sleep(Duration::from_millis(300));
                if ends {
                    stream.write_all(&frame(EXITED, &[])).unwrap();
                }
            });
            let held = Held::connect_as(&socket, Some("itstoken")).unwrap();
            held.listen(Discards, || {}).unwrap();
            // Its queue is full, so the word is refused.
            (held.out.clone())
                .write_all(&vec![0; crate::outbox::MOST])
                .unwrap();
            held.stop("lead");
            go.send(()).unwrap();
            let began = Instant::now();
            let left = crate::last_words::finish(dir.path(), Duration::from_secs(30));
            assert!(began.elapsed() < Duration::from_secs(30), "ends: {ends}");
            let left: Vec<String> = left.into_iter().map(|(name, _)| name).collect();
            assert_eq!(left.is_empty(), ends, "{left:?}");
            host.join().unwrap();
        }
    }

    /// A quit's mark that can't be read back proves nothing: the notes stay beside the socket,
    /// and it isn't kept (codex-review on #360, 3).
    #[test]
    fn a_quits_mark_that_cant_be_read_back_leaves_the_notes_where_they_are() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        for (case, meddle) in [("gone", true), ("unreadable", false)] {
            let folder = dir.path().join(case);
            let (socket, _held) = left_entry(&folder, true);
            let notes = std::fs::read(socket.with_extension("json")).unwrap();
            let kept = keep_to_quit(&socket, None, "-its", |mark| {
                if meddle {
                    std::fs::remove_file(mark).unwrap();
                } else {
                    let none = std::fs::Permissions::from_mode(0o000);
                    std::fs::set_permissions(mark, none).unwrap();
                }
            });
            assert!(kept.is_err(), "{case}: kept unproven");
            assert_eq!(std::fs::read(socket.with_extension("json")).unwrap(), notes);
            let aside = folder.join(super::super::STOPPED).join("1-2.json");
            assert!(!aside.exists(), "{case}");
        }
    }

    /// An end seen takes away a move's mark, and its own quit's, and none that's another's,
    /// says something else, or can't be read (codex-review on #360, 3).
    #[test]
    fn an_end_seen_takes_away_only_a_mark_read_to_be_its_own() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        for (case, said, mode, goes) in [
            ("move", "", 0o600, true),
            ("own", "quit its", 0o600, true),
            ("another", "quit another", 0o600, false),
            // Its own name beside another launch's record, whose end this isn't.
            ("beside its", "quit its", 0o600, true),
            ("beside another", "quit its", 0o600, false),
            ("malformed", "what", 0o600, false),
            ("unreadable", "quit another", 0o000, false),
        ] {
            let folder = dir.path().join(case);
            let aside = folder.join(super::super::STOPPED);
            ensure_private(&folder).unwrap();
            ensure_private(&aside).unwrap();
            let mark = aside.join("1-2.unsure");
            std::fs::write(&mark, said).unwrap();
            if let Some(whose) = case.strip_prefix("beside ") {
                let notes = format!(r#"{{"id":"{whose}"}}"#);
                std::fs::write(mark.with_extension("json"), notes).unwrap();
            }
            std::fs::set_permissions(&mark, std::fs::Permissions::from_mode(mode)).unwrap();
            seen_ended(&folder.join("1-2.sock"), "its");
            assert_eq!(!mark.exists(), goes, "{case}");
        }
    }

    /// Whether a record may still run, and who told it to end, are one look: its host taking
    /// the mark away while the rest is read once left a quit's called a move's, for good
    /// (codex-review on #360, 4).
    #[test]
    fn a_mark_that_goes_as_its_record_is_read_is_still_known_for_a_quits() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("held");
        let (socket, _held) = left_entry(&folder, true);
        let notes = socket.with_extension("json");
        let mut said: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&notes).unwrap()).unwrap();
        said["id"] = "its".into();
        std::fs::write(&notes, said.to_string()).unwrap();
        keep_to_quit(&socket, Some("its"), "its", |_| {}).unwrap();
        std::fs::remove_file(&socket).unwrap();
        let mut found = stopped_by(&folder, |notes| {
            std::fs::remove_file(notes.with_extension("unsure")).unwrap();
        });
        let record = &mut found[0];
        assert!(record.unsure);
        assert_eq!(record.asked, Some(Asked::Quit("its".into())));
        assert!(record.look_again().is_err(), "it changed since");
        assert!(!record.unsure && record.asked.is_none());
    }

    /// A record aside in `folder` whose notes name `id` and whose mark names `launch`, both a
    /// minute old, so the quit's own word has had its time: where its host's socket would be.
    fn asked_to_stop(folder: &Path, id: &str, launch: &str) -> (PathBuf, PathBuf) {
        let aside = folder.join(super::super::STOPPED);
        ensure_private(folder).unwrap();
        ensure_private(&aside).unwrap();
        std::fs::write(aside.join("1-2.json"), format!(r#"{{"id":"{id}"}}"#)).unwrap();
        let mark = aside.join("1-2.unsure");
        std::fs::write(&mark, format!("quit {launch}")).unwrap();
        let old = std::time::SystemTime::now() - Duration::from_secs(60);
        let file = std::fs::File::options().write(true).open(&mark).unwrap();
        file.set_modified(old).unwrap();
        (folder.join("1-2.sock"), mark)
    }

    /// Stands in for the host that says `id` at `socket`: `greets` on each connection, and says
    /// how often it was told to stop, `told` being called each time and the connection let go.
    fn stands_in(
        socket: &Path,
        id: &str,
        greets: impl Fn(&mut UnixStream) + Send + 'static,
        told: impl Fn() + Send + 'static,
    ) -> (Arc<AtomicBool>, std::thread::JoinHandle<usize>) {
        let listener = UnixListener::bind(socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        let (over, id) = (Arc::new(AtomicBool::new(false)), id.to_string());
        let ends = over.clone();
        let host = std::thread::spawn(move || {
            let mut count = 0;
            while !ends.load(Ordering::SeqCst) {
                let Ok((mut stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                };
                stream.set_nonblocking(false).unwrap();
                let _ = send_frame(&mut stream, IDENT, id.as_bytes());
                greets(&mut stream);
                while let Ok((kind, _)) = read_frame(&mut stream) {
                    if kind == KILL {
                        count += 1;
                        told();
                        break;
                    }
                }
            }
            count
        });
        (over, host)
    }

    fn says_it_settles(stream: &mut UnixStream) {
        let _ = send_frame(stream, SETTLES, &[]);
    }

    /// The word to stop is said again only where the record, its mark and the host all name one
    /// launch, looked at once more just before it's sent (codex-review on #360, 1).
    #[test]
    fn a_stop_is_said_again_only_to_the_launch_its_record_names() {
        let dir = tempfile::tempdir().unwrap();
        for (case, record, host) in [
            ("another's record", "a", "b"),
            ("another listens", "b", "c"),
            ("settled meanwhile", "b", "b"),
        ] {
            let folder = dir.path().join(case.replace(' ', "-"));
            let (socket, mark) = asked_to_stop(&folder, record, "b");
            let (over, host) = stands_in(&socket, host, says_it_settles, || {});
            let again = Arc::new(Again::default());
            let going = Arc::downgrade(&again);
            let place = socket.clone();
            let telling = std::thread::spawn(move || {
                tell_again(&place, "b", "Codex", &going, || {
                    // In that case alone: gone in each, it was what kept the others from being told.
                    if case == "settled meanwhile" {
                        let _ = std::fs::remove_file(&mark);
                    }
                });
            });
            std::thread::sleep(Duration::from_secs(3));
            assert!(!again.told(), "{case}");
            assert_eq!(again.over(), case == "settled meanwhile", "{case}");
            drop(again);
            telling.join().unwrap();
            over.store(true, Ordering::SeqCst);
            assert_eq!(host.join().unwrap(), 0, "{case}: told to stop");
        }
    }

    /// A host that settles its record and goes before it's heard has its agent's end proven all
    /// the same, after it was told again; that it had run on is said only where its program was
    /// known to be there. A fault that passes doesn't end the telling (codex-review on #360, 5
    /// and 6).
    #[test]
    fn an_end_settled_after_the_word_and_never_heard_is_known() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        for known in [false, true] {
            let folder = dir.path().join(format!("known-{known}"));
            let (socket, mark) = asked_to_stop(&folder, "b", "b");
            if known {
                let pid = std::process::id().to_string();
                std::fs::write(mark.with_extension("pid"), pid).unwrap();
            }
            let mode = std::fs::Permissions::from_mode;
            std::fs::set_permissions(&mark, mode(0o000)).unwrap();
            let settled = mark.clone();
            let (over, host) = stands_in(&socket, "b", says_it_settles, move || {
                std::fs::remove_file(&settled).unwrap();
            });
            let again = Arc::new(Again::default());
            assert!(stop_again(
                socket,
                "b".into(),
                "Codex".into(),
                Arc::downgrade(&again)
            ));
            std::thread::sleep(Duration::from_millis(300));
            assert!(!again.told(), "told by a mark nobody could read");
            std::fs::set_permissions(&mark, mode(0o600)).unwrap();
            let start = std::time::Instant::now();
            while !again.over() {
                assert!(start.elapsed() < Duration::from_secs(20), "never known");
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!((again.told(), again.ran_on()), (true, known));
            over.store(true, Ordering::SeqCst);
            assert_eq!(host.join().unwrap(), 1);
        }
    }

    /// One whose program had ended is only settled, however late it says so behind what it kept:
    /// it's neither told to stop nor said to have run on (codex-review on #360, 6).
    #[test]
    fn an_end_behind_a_slow_replay_isnt_taken_for_running_on() {
        let dir = tempfile::tempdir().unwrap();
        let (socket, mark) = asked_to_stop(&dir.path().join("held"), "b", "b");
        let pid = std::process::id().to_string();
        std::fs::write(mark.with_extension("pid"), pid).unwrap();
        let slowly = |stream: &mut UnixStream| {
            for _ in 0..8 {
                std::thread::sleep(Duration::from_millis(100));
                let _ = send_frame(stream, OUTPUT, b"earlier");
            }
            let _ = send_frame(stream, SETTLES, &[]);
            let _ = send_frame(stream, EXITED, &[]);
        };
        let (over, host) = stands_in(&socket, "b", slowly, || {});
        let again = Arc::new(Again::default());
        tell_again(&socket, "b", "Codex", &Arc::downgrade(&again), || {});
        assert!(again.over() && !again.told() && !again.ran_on());
        assert!(!mark.exists(), "not settled");
        over.store(true, Ordering::SeqCst);
        drop(again);
        assert_eq!(host.join().unwrap(), 0);
    }

    /// A crash as the mark was made leaves it a second name, `making`; that, or anybody's file at
    /// that name, is never written into nor taken away (codex-review on #360, 3).
    #[test]
    fn a_leftover_of_the_marks_making_is_never_written_into() {
        let dir = tempfile::tempdir().unwrap();
        for linked in [true, false] {
            let folder = dir.path().join(format!("linked-{linked}"));
            let (socket, mark) = asked_to_stop(&folder, "b", "b");
            let making = mark.with_extension("making");
            if linked {
                std::fs::hard_link(&mark, &making).unwrap();
            } else {
                std::fs::remove_file(&mark).unwrap();
                std::fs::write(&making, "somebody's").unwrap();
            }
            let before = std::fs::read(&making).unwrap();
            std::fs::write(socket.with_extension("json"), r#"{"id":"b"}"#).unwrap();
            std::fs::write(socket.with_extension("agent"), "a newer word").unwrap();
            keep_to_quit(&socket, Some("b"), "b", |_| {}).unwrap();
            assert_eq!(Asked::at(&mark), Some(Asked::Quit("b".into())));
            assert_eq!(std::fs::read(&making).unwrap(), before);
            let word = std::fs::read(mark.with_extension("agent")).unwrap();
            assert_eq!(word, b"a newer word");
            let names = std::fs::read_dir(mark.parent().unwrap()).unwrap();
            let left = names
                .flatten()
                .filter(|entry| entry.path().extension().is_some_and(|e| e == "making"));
            assert_eq!(left.count(), 1, "its own scratch was left");
        }
    }

    /// The most memory this process has held, in bytes.
    fn most_held() -> u64 {
        // SAFETY: all zeros is a whole `rusage`, which the call fills.
        let used = unsafe {
            let mut used: libc::rusage = std::mem::zeroed();
            assert_eq!(libc::getrusage(libc::RUSAGE_SELF, &mut used), 0);
            used
        };
        let unit = if cfg!(target_os = "macos") { 1 } else { 1024 };
        used.ru_maxrss as u64 * unit
    }

    /// A host from before `SETTLES`, whose program prints without end, is told to stop all the
    /// same, and none of what it prints is kept meanwhile (codex-review on #360). In a process of
    /// its own, whose memory is this test's alone.
    #[test]
    fn a_busy_hosts_output_isnt_kept_while_its_told_to_stop() {
        const ALONE: &str = "CELLIX_TEST_ALONE";
        const PRINTS: usize = 256 << 20;
        if std::env::var_os(ALONE).is_none() {
            let test = std::thread::current().name().unwrap().to_string();
            let mut alone = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", &test, "--nocapture"])
                .env(ALONE, "1")
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            let start = std::time::Instant::now();
            let ended = loop {
                if alone.try_wait().unwrap().is_some() {
                    break true;
                }
                if start.elapsed() > Duration::from_secs(90) {
                    let _ = alone.kill();
                    break false;
                }
                std::thread::sleep(Duration::from_millis(50));
            };
            let out = alone.wait_with_output().unwrap();
            assert!(ended && out.status.success(), "ended {ended}: {out:?}");
            // A name that fits none passes too, having run nothing.
            let said = String::from_utf8_lossy(&out.stdout);
            assert!(said.contains("1 passed"), "SET-UP: it ran no test: {said}");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (socket, mark) = asked_to_stop(&dir.path().join("held"), "b", "b");
        let sent = Arc::new(AtomicUsize::new(0));
        let sending = sent.clone();
        let prints = move |stream: &mut UnixStream| {
            let some = vec![b'x'; 64 << 10];
            while sending.load(Ordering::SeqCst) < PRINTS
                && send_frame(stream, OUTPUT, &some).is_ok()
            {
                sending.fetch_add(some.len(), Ordering::SeqCst);
            }
        };
        let (over, host) = stands_in(&socket, "b", prints, move || {
            let _ = std::fs::remove_file(&mark);
        });
        let again = Arc::new(Again::default());
        let before = most_held();
        tell_again(&socket, "b", "Codex", &Arc::downgrade(&again), || {});
        let more = most_held().saturating_sub(before);
        assert!(again.told() && again.over() && !again.ran_on());
        assert!(sent.load(Ordering::SeqCst) >= PRINTS, "SET-UP: too slow");
        assert!(more < 64 << 20, "{more} bytes were kept");
        over.store(true, Ordering::SeqCst);
        assert_eq!(host.join().unwrap(), 1);
    }

    /// A host that takes the word to stop and then neither answers nor lets go keeps nobody
    /// waiting once the workspace goes (codex-review on #360).
    #[test]
    fn a_host_that_never_answers_is_let_go_with_the_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let (socket, _mark) = asked_to_stop(&dir.path().join("held"), "b", "b");
        let (release, held) = std::sync::mpsc::channel::<()>();
        let (heard, told) = std::sync::mpsc::channel();
        let (over, host) = stands_in(&socket, "b", says_it_settles, move || {
            heard.send(()).unwrap();
            // The connection stays open meanwhile.
            let _ = held.recv();
        });
        let again = Arc::new(Again::default());
        let going = Arc::downgrade(&again);
        let telling = std::thread::spawn(move || {
            tell_again(&socket, "b", "Codex", &going, || {});
        });
        told.recv_timeout(Duration::from_secs(20)).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert!(!telling.is_finished(), "SET-UP: it waits for no answer");
        drop(again);
        let start = std::time::Instant::now();
        while !telling.is_finished() {
            assert!(start.elapsed() < Duration::from_secs(10), "it waits on");
            std::thread::sleep(Duration::from_millis(10));
        }
        telling.join().unwrap();
        over.store(true, Ordering::SeqCst);
        drop(release);
        assert_eq!(host.join().unwrap(), 1);
    }
}
