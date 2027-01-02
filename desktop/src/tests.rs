use super::*;
use egui::{Event, RawInput, Rect, Shape, pos2, vec2};

pub(crate) fn headless(
    ctx: &Context,
    input: RawInput,
    draw: impl FnMut(&mut Ui),
) -> egui::FullOutput {
    let mut output = ctx.run_ui(input, draw);
    // Inspect paint shapes without uploading the glyph atlas to a GPU.
    output.textures_delta.clear();
    output
}

/// Stops what a test's workspaces left running once dropped, the test done or failed, as the
/// person does: `cellix server stop` on each folder, through `program` with `env`, then any
/// session still held in `cache`, through its host. Cellix ends no session by itself, so what a
/// test started would run on after it.
#[cfg(unix)]
pub(crate) struct StopWhatRuns {
    program: PathBuf,
    env: Vec<(&'static str, PathBuf)>,
    folders: Vec<PathBuf>,
    cache: PathBuf,
    /// What the test began with, seen as this was made (`Began`).
    began: Option<Began>,
}

#[cfg(unix)]
impl StopWhatRuns {
    /// What stops the servers of `folders` through `program` with `env`, then what's held in
    /// `cache`, seen now, as the test begins.
    pub(crate) fn new(
        program: PathBuf,
        env: Vec<(&'static str, PathBuf)>,
        folders: Vec<PathBuf>,
        cache: PathBuf,
    ) -> Self {
        // Made now if the test hasn't yet, so that what it is is known from the start.
        let _ = std::fs::create_dir_all(&cache);
        let began = Began::now(&cache);
        Self {
            program,
            env,
            folders,
            cache,
            began,
        }
    }
}

/// What a test began with: its cache, a folder itself of this user's, by the file it is, and
/// the hosts already in it, by their tokens, which are another's. What it left is stopped only
/// in that very cache, and only what came after: a cache replaced since by another folder of
/// this user's, or reached through a parent redirected since, had its genuine hosts told to
/// stop (972979ce review, 6).
#[cfg(unix)]
pub(crate) struct Began {
    cache: (u64, u64),
    /// The tokens of every host's notes, socket bound or not: None where any couldn't be read,
    /// and nothing is then stopped by its token (9502151b review, partial inventory).
    before: Option<Vec<String>>,
}

#[cfg(unix)]
impl Began {
    /// What `cache` is now, if it's a folder itself of this user's.
    pub(crate) fn now(cache: &std::path::Path) -> Option<Self> {
        use std::os::unix::fs::MetadataExt;
        if !anchored(cache) {
            return None;
        }
        let seen = std::fs::symlink_metadata(cache).ok()?;
        Some(Self {
            cache: (seen.dev(), seen.ino()),
            before: tokens_in(cache),
        })
    }

    /// Whether `cache` is still the one the test began with.
    fn still(&self, cache: &std::path::Path) -> bool {
        Self::now(cache).is_some_and(|now| now.cache == self.cache)
    }
}

#[cfg(unix)]
impl Drop for StopWhatRuns {
    fn drop(&mut self) {
        use std::time::{Duration, Instant};
        // Only through the cache the test began with: see `Began`.
        if !self.began.as_ref().is_some_and(|b| b.still(&self.cache)) {
            return;
        }
        let until = Instant::now() + Duration::from_secs(10);
        for folder in &self.folders {
            let stop = std::process::Command::new(&self.program)
                .args(["server", "stop"])
                .arg(folder)
                .arg("--yes")
                .envs(self.env.iter().map(|(name, value)| (*name, value)))
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
            // A stop that hangs is ended by its own handle once the cleanup's time is up.
            if let Ok(mut stop) = stop {
                while stop.try_wait().is_ok_and(|ended| ended.is_none()) && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(20));
                }
                let _ = stop.kill();
                let _ = stop.wait();
            }
        }
        stop_held(&self.cache, self.began.as_ref());
    }
}

/// Stops each session still held in `cache` through the host that holds it, which knows its
/// program by its own handle on it, never by a pid: the number beside the socket may be another
/// program's by now. It's the frame `Held::kill` sends: `k` and a length of nothing. Only what's
/// in the cache itself is reached, never through a link, there or above it (noend final review,
/// 7), and only a host that says first the token its notes name, as Cellix's host does: another
/// at its path never gets the word. Each is seen to end by the connection it was sent that on
/// closing, never by what's at its path: another can be bound there by then (noend 259c30a9
/// review, 3). Waits up to ten seconds in all, and a second for each to say who it is.
/// Nothing is reached but in the cache `began` saw as the test began, and nothing that was in
/// it then (`Began`).
#[cfg(unix)]
pub(crate) fn stop_held(cache: &std::path::Path, began: Option<&Began>) {
    use std::io::{Read, Write};
    use std::os::unix::fs::FileTypeExt;
    use std::time::{Duration, Instant};
    let a_folder = |path: &std::path::Path| {
        std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_dir())
    };
    let sessions = cache.join("cellix/sessions");
    let Some(began) = began.filter(|b| b.still(cache)) else {
        return;
    };
    let Some(before) = began.before.as_ref() else {
        return;
    };
    if !a_folder(&cache.join("cellix")) || !a_folder(&sessions) {
        return;
    }
    // Two seconds for every host to say who it is, all of them together.
    let answered_by = Instant::now() + Duration::from_secs(2);
    let mut held = Vec::new();
    for folder in std::fs::read_dir(&sessions).into_iter().flatten().flatten() {
        if !folder.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        for file in std::fs::read_dir(folder.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            let socket = file.path();
            if socket.extension().is_none_or(|e| e != "sock")
                || !file.file_type().is_ok_and(|kind| kind.is_socket())
            {
                continue;
            }
            let Some(id) = token_beside(&socket).filter(|id| !before.contains(id)) else {
                continue;
            };
            let left = answered_by.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            if let Some(mut host) = connect_within(&socket, left.min(Duration::from_secs(1)))
                && says(&mut host, &id, answered_by)
            {
                let _ = host.set_write_timeout(Some(Duration::from_secs(1)));
                if host.write_all(b"k\0\0\0\0").is_ok() {
                    held.push(host);
                }
            }
        }
    }
    let until = Instant::now() + Duration::from_secs(10);
    for mut host in held {
        let _ = host.set_read_timeout(Some(Duration::from_millis(100)));
        let mut sent = [0; 4096];
        while Instant::now() < until {
            match host.read(&mut sent) {
                Ok(0) => break,
                Ok(_) => {}
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(_) => break,
            }
        }
    }
}

/// The tokens of every host's notes in `cache`, socket bound or not: none at all where the
/// list isn't whole, as where notes couldn't be read, a folder or its entries couldn't be
/// listed, a socket has no notes beside it, or a token isn't one (Codex's 68ef337a review, 7).
/// No store at all holds nothing.
#[cfg(unix)]
fn tokens_in(cache: &std::path::Path) -> Option<Vec<String>> {
    let mut tokens = Vec::new();
    let folders = match std::fs::read_dir(cache.join("cellix/sessions")) {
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
                Some("json") => tokens.extend(token_in(&path)?),
                Some("sock") => {
                    std::fs::symlink_metadata(path.with_extension("json")).ok()?;
                }
                _ => {}
            }
        }
    }
    Some(tokens)
}

/// The token in the notes beside `socket`, which its host says first: read without waiting and
/// never through a link, as a FIFO there would hold the read up for good.
#[cfg(unix)]
fn token_beside(socket: &std::path::Path) -> Option<String> {
    token_in(&socket.with_extension("json")).flatten()
}

/// The token `notes` name: none where they name none, and nothing at all where they can't be
/// read, read without waiting and never through a link.
#[cfg(unix)]
fn token_in(notes: &std::path::Path) -> Option<Option<String>> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(notes)
        .ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut read = Vec::new();
    file.take(1 << 20).read_to_end(&mut read).ok()?;
    let read: serde_json::Value = serde_json::from_slice(&read).ok()?;
    // A token that isn't one is nothing known.
    match read.get("id") {
        Some(id) => Some(Some(id.as_str()?.to_string())),
        None => Some(None),
    }
}

/// Whether what answered on `host` says `id` first, as Cellix's host does: `n`, its length, and
/// the token, all of it by `by`, however slowly it comes: a second for each read took minutes
/// (noend d7a28be9 review, 7).
#[cfg(unix)]
fn says(host: &mut std::os::unix::net::UnixStream, id: &str, by: std::time::Instant) -> bool {
    let mut head = [0; 5];
    if !read_by(host, &mut head, by) || head[0] != b'n' {
        return false;
    }
    let length = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if length != id.len() || length != TOKEN_LEN {
        return false;
    }
    let mut said = vec![0; length];
    read_by(host, &mut said, by) && said == id.as_bytes()
}

/// How long a token Cellix makes is: sixteen bytes, in hex (`cellix_agent::new_token`).
#[cfg(unix)]
const TOKEN_LEN: usize = 32;

/// Fills `buffer` from `host` by `by`.
#[cfg(unix)]
fn read_by(
    host: &mut std::os::unix::net::UnixStream,
    mut buffer: &mut [u8],
    by: std::time::Instant,
) -> bool {
    use std::io::Read;
    while !buffer.is_empty() {
        let left = by.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return false;
        }
        // macOS refuses a timeout once the host has closed, though what it said is there to read.
        let set = match host.set_read_timeout(Some(left)) {
            Err(e) if e.kind() == std::io::ErrorKind::InvalidInput => host.set_nonblocking(true),
            set => set,
        };
        if set.is_err() {
            return false;
        }
        match host.read(buffer) {
            Ok(0) => return false,
            Ok(read) => buffer = &mut buffer[read..],
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
    }
    true
}

/// Whether `cache` is the test's own: a folder itself of this user's. One that's a link leads to
/// another's, whose server and hosts are genuine, and they got the word to stop (noend d7a28be9
/// review, 6). Nothing is stopped through one.
#[cfg(unix)]
fn anchored(cache: &std::path::Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: geteuid only reads this process's user.
    let me = unsafe { libc::geteuid() };
    std::fs::symlink_metadata(cache).is_ok_and(|m| m.file_type().is_dir() && m.uid() == me)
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
    assert_eq!(Began::now(cache).and_then(|b| b.before), Some(Vec::new()));
    let sessions = cache.join("cellix/sessions");
    let project = sessions.join("p");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("1-1.json"), r#"{"id":"before"}"#).unwrap();
    assert_eq!(
        Began::now(cache).and_then(|b| b.before),
        Some(vec!["before".to_string()])
    );
    // A folder that can't be listed hides what's in it.
    let shut = sessions.join("q");
    std::fs::create_dir(&shut).unwrap();
    std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o000)).unwrap();
    let listed = Began::now(cache).and_then(|b| b.before);
    std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(listed, None, "a folder it couldn't list counted as empty");
    // A host whose notes aren't there says nothing of its token.
    let _bound = std::os::unix::net::UnixListener::bind(shut.join("2-2.sock")).unwrap();
    assert_eq!(
        Began::now(cache).and_then(|b| b.before),
        None,
        "a host with no notes counted as none"
    );
    std::fs::write(shut.join("2-2.json"), r#"{"id":"also before"}"#).unwrap();
    assert_eq!(
        Began::now(cache).and_then(|b| b.before).map(|t| t.len()),
        Some(2)
    );
    // Nor do notes whose token isn't one.
    std::fs::write(shut.join("2-2.json"), r#"{"id":7}"#).unwrap();
    assert_eq!(
        Began::now(cache).and_then(|b| b.before),
        None,
        "a token that isn't one counted as none"
    );
}

/// A connection to `socket`, given up after `wait`: on Linux a connect to a listener whose
/// queue is full waits for good, and a write timeout set once it's made can't bound that
/// (noend fixes' review, 5). One left waiting ends with the test's process.
#[cfg(unix)]
fn connect_within(
    socket: &std::path::Path,
    wait: std::time::Duration,
) -> Option<std::os::unix::net::UnixStream> {
    let (made, connected) = std::sync::mpsc::channel();
    let socket = socket.to_path_buf();
    std::thread::spawn(move || {
        let _ = made.send(std::os::unix::net::UnixStream::connect(socket));
    });
    connected.recv_timeout(wait).ok()?.ok()
}

/// A pid beside a socket may name another program by the time a test ends: the host's own
/// program may have ended while it waited to be seen, and the number gone to something else.
/// What a test left is ended through the host it started, never by a number a file names.
#[cfg(unix)]
#[test]
fn stopping_what_a_test_left_never_signals_a_pid_a_file_names() {
    let dir = tempfile::tempdir().unwrap();
    let sessions = dir.path().join("cellix/sessions/0123456789abcdef");
    std::fs::create_dir_all(&sessions).unwrap();
    let mut other = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    std::fs::write(sessions.join("left.pid"), other.id().to_string()).unwrap();
    drop(StopWhatRuns::new(
        "true".into(),
        Vec::new(),
        vec![dir.path().to_path_buf()],
        dir.path().to_path_buf(),
    ));
    let survived = other.try_wait().unwrap().is_none();
    let _ = other.kill();
    let _ = other.wait();
    assert!(survived, "the guard signalled a process a pid file named");
}

/// Whether anything that connected to `listener` was sent the word to stop.
#[cfg(unix)]
fn told_to_stop(listener: &std::os::unix::net::UnixListener) -> bool {
    use std::io::Read;
    listener.set_nonblocking(true).unwrap();
    let mut told = false;
    while let Ok((mut stream, _)) = listener.accept() {
        // Refused on macOS once the other end has gone, which reading then says.
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(200)));
        let mut said = Vec::new();
        let _ = stream.read_to_end(&mut said);
        told |= said.windows(5).any(|frame| frame == b"k\0\0\0\0");
    }
    told
}

/// A folder short enough for a socket's path under it. A runner's TMPDIR is long, and a path
/// past SUN_LEN, 104 bytes on macOS, can't be bound: 0.39.0's macOS CI failed these tests so.
#[cfg(unix)]
fn short_dir() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("cx")
        .tempdir_in("/tmp")
        .unwrap()
}

/// Stopping what a test left reaches only a host that says it's the one its notes name, and
/// only in the test's own cache: another listening at a session's path, or one a link in the
/// cache leads to, was told to stop (noend final review, 7).
#[cfg(unix)]
#[test]
fn stopping_what_a_test_left_reaches_only_its_own_hosts() {
    use std::os::unix::net::UnixListener;
    let dir = short_dir();
    let sessions = dir.path().join("cache/cellix/sessions/0123456789abcdef");
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::create_dir_all(dir.path().join("linked/cellix")).unwrap();
    // As the test begins.
    let cache_began = Began::now(&dir.path().join("cache"));
    let linked_began = Began::now(&dir.path().join("linked"));
    let notes = br#"{"name":"Terminal","argv":["sh"],"env":[],"folder":"/","size":[80,24],"pixels":[0,0],"member":null,"id":"0123456789abcdef0123456789abcdef"}"#;
    std::fs::write(sessions.join("1-2.json"), notes).unwrap();
    let another = UnixListener::bind(sessions.join("1-2.sock")).unwrap();
    // A cache whose sessions are a link elsewhere.
    let elsewhere = dir.path().join("elsewhere/0123456789abcdef");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::write(elsewhere.join("3-4.json"), notes).unwrap();
    let linked = UnixListener::bind(elsewhere.join("3-4.sock")).unwrap();
    std::os::unix::fs::symlink(
        dir.path().join("elsewhere"),
        dir.path().join("linked/cellix/sessions"),
    )
    .unwrap();
    stop_held(&dir.path().join("cache"), cache_began.as_ref());
    stop_held(&dir.path().join("linked"), linked_began.as_ref());
    assert!(
        !told_to_stop(&another),
        "another at a session's path was told to stop"
    );
    assert!(
        !told_to_stop(&linked),
        "a host through a link in the cache was told to stop"
    );
}

/// A stand-in for a genuine host at `socket`: each connection is told `token` first, as a host
/// says it, a byte each `pace`, and what's sent back is kept in what's returned.
#[cfg(unix)]
fn genuine_stand_in(
    socket: &std::path::Path,
    token: &str,
    pace: std::time::Duration,
) -> std::sync::Arc<std::sync::Mutex<Vec<u8>>> {
    use std::io::{Read, Write};
    let listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
    let mut said = vec![b'n'];
    said.extend((token.len() as u32).to_be_bytes());
    said.extend(token.as_bytes());
    let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let keeping = heard.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (said, keeping) = (said.clone(), keeping.clone());
            std::thread::spawn(move || {
                let mut stream = stream;
                if let Ok(mut reading) = stream.try_clone() {
                    std::thread::spawn(move || {
                        let mut buffer = [0; 256];
                        while let Ok(read) = reading.read(&mut buffer) {
                            if read == 0 {
                                break;
                            }
                            keeping.lock().unwrap().extend(&buffer[..read]);
                        }
                    });
                }
                for byte in said {
                    std::thread::sleep(pace);
                    if stream.write_all(&[byte]).is_err() {
                        return;
                    }
                }
                std::thread::sleep(std::time::Duration::from_secs(60));
            });
        }
    });
    heard
}

/// Notes naming `token`, and a stand-in for its genuine host, at `name` in `sessions`.
#[cfg(unix)]
fn genuine_session(
    sessions: &std::path::Path,
    name: &str,
    pace: std::time::Duration,
) -> std::sync::Arc<std::sync::Mutex<Vec<u8>>> {
    let token = "0123456789abcdef0123456789abcdef";
    let notes = format!(
        r#"{{"name":"Terminal","argv":["sh"],"env":[],"folder":"/","size":[80,24],"pixels":[0,0],"member":null,"id":"{token}"}}"#
    );
    std::fs::write(sessions.join(format!("{name}.json")), notes).unwrap();
    genuine_stand_in(&sessions.join(format!("{name}.sock")), token, pace)
}

/// What a test left is stopped by token only where its inventory as the test began was whole.
/// Notes there before their socket was bound, and notes that couldn't be read then, named hosts
/// that weren't the test's, and they were told to stop (9502151b review, partial inventory).
#[cfg(unix)]
#[test]
fn stopping_what_a_test_left_needs_every_hosts_notes_from_the_start() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let notes = |token: &str| {
        format!(
            r#"{{"name":"Terminal","argv":["sh"],"env":[],"folder":"/","size":[80,24],"pixels":[0,0],"member":null,"id":"{token}"}}"#
        )
    };
    let told = |heard: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>| {
        std::thread::sleep(std::time::Duration::from_millis(300));
        heard.lock().unwrap().windows(5).any(|f| f == b"k\0\0\0\0")
    };
    // Notes there as the test begins, their socket bound only after.
    let cache = dir.path().join("cache");
    let sessions = cache.join("cellix/sessions/0123456789abcdef");
    std::fs::create_dir_all(&sessions).unwrap();
    let token = "0123456789abcdef0123456789abcdef";
    std::fs::write(sessions.join("1-2.json"), notes(token)).unwrap();
    let began = Began::now(&cache);
    let heard = genuine_stand_in(&sessions.join("1-2.sock"), token, std::time::Duration::ZERO);
    stop_held(&cache, began.as_ref());
    assert!(
        !told(&heard),
        "a host whose notes were there before its socket was told to stop"
    );
    // Notes that can't be read as the test begins.
    let other = dir.path().join("other");
    let sessions = other.join("cellix/sessions/0123456789abcdef");
    std::fs::create_dir_all(&sessions).unwrap();
    let token = "fedcba9876543210fedcba9876543210";
    let file = sessions.join("3-4.json");
    std::fs::write(&file, notes(token)).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
    let began = Began::now(&other);
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    let heard = genuine_stand_in(&sessions.join("3-4.sock"), token, std::time::Duration::ZERO);
    stop_held(&other, began.as_ref());
    assert!(
        !told(&heard),
        "a host whose notes couldn't be read as the test began was told to stop"
    );
}

/// Stopping what a test left never goes through a cache that's a link, however genuine what's
/// in it: its host says the token its notes name, and got the word to stop (noend d7a28be9
/// review, 6).
#[cfg(unix)]
#[test]
fn stopping_what_a_test_left_never_goes_through_a_linked_cache() {
    let dir = short_dir();
    let sessions = dir
        .path()
        .join("elsewhere/cellix/sessions/0123456789abcdef");
    std::fs::create_dir_all(&sessions).unwrap();
    let heard = genuine_session(&sessions, "1-2", std::time::Duration::ZERO);
    let cache = dir.path().join("cache");
    std::os::unix::fs::symlink(dir.path().join("elsewhere"), &cache).unwrap();
    stop_held(&cache, Began::now(&cache).as_ref());
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(
        !heard.lock().unwrap().windows(5).any(|f| f == b"k\0\0\0\0"),
        "a host through a linked cache was told to stop"
    );
}

/// Stopping what a test left ends only what came after the test began, in the very cache it
/// began with: a host already in the cache as the test began, and one in a cache another folder
/// of this user's replaced since, both genuine and saying their tokens, were told to stop
/// (972979ce review, 6).
#[cfg(unix)]
#[test]
fn stopping_what_a_test_left_ends_only_what_came_after_it_began_in_its_own_cache() {
    let dir = short_dir();
    let told = |heard: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>| {
        std::thread::sleep(std::time::Duration::from_millis(300));
        heard.lock().unwrap().windows(5).any(|f| f == b"k\0\0\0\0")
    };
    // There as the test begins: another's.
    let cache = dir.path().join("cache");
    let sessions = cache.join("cellix/sessions/0123456789abcdef");
    std::fs::create_dir_all(&sessions).unwrap();
    let before = genuine_session(&sessions, "1-1", std::time::Duration::ZERO);
    drop(StopWhatRuns::new(
        "true".into(),
        Vec::new(),
        Vec::new(),
        cache.clone(),
    ));
    assert!(
        !told(&before),
        "a host there before the test began was told to stop"
    );
    // Another folder of this user's in the cache's place, once the test has begun.
    let second = dir.path().join("second");
    std::fs::create_dir(&second).unwrap();
    let stop = StopWhatRuns::new("true".into(), Vec::new(), Vec::new(), second.clone());
    std::fs::rename(&second, dir.path().join("second-before")).unwrap();
    let sessions = second.join("cellix/sessions/0123456789abcdef");
    std::fs::create_dir_all(&sessions).unwrap();
    let replaced = genuine_session(&sessions, "2-2", std::time::Duration::ZERO);
    drop(stop);
    assert!(
        !told(&replaced),
        "a host in a cache put in the test's own's place was told to stop"
    );
}

/// Stopping what a test left keeps to its time however slowly what answers says who it is: a
/// second for each read, and each of them, took minutes (noend d7a28be9 review, 7).
#[cfg(unix)]
#[test]
fn stopping_what_a_test_left_keeps_to_its_time() {
    let dir = short_dir();
    let sessions = dir.path().join("cache/cellix/sessions/0123456789abcdef");
    std::fs::create_dir_all(&sessions).unwrap();
    let cache_began = Began::now(&dir.path().join("cache"));
    for name in ["1-1", "1-2", "1-3"] {
        genuine_session(&sessions, name, std::time::Duration::from_millis(600));
    }
    let began = std::time::Instant::now();
    stop_held(&dir.path().join("cache"), cache_began.as_ref());
    assert!(
        began.elapsed() < std::time::Duration::from_secs(5),
        "stopping took {:?}",
        began.elapsed()
    );
}

pub(crate) fn frame(app: &mut Desktop, ctx: &Context, key: Option<(Modifiers, Key)>) -> String {
    let mut input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1024., 720.))),
        ..Default::default()
    };
    if let Some((modifiers, key)) = key {
        input.events.push(Event::ModifiersChanged(modifiers));
        input.events.push(Event::Key {
            key,
            modifiers,
            physical_key: None,
            pressed: true,
            repeat: false,
        });
    }
    let output = headless(ctx, input, |ui| app.draw(ui));
    output
        .shapes
        .into_iter()
        .filter_map(|s| match s.shape {
            Shape::Text(t) => Some(t.galley.text().to_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn desktop_shortcuts_drive_launcher_settings_and_workspaces() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    app.library.spaces.push("Research".into());
    let desktop = if ctx.os().is_mac() {
        Modifiers::COMMAND
    } else {
        Modifiers::CTRL | Modifiers::SHIFT
    };
    let text = frame(&mut app, &ctx, None);
    assert!(
        text.contains("Local folder") && text.contains("SSH connection"),
        "{text}"
    );
    for name in ["Personal", "Research"] {
        app.open(
            Bookmark {
                name: name.into(),
                space: name.into(),
                kind: Kind::Ssh,
                host: name.to_lowercase(),
                directory: "~".into(),
                ..Default::default()
            },
            Some("invalid".into()),
        );
    }
    app.select(0);
    let sidebar = frame(&mut app, &ctx, None);
    assert!(
        sidebar.contains("New machine")
            && sidebar.contains("Research")
            && !sidebar.contains("New space"),
        "{sidebar}"
    );
    assert!(frame(&mut app, &ctx, Some((desktop, Key::Num2))).contains("Research"));
    assert_eq!(app.space, "Research");
    assert!(frame(&mut app, &ctx, Some((desktop, Key::K))).contains("Switch workspace"));
    frame(&mut app, &ctx, Some((Modifiers::NONE, Key::Escape)));
    let settings = frame(&mut app, &ctx, Some((desktop, Key::Comma)));
    for word in [
        "Appearance",
        "This window",
        "This workspace",
        "This machine",
        "Cursor blinking",
        "Open a workspace on a compatible server",
    ] {
        assert!(settings.contains(word), "{settings}");
    }
}

#[test]
fn command_numbers_follow_open_workspaces_down_the_sidebar() {
    use egui::os::OperatingSystem::{Mac, Nix};
    for (os, shortcut) in [
        (Mac, Modifiers::COMMAND),
        (Nix, Modifiers::CTRL | Modifiers::SHIFT),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        ctx.set_os(os);
        let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
        let folder = |host: &str, name: &str| Bookmark {
            name: name.into(),
            space: "Personal".into(),
            kind: Kind::Ssh,
            host: host.into(),
            directory: format!("~/{name}"),
            ..Default::default()
        };
        // Open out of order. A saved folder isn't a tab and takes no number.
        app.library.bookmarks.push(folder("alpha", "Saved"));
        for (host, name) in [("beta", "Queue"), ("alpha", "Orchard"), ("alpha", "River")] {
            app.open(folder(host, name), Some("invalid".into()));
        }
        let sidebar = frame(&mut app, &ctx, None);
        let sidebar = sidebar.split_once("Quick search").unwrap().1;
        let row = |name| {
            sidebar
                .lines()
                .position(|line| line == name)
                .unwrap_or_else(|| panic!("Missing {name} in {sidebar}"))
        };
        assert!(
            row("Orchard") < row("River")
                && row("River") < row("Saved")
                && row("Saved") < row("Queue"),
            "{sidebar}"
        );
        for (key, name) in [
            (Key::Num1, "Orchard"),
            (Key::Num2, "River"),
            (Key::Num3, "Queue"),
            (Key::Num4, "Queue"),
        ] {
            frame(&mut app, &ctx, Some((shortcut, key)));
            assert_eq!(app.tabs[app.current].entry.name, name, "{os:?} {key:?}");
        }
    }
}

#[test]
fn remote_shell_never_interpolates_folder_as_code() {
    let mut b = Bookmark {
        kind: Kind::Ssh,
        host: "lab".into(),
        keepalive: None,
        space: "Work".into(),
        name: "SSH".into(),
        directory: "~/O'Neil $(false)".into(),
    };
    b.validate().unwrap();
    let mut shell = recovery::Recovery::new(workspace_shell(&b).unwrap(), None);
    let Some(recovery::Action::Launch { command, .. }) = shell.connect() else {
        panic!()
    };
    let args: Vec<_> = command
        .get_args()
        .map(|arg| arg.to_str().unwrap())
        .collect();
    assert_eq!(command.get_program(), "ssh");
    assert_eq!(args[1], "lab");
    assert!(args[2].contains(r#""$HOME"/'O'\''Neil $(false)'"#));
    assert!(matches!(profile(&b,Theme::Light),Profile::Ssh{theme,..} if theme=="light"));
}

#[test]
fn restore_skips_ordinary_shells_custom_commands_and_unverified_projects() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("profiles.json");
    let mut state = Library::load(&path).unwrap();
    state.restore = true;
    for kind in [Kind::Custom, Kind::Shell, Kind::Local, Kind::Ssh] {
        let b = Bookmark {
            kind,
            name: "Test".into(),
            space: "Work".into(),
            directory: dir.path().display().to_string(),
            host: "lab".into(),
            keepalive: None,
        };
        state.tabs.push((b, None));
    }
    state.save(&path).unwrap();
    let app = Desktop::load(path, &Context::default()).unwrap();
    assert!(app.tabs.is_empty());
}

/// Exercise the existing CLI without requiring the integration branch's --desktop mode.
#[cfg(all(unix, feature = "cli-smoke"))]
#[test]
fn current_cli_paints_file_contents_through_the_terminal_widget() {
    let cli = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../target/debug/cellix")
        .canonicalize()
        .expect("Build the repository CLI first");
    let dir = tempfile::tempdir().unwrap();
    let marker = "CELLIXEMBEDMARKER";
    std::fs::write(dir.path().join("sample.txt"), format!("{marker}\n")).unwrap();
    let _served = Served::new(&cli, &[dir.path()])
        .clear_env()
        .env("HOME", dir.path())
        .env("PATH", "/usr/bin:/bin");
    let profile = Profile::Custom {
        executable: "/usr/bin/env".into(),
        args: vec![
            "-i".into(),
            "PATH=/usr/bin:/bin".into(),
            "TERM=xterm-256color".into(),
            "COLORTERM=truecolor".into(),
            "CELLIX_NO_BROKER=1".into(),
            format!("HOME={}", dir.path().display()),
            "/bin/sh".into(),
            "-c".into(),
            r#"cd "$HOME" && exec "$1" sample.txt"#.into(),
            "smoke".into(),
            cli.display().to_string(),
        ],
    };
    let ctx = Context::default();
    let mut term = Terminal::new(profile, None);
    let mut text = String::new();
    for _ in 0..200 {
        term.tick(&ctx);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1280., 760.))),
            ..Default::default()
        };
        let output = headless(&ctx, input, |ui| {
            egui::CentralPanel::default()
                .show(ui, |ui| term.show(ui, 14.))
                .inner
        });
        text = output
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        if text.contains(marker) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    term.disconnect();
    assert!(
        text.contains(marker),
        "Missing file contents in widget paint output: {text}"
    );
}

#[test]
fn terminal_preserves_interrupt_and_word_erase() {
    let ctx = Context::default();
    let mut raw = RawInput::default();
    for (key, modifiers) in [
        (Key::C, Modifiers::CTRL),
        (Key::W, Modifiers::CTRL),
        (Key::C, Modifiers::CTRL | Modifiers::SHIFT),
    ] {
        raw.events.push(Event::Key {
            key,
            modifiers,
            physical_key: None,
            pressed: true,
            repeat: false,
        });
    }
    route_clipboard(&ctx, &mut raw, true);
    assert!(matches!(
        raw.events[..],
        [
            Event::Key { key: Key::C, .. },
            Event::Key { key: Key::W, .. },
            Event::Copy
        ]
    ));
    let dir = tempfile::tempdir().unwrap();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    let _ = headless(&ctx, raw, |ui| {
        app.shortcuts(ui.ctx());
        assert!(ui.input(|i| i.key_pressed(Key::W) && i.key_pressed(Key::C)));
    });
}

#[test]
fn system_appearance_changes_live_and_manual_choice_wins() {
    let ctx = Context::default();
    let dir = tempfile::tempdir().unwrap();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    for theme in [egui::Theme::Light, egui::Theme::Dark] {
        let _ = headless(
            &ctx,
            RawInput {
                system_theme: Some(theme),
                ..Default::default()
            },
            |ui| {
                assert_eq!(ui.visuals().dark_mode, theme == egui::Theme::Dark);
            },
        );
    }
    app.library.theme = Theme::Light;
    app.appearance(&ctx);
    let _ = headless(
        &ctx,
        RawInput {
            system_theme: Some(egui::Theme::Dark),
            ..Default::default()
        },
        |ui| assert!(!ui.visuals().dark_mode),
    );
}

#[cfg(unix)]
#[test]
fn ordinary_shell_accepts_keyboard_input_and_paints_the_result() {
    let dir = tempfile::tempdir().unwrap();
    let mut term = Terminal::new(
        Profile::Shell {
            executable: "/bin/sh".into(),
            directory: dir.path().to_owned(),
        },
        None,
    );
    let ctx = Context::default();
    let mut painted = String::new();
    for frame in 0..120 {
        term.tick(&ctx);
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(800., 500.))),
            ..Default::default()
        };
        if frame == 3 {
            // The marker must appear in command output, never in the echoed input.
            input
                .events
                .push(Event::Text("printf 'READY%s\\n' 42".into()));
            input.events.push(Event::Key {
                key: Key::Enter,
                modifiers: Modifiers::NONE,
                physical_key: None,
                pressed: true,
                repeat: false,
            });
        }
        let output = headless(&ctx, input, |ui| term.show(ui, 14.));
        painted = output
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        if painted.contains("READY42") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    term.disconnect();
    assert!(
        painted.contains("READY42"),
        "Shell did not print the expected result"
    );
}

#[test]
#[cfg(all(unix, feature = "cli-smoke"))]
fn embedded_client_stays_in_its_workspace_through_resize() {
    let dir = tempfile::tempdir().unwrap();
    let bin = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../target/debug/cellix")
        .canonicalize()
        .unwrap();
    std::fs::write(dir.path().join("local-proof.txt"), "hello").unwrap();
    let _served = Served::new(&bin, &[dir.path()]);
    let ctx = Context::default();
    // Exercise the universal cell fallback independently of the graphics test.
    let mut term = Terminal::with_pixels(
        Profile::Local {
            executable: bin,
            directory: dir.path().to_owned(),
            theme: "dark".into(),
        },
        None,
        false,
    );
    for width in [1150., 740., 1100.] {
        let mut text = String::new();
        // The explorer text can survive a resize in the emulator before
        // Cellix has processed SIGWINCH. Wait for the right toolbar too.
        let mut aligned = false;
        for _ in 0..150 {
            term.tick(&ctx);
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(width, 610.))),
                ..Default::default()
            };
            let output = headless(&ctx, input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| term.show(ui, 14.));
            });
            aligned = output.shapes.iter().any(|s| {
                matches!(&s.shape,
                Shape::Text(t) if t.pos.x > width - 65. && t.pos.x < width && t.pos.y < 48.)
            });
            text = output
                .shapes
                .into_iter()
                .filter_map(|s| match s.shape {
                    Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect();
            if aligned && term.live() && text.contains("local-proof.txt") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(
            aligned && term.live() && text.contains("local-proof.txt"),
            "width {width}, {} · {text}",
            term.diagnostics()
        );
        assert!(!text.contains("OpenFolder"));
        assert!(!text.contains("Ctrl+Qquit"));
    }
    term.open_settings();
    let mut settings = String::new();
    for _ in 0..150 {
        term.tick(&ctx);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1100., 610.))),
            ..Default::default()
        };
        let output = headless(&ctx, input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| term.show(ui, 14.));
        });
        settings = output
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        if settings.contains("Appearance") && settings.contains("DesktopSettings") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(
        settings.contains("Appearance") && settings.contains("DesktopSettings"),
        "{settings}"
    );
    assert!(!settings.contains("Rowheight") && !settings.contains("Followterminal"));
    term.disconnect();
    assert!(!term.live());
}

#[test]
fn desktop_update_controls_preserve_the_opt_out_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let path = dir.path().join("profiles.json");
    let mut app = Desktop::load(path.clone(), &ctx).unwrap();
    assert!(!app.library.disable_updates);
    app.page = Page::Settings;
    let settings = frame(&mut app, &ctx, None);
    assert!(settings.contains("Check and install"), "{settings}");
    app.library.disable_updates = true;
    app.save_changes();
    let restarted = Desktop::load(path, &ctx).unwrap();
    assert!(restarted.library.disable_updates);
    assert!(!restarted.updates.busy());
}

#[test]
fn linux_connectors_pass_one_command_and_never_type_into_an_interactive_prompt() {
    let executable = std::env::current_exe().unwrap();
    let mut guest = Bookmark {
        name: "Guest".into(),
        space: "Work".into(),
        kind: Kind::Vitrine,
        host: "Fedora Dev".into(),
        keepalive: None,
        directory: "~/Program files".into(),
    };
    guest.validate().unwrap();
    let mut session = recovery::Recovery::new(profile(&guest, Theme::Auto), None);
    let Some(recovery::Action::Launch { command, .. }) = session.connect() else {
        panic!()
    };
    let args: Vec<_> = command.get_args().collect();
    assert_eq!(command.get_program(), "/bin/sh");
    assert_eq!(args[4], "Fedora Dev");
    assert_eq!(args[6], "workspace");
    assert_eq!(args[7], "-tt");
    let script = args.last().unwrap().to_str().unwrap();
    assert!(script.contains("checksums.txt"));
    assert!(script.ends_with(r#"'--desktop' 'auto' "$HOME"/'Program files'"#));
    assert!(session.allows_authentication() && !session.input_enabled());
    let mut console = guest.clone();
    console.directory.clear();
    console.validate().unwrap();
    assert!(matches!(
        profile(&console, Theme::Auto),
        Profile::RemoteShell { guest: true, .. }
    ));
    assert!(workspace_shell(&console).is_none());
    assert!(!console.same_target(&guest));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("legacy.json");
    let mut legacy = Library::default();
    legacy.bookmarks.push(console);
    legacy.save(&path).unwrap();
    let restored = Library::load(&path).unwrap();
    assert!(
        matches!(profile(&restored.bookmarks[0], Theme::Auto), Profile::Vitrine { directory, .. } if directory == "~")
    );
    guest.host = "--mac-keys".into();
    assert!(guest.validate().is_err());

    guest.kind = Kind::RemoteCommand;
    guest.host = executable.display().to_string();
    guest.validate().unwrap();
    let mut session = recovery::Recovery::new(profile(&guest, Theme::Auto), None);
    let Some(recovery::Action::Launch { command, .. }) = session.connect() else {
        panic!()
    };
    assert_eq!(command.get_program(), executable);
    assert_eq!(command.get_args().collect::<Vec<_>>(), [script]);
    assert!(session.allows_authentication() && !session.input_enabled());
    session.terminated(session.generation(), 255);
    assert_eq!(
        session.state(),
        recovery::State::Blocked(recovery::Failure::Unverified)
    );
    guest.kind = Kind::Custom;
    guest.validate().unwrap();
    assert!(guest.directory.is_empty());
    let mut session = recovery::Recovery::new(profile(&guest, Theme::Auto), None);
    let Some(recovery::Action::Launch { command, .. }) = session.connect() else {
        panic!()
    };
    assert_eq!(command.get_args().count(), 0);
    assert_eq!(session.state(), recovery::State::Manual);
}

#[test]
fn desktop_ssh_keepalive_survives_reload_and_reaches_the_transport() {
    let mut entry: Bookmark = serde_json::from_str(
        r#"{"kind":"Ssh","name":"Server","host":"lab","directory":"~","space":"Work"}"#,
    )
    .unwrap();
    assert_eq!(entry.keepalive, None);
    for (selected, expected) in [(None, 15), (Some(28), 28), (Some(0), 5), (Some(250), 60)] {
        entry.keepalive = selected;
        let saved = serde_json::to_string(&entry).unwrap();
        let reloaded: Bookmark = serde_json::from_str(&saved).unwrap();
        let option = format!("ServerAliveInterval={expected}");
        let mut session = recovery::Recovery::new(profile(&reloaded, Theme::Auto), None);
        let Some(recovery::Action::Launch { command, .. }) = session.connect() else {
            panic!()
        };
        assert!(
            command
                .get_args()
                .any(|arg| arg.to_str() == Some(option.as_str()))
        );
        if selected.is_some() {
            let mut shell = recovery::Recovery::new(workspace_shell(&reloaded).unwrap(), None);
            let Some(recovery::Action::Launch { command, .. }) = shell.connect() else {
                panic!()
            };
            assert!(
                command
                    .get_args()
                    .any(|arg| arg.to_str() == Some(option.as_str()))
            );
        }
    }
}

#[test]
fn application_mark_has_a_transparent_surround_and_opaque_center() {
    let icon = app_icon();
    assert_eq!((icon.width, icon.height), (256, 256));
    assert_eq!(icon.rgba[3], 0);
    assert_eq!(icon.rgba[4 * (128 * 256 + 128) + 3], 255);
    // The launcher rounds the tile. The opaque rim has to be square and
    // centred, ignoring the translucent drop shadow below it.
    let mut inset = [usize::MAX; 4];
    for (i, pixel) in icon.rgba.as_chunks::<4>().0.iter().enumerate() {
        if pixel[3] >= 128 {
            let (x, y) = (i % 256, i / 256);
            for (edge, d) in inset.iter_mut().zip([x, y, 255 - x, 255 - y]) {
                *edge = (*edge).min(d);
            }
        }
    }
    assert_eq!(inset, [25; 4]);
}

#[test]
fn machine_scope_includes_open_saved_and_recent_without_mixing_hosts() {
    let ctx = Context::default();
    let dir = tempfile::tempdir().unwrap();
    let mut app = Desktop::load(dir.path().join("library.json"), &ctx).unwrap();
    let remote = |name: &str, host: &str| Bookmark {
        kind: Kind::Ssh,
        host: host.into(),
        name: name.into(),
        directory: format!("/src/{name}"),
        space: "old".into(),
        ..Default::default()
    };
    app.library.bookmarks = vec![remote("Orchard", "lab"), remote("Elsewhere", "other")];
    app.open(remote("Development", "lab"), Some("invalid".into()));
    app.browse_machine(remote("Orchard", "lab"), &ctx);
    app.recents.push(remote("Testing", "lab"));
    let text = frame(&mut app, &ctx, None);
    for label in [
        "All workspaces",
        "/src/Orchard",
        "/src/Testing",
        "/src/Development",
        "Add workspace",
    ] {
        assert!(text.contains(label), "{label}: {text}");
    }
    assert!(!text.contains("/src/Elsewhere"));
}

#[cfg(all(unix, feature = "cli-smoke"))]
#[test]
fn exiting_the_dock_twice_keeps_the_same_live_editor_and_workspace() {
    let ctx = Context::default();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let _served = Served::new(&repo_cli(), &[&root]);
    let mut app = Desktop::load(root.join("settings.json"), &ctx).unwrap();
    let client = Terminal::new(
        Profile::Local {
            executable: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../target/debug/cellix")
                .canonicalize()
                .unwrap(),
            directory: root.clone(),
            theme: "dark".into(),
        },
        None,
    );
    app.tabs.push(Tab {
        entry: Bookmark {
            name: "Exit test".into(),
            space: "Work".into(),
            directory: root.display().to_string(),
            ..Default::default()
        },
        client,
        shell: None,
        in_shell: false,
        shell_focus: false,
        disconnected: false,
    });
    app.select(0);
    let pump = |app: &mut Desktop| {
        app.tabs[0].tick(&ctx);
        frame(app, &ctx, None);
        std::thread::sleep(std::time::Duration::from_millis(15));
    };
    for _ in 0..250 {
        pump(&mut app);
        if app.tabs[0].client.live() {
            break;
        }
    }
    let identity = app.tabs[0].client.identity().unwrap().to_owned();
    for n in 0..2 {
        let tab = &mut app.tabs[0];
        tab.shell = Some(Terminal::new(
            Profile::Shell {
                executable: "/bin/sh".into(),
                directory: root.clone(),
            },
            None,
        ));
        tab.toggle_shell();
        pump(&mut app);
        app.tabs[0]
            .shell
            .as_mut()
            .unwrap()
            .send(format!("echo ok > proof{n}\rexit\r").into_bytes());
        for _ in 0..180 {
            pump(&mut app);
            if app.tabs[0].shell.is_none() {
                break;
            }
        }
        assert!(root.join(format!("proof{n}")).is_file());
        assert_eq!(app.tabs.len(), 1);
        assert!(app.page == Page::Session);
        let tab = &app.tabs[0];
        assert!(tab.shell.is_none() && !tab.in_shell && !tab.shell_focus);
        assert!(tab.client.live());
        assert_eq!(tab.client.identity(), Some(identity.as_str()));
    }
}

#[test]
fn trash_in_sidebar_confirms_removal_and_keeps_project_files_and_open_tabs() {
    use egui::{PointerButton, Pos2};
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let path = dir.path().join("profiles.json");
    let mut app = Desktop::load(path.clone(), &ctx).unwrap();
    let folder = dir.path().join("Orchard");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("source"), "keep").unwrap();
    let saved = Bookmark {
        name: "Orchard".into(),
        directory: folder.canonicalize().unwrap().display().to_string(),
        space: app.space.clone(),
        ..Default::default()
    };
    let other = Bookmark {
        name: "Remote".into(),
        kind: Kind::Ssh,
        host: "lab".into(),
        ..saved.clone()
    };
    app.library.remember(saved.clone(), None).unwrap();
    app.library.remember(other.clone(), None).unwrap();
    app.open(other.clone(), Some("invalid".into()));
    let paint = |app: &mut Desktop, events| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1080., 720.))),
            events,
            ..Default::default()
        };
        headless(&ctx, input, |ui| app.draw(ui)).shapes
    };
    let click = |app: &mut Desktop, name: &str| {
        paint(app, vec![]);
        let pos = paint(app, vec![])
            .into_iter()
            .find_map(|s| match s.shape {
                // The remove button is 25 points to the right of the saved status ring: a
                // workspace that isn't connected has a hollow one, as amber is for what needs
                // the person (#171).
                Shape::Circle(c)
                    if name == "trash"
                        && c.radius == 3.
                        && c.fill == Color32::TRANSPARENT
                        && c.stroke.width == 1. =>
                {
                    Some(c.center + vec2(25., 0.))
                }
                Shape::Text(t) if t.galley.text() == name => {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing {name}"));
        paint(app, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            paint(
                app,
                vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
    };
    click(&mut app, "trash");
    assert_eq!(app.removing.as_ref(), Some(&saved));
    click(&mut app, "Cancel");
    assert!(app.removing.is_none() && app.library.bookmarks.len() == 2);
    click(&mut app, "trash");
    click(&mut app, "Remove");
    assert!(app.removing.is_none() && app.page == Page::Session);
    assert_eq!(app.tabs.len(), 1);
    assert_eq!(app.tabs[0].entry, other);
    assert_eq!(
        std::fs::read_to_string(folder.join("source")).unwrap(),
        "keep"
    );
    let mut reloaded = Desktop::load(path, &ctx).unwrap();
    assert_eq!(reloaded.library.bookmarks, vec![other]);
    reloaded.browse_machine(saved.clone(), &ctx);
    reloaded.recents.push(saved.clone());
    assert!(!frame(&mut reloaded, &ctx, None).contains("Orchard"));
    reloaded.library.remember(saved, None).unwrap();
    assert!(frame(&mut reloaded, &ctx, None).contains("Orchard"));
}

#[test]
fn direct_machine_shell_ignores_project_and_never_bootstraps_cellix() {
    for kind in [Kind::Ssh, Kind::Vitrine, Kind::RemoteCommand, Kind::Custom] {
        let host = if matches!(kind, Kind::Custom | Kind::RemoteCommand) {
            std::env::current_exe().unwrap().display().to_string()
        } else {
            "alice@lab".to_string()
        };
        let machine = Bookmark {
            space: "Work".into(),
            host: host.clone(),
            kind,
            directory: "~/must-not-run".into(),
            ..Default::default()
        };
        let (entry, command) = login_terminal(machine.clone()).unwrap();
        assert_eq!(entry.machine_key(), machine.machine_key());
        assert!(entry.directory.is_empty() && standalone(&entry));
        assert!(workspace_shell(&entry).is_none());
        let login = r#"exec "${SHELL:-/bin/sh}" -l"#;
        match command {
            Profile::RemoteShell {
                alias,
                guest,
                remote,
                ..
            } => {
                assert_eq!(alias, host);
                assert_eq!(guest, kind == Kind::Vitrine);
                assert_eq!(remote, login);
            }
            Profile::Custom { executable, args } => {
                assert_eq!(executable, PathBuf::from(host));
                if kind == Kind::Custom {
                    assert!(args.is_empty());
                } else {
                    assert_eq!(args, [login]);
                }
            }
            _ => panic!("a terminal should not start a workspace"),
        }
    }
}

#[cfg(unix)]
#[test]
fn every_press_of_a_machines_terminal_opens_another_with_its_own_row_and_close() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    let local = Bookmark {
        space: app.space.clone(),
        ..Default::default()
    };
    for _ in 0..3 {
        app.open_terminal(local.clone());
    }
    let names = |app: &Desktop| {
        app.tabs
            .iter()
            .map(|t| t.entry.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&app), ["Terminal", "Terminal 2", "Terminal 3"]);
    assert_eq!(app.current, 2);
    // Each is a shell of its own, and the sidebar lists each on its own row.
    let rows = app.sidebar_groups();
    let local_rows = &rows[&(0, "Local".to_owned())];
    assert_eq!(local_rows.len(), 3);
    assert_eq!(
        local_rows.iter().map(|(_, i)| *i).collect::<Vec<_>>(),
        [Some(0), Some(1), Some(2)]
    );
    // Closing the second leaves the other two, and the next press is Terminal 2 again.
    app.tabs[1].client.send(b"exit\r".to_vec());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    while app.tabs.len() > 2 {
        for tab in &mut app.tabs {
            tab.tick(&ctx);
        }
        app.dismiss_finished_shells();
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    assert_eq!(names(&app), ["Terminal", "Terminal 3"]);
    app.open_terminal(local);
    assert_eq!(names(&app), ["Terminal", "Terminal 3", "Terminal 2"]);
    // Three shells, each its own session, none ended.
    assert!(
        app.tabs
            .iter()
            .all(|t| !t.disconnected && !t.client.picker())
    );
}

#[cfg(unix)]
#[test]
fn machine_terminal_button_opens_one_unsaved_shell_and_exit_returns_to_editor() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    app.open(
        Bookmark {
            name: "Orchard".into(),
            directory: dir.path().display().to_string(),
            space: app.space.clone(),
            ..Default::default()
        },
        Some("invalid".into()),
    );
    let paint = |app: &mut Desktop, events| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1100., 720.))),
            events,
            ..Default::default()
        };
        headless(&ctx, input, |ui| app.draw(ui)).shapes
    };
    // One press here; a second now opens another terminal (#240), tested below.
    for _ in 0..1 {
        paint(&mut app, vec![]);
        let pos = paint(&mut app, vec![])
            .into_iter()
            .find_map(|s| match s.shape {
                Shape::Rect(r)
                    if r.rect.size() == vec2(14., 12.)
                        && r.rect.center().x < 230.
                        && r.rect.center().y > 100. =>
                {
                    Some(r.rect.center())
                }
                _ => None,
            })
            .expect("machine terminal icon");
        paint(&mut app, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            paint(
                &mut app,
                vec![Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.current, 1);
        assert_eq!(app.tabs[1].entry.kind, Kind::Shell);
        assert!(app.library.bookmarks.is_empty() && app.picker.is_none());
        app.save_changes();
        assert_eq!(app.library.tabs.len(), 1);
        assert_eq!(app.library.tabs[0].0.name, "Orchard");
    }
    app.tabs[1].client.send(b"exit\r".to_vec());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    while app.tabs.len() > 1 {
        app.tabs[1].tick(&ctx);
        app.dismiss_finished_shells();
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    assert_eq!(app.current, 0);
    assert_eq!(app.tabs[0].entry.name, "Orchard");
}

#[test]
fn machine_actions_are_aligned_and_visible_with_or_without_a_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    app.browse_machine(Bookmark::default(), &ctx);
    for width in [396., 680., 1080.] {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 440.))),
            ..Default::default()
        };
        let out = headless(&ctx, input, |ui| app.launcher(ui));
        let button = |label| {
            out.shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == label => {
                        let rect = t.galley.rect.translate(t.pos.to_vec2());
                        assert!(
                            s.clip_rect.expand(1.).contains_rect(rect),
                            "{label} {rect:?} {:?}",
                            s.clip_rect
                        );
                        Some(rect)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing {label}"))
        };
        let shell = button("Open terminal");
        let add = button("+  Add workspace");
        assert!((shell.center().y - add.center().y).abs() <= 1.);
        assert!(shell.right() < add.left());
        assert!(((shell.center().x + add.center().x) / 2. - width / 2.).abs() <= 2.);
    }
}

#[test]
fn desktop_views_close_on_repeat_click_or_escape_without_closing_the_tab() {
    use egui::os::OperatingSystem::{Mac, Nix, Windows};
    for os in [Mac, Windows, Nix] {
        check_desktop_dismissal(os);
    }
}

fn check_desktop_dismissal(os: egui::os::OperatingSystem) {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    ctx.set_os(os);
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    app.open(
        Bookmark {
            name: "Orchard".into(),
            directory: dir.path().display().to_string(),
            space: app.space.clone(),
            ..Default::default()
        },
        Some("invalid".into()),
    );
    let paint = |app: &mut Desktop, events| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1024., 720.))),
            events,
            ..Default::default()
        };
        headless(&ctx, input, |ui| app.draw(ui)).shapes
    };
    for (name, page) in [
        ("bell", Page::Notifications),
        ("gear", Page::Settings),
        ("Quick search", Page::Search),
        ("Global Compass", Page::Compass),
        ("host", Page::Search),
    ] {
        for step in 0..3 {
            paint(&mut app, vec![]);
            let shapes = paint(&mut app, vec![]);
            let gear = shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Circle(c)
                        if c.radius == 5.6 && c.center.y < 36. && c.center.x > 512. =>
                    {
                        Some(c.center)
                    }
                    _ => None,
                })
                .expect("window gear");
            let pos = match name {
                "gear" => gear,
                "bell" => gear - vec2(32., 0.),
                _ => shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Text(t)
                            if t.pos.x < 220.
                                && (t.galley.text() == name
                                    || (name == "host"
                                        && matches!(t.galley.text(), "LOCAL" | "THIS MAC"))) =>
                        {
                            Some(t.pos + t.galley.rect.center().to_vec2())
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("missing {name}")),
            };
            paint(&mut app, vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                paint(
                    &mut app,
                    vec![Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    }],
                );
            }
            assert!(
                app.page == if step == 1 { Page::Session } else { page },
                "{name} click {step}"
            );
        }
        frame(&mut app, &ctx, Some((Modifiers::NONE, Key::Escape)));
        assert!(
            app.page == Page::Session && app.tabs.len() == 1,
            "{name} Escape"
        );
    }
}

#[test]
#[cfg(all(unix, feature = "cli-smoke"))]
fn global_compass_reads_the_machine_tracking_file_and_escape_restores_the_editor() {
    use std::time::{Duration, Instant};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let tracked = dir.join("tracked-apple");
    let project = dir.join("untracked-orchard");
    let config = dir.join(".config/cellix");
    for path in [&tracked, &project, &config] {
        std::fs::create_dir_all(path).unwrap();
    }
    std::fs::write(
        config.join("settings.json"),
        serde_json::to_vec(&serde_json::json!({
            "compass":{"tracked":[{"folder":tracked,"kind":"product"}]}
        }))
        .unwrap(),
    )
    .unwrap();
    let cli = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../target/debug/cellix")
        .canonicalize()
        .unwrap();
    std::os::unix::fs::symlink(cli, dir.join("cellix")).unwrap();
    bootstrap::tests::executable(
        &dir,
        "isolated",
        r#"
base=$(dirname "$0")
export HOME="$base" XDG_CONFIG_HOME="$base/.config" XDG_CACHE_HOME="$base/.cache"
exec "$base/cellix" "$@"
"#,
    );
    let _served = Served::new(&repo_cli(), &[&project, &tracked, &dir.join("second")])
        .env("HOME", &dir)
        .env("XDG_CONFIG_HOME", dir.join(".config"))
        .env("XDG_CACHE_HOME", dir.join(".cache"));
    // Both workspaces' servers, through the same isolated CLI.
    let _stop = StopWhatRuns::new(
        dir.join("isolated"),
        Vec::new(),
        vec![project.clone(), dir.join("second")],
        dir.join(".cache"),
    );
    let ctx = Context::default();
    let mut app = Desktop::load(dir.join("profiles.json"), &ctx).unwrap();
    let entry = Bookmark {
        name: "Untracked workspace".into(),
        directory: project.display().to_string(),
        space: app.space.clone(),
        ..Default::default()
    };
    let client = Terminal::with_pixels(
        Profile::Local {
            executable: dir.join("isolated"),
            directory: project,
            theme: "dark".into(),
        },
        None,
        false,
    );
    app.open_client(entry, client);
    let until = |app: &mut Desktop, shown: bool| {
        let start = Instant::now();
        loop {
            app.tabs[0].tick(&ctx);
            let text = frame(app, &ctx, None).replace([' ', '\n'], "");
            if app.tabs[0].client.compass_state() == Some(shown)
                && (!shown
                    || (text.contains("1projecttracked")
                        && text.contains("tracked-apple")
                        && !text.contains("Trackit")
                        && text.contains("Manage")))
            {
                return;
            }
            // A deadline on a condition, not a wait: the real binary starts in a terminal and
            // reads Compass's tracking on its own thread, which took over ten seconds at a
            // load of fifteen beside other builds.
            assert!(
                start.elapsed() < Duration::from_secs(90),
                "state {:?} {text}",
                app.tabs[0].client.compass_state()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    until(&mut app, false);
    app.toggle_page(Page::Compass);
    until(&mut app, true);
    frame(&mut app, &ctx, Some((Modifiers::NONE, Key::Escape)));
    until(&mut app, false);
    assert!(app.page == Page::Session);
    assert_eq!(app.tabs.len(), 1);
    assert_eq!(app.tabs[0].entry.name, "Untracked workspace");
    let remote = Bookmark {
        name: "Remote orchard".into(),
        kind: Kind::Vitrine,
        host: "Linux".into(),
        directory: "~/dev".into(),
        ..Default::default()
    };
    let folder = dir.join("second");
    std::fs::create_dir(&folder).unwrap();
    // Use a second isolated CLI as the remote so this never contacts a VM.
    let client = Terminal::with_pixels(
        Profile::Local {
            executable: dir.join("isolated"),
            directory: folder,
            theme: "dark".into(),
        },
        None,
        false,
    );
    app.open_client(remote, client);
    app.select(0);
    let start = Instant::now();
    while app.tabs[1].client.compass_state().is_none() {
        app.tabs[1].tick(&ctx);
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(20));
    }
    for second_visit in [false, true] {
        if second_visit {
            app.tabs[1].client.disconnect();
            app.tabs[1].client.retry();
            assert!(app.tabs[1].client.compass_state().is_none());
        }
        app.toggle_page(Page::Compass);
        until(&mut app, true);
        let text = frame(&mut app, &ctx, None);
        for label in ["Machine", "Local", "Linux"] {
            assert!(text.lines().any(|s| s == label), "{label}: {text}");
        }
        frame(&mut app, &ctx, Some((Modifiers::NONE, Key::Escape)));
        until(&mut app, false);
        assert!(app.page == Page::Session);
    }
}

#[test]
#[cfg(all(unix, feature = "cli-smoke"))]
fn a_missing_local_runtime_can_be_reopened_from_the_banner() {
    let dir = tempfile::tempdir().unwrap();
    let _served = Served::new(&repo_cli(), &[dir.path()]);
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    let folder = dir.path().canonicalize().unwrap();
    let entry = Bookmark {
        name: "Orchard".into(),
        directory: folder.display().to_string(),
        space: app.space.clone(),
        ..Default::default()
    };
    let client = Terminal::with_pixels(
        Profile::Local {
            executable: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../target/debug/cellix")
                .canonicalize()
                .unwrap(),
            directory: folder,
            theme: "dark".into(),
        },
        Some("f".repeat(32)),
        false,
    );
    app.open_client(entry, client);
    let draw = |app: &mut Desktop, events| {
        app.tabs[0].tick(&ctx);
        headless(
            &ctx,
            RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1024., 720.))),
                events,
                ..Default::default()
            },
            |ui| app.draw(ui),
        )
        .shapes
    };
    let start = std::time::Instant::now();
    let pos = loop {
        if let Some(pos) = draw(&mut app, vec![]).iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == "Reopen folder" => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        }) {
            break pos;
        }
        assert!(
            start.elapsed().as_secs() < 10,
            "{}",
            app.tabs[0].client.diagnostics()
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    draw(&mut app, vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        draw(
            &mut app,
            vec![Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }],
        );
    }
    while !app.tabs[0].client.live() {
        draw(&mut app, vec![]);
        assert!(
            start.elapsed().as_secs() < 15,
            "{}",
            app.tabs[0].client.diagnostics()
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(app.tabs.len(), 1);
    assert_ne!(app.tabs[0].client.identity().unwrap(), "f".repeat(32));
}

/// Global Compass closed by its ×, left and asked for again before the server's next summary
/// opens again on that one press, though the server says first that it went and then that it's
/// open, and Desktop reads the two apart (codex-review on #134's c9f5aec4f).
#[test]
#[cfg(unix)]
fn compass_asked_for_again_stays_when_the_servers_two_answers_are_read_apart() {
    use cellix_wire::state::{Object, Snapshot, Start};
    use cellix_wire::{ClientMsg, ServerMsg, Summary, WireCommand};
    use std::io::Write as _;
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    let entry = Bookmark {
        name: "Orchard".into(),
        directory: dir.path().display().to_string(),
        space: app.space.clone(),
        ..Default::default()
    };
    let mut client = Terminal::fake_wire(dir.path());
    client.fake_state();
    let mut server = client.fake_link();
    app.open_client(entry, client);
    let bytes = crate::cellix_view::fake::bytes;
    server
        .write_all(&bytes(&[
            crate::cellix_view::fake::welcome(&"a".repeat(32)),
            ServerMsg::StateStart(Start {
                version: cellix_wire::state::VERSION,
                epoch: 1,
                kinds: vec!["Shell".into(), "Compass".into()],
                minor: cellix_wire::MINOR,
            }),
            ServerMsg::Snapshot(Snapshot {
                epoch: 1,
                seq: 1,
                objects: vec![
                    Object::Shell(Box::default()),
                    Object::Compass(Box::default()),
                ],
                through: 0,
            }),
        ]))
        .unwrap();
    // One summary, read by a poll of its own, and what Desktop draws then.
    let tell = |app: &mut Desktop, server: &mut std::os::unix::net::UnixStream, compass| {
        let before = app.tabs[0].client.summary_read_at();
        let summary = Summary {
            compass,
            ..Summary::default()
        };
        server
            .write_all(&bytes(&[ServerMsg::Summary(summary)]))
            .unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        while app.tabs[0].client.summary_read_at() == before {
            app.tabs[0].tick(&ctx);
            assert!(Instant::now() < end, "the summary was never read");
            std::thread::sleep(Duration::from_millis(5));
        }
        frame(app, &ctx, None);
        frame(app, &ctx, None);
    };
    // The last thing the server heard of Compass, and whether the window closed its page itself.
    let asked = |server: &std::os::unix::net::UnixStream| {
        let (mut last, mut closed, mut server) = (None, false, server);
        while let Ok(cellix_wire::Incoming::Msg(msg)) = cellix_wire::read(&mut server) {
            match cellix_wire::decode(&msg) {
                Ok(ClientMsg::Command(WireCommand::ShowCompass(open))) => last = Some(open),
                Ok(ClientMsg::Act(act)) => {
                    closed |= act.target == cellix_wire::state::COMPASS
                        && matches!(act.action, cellix_wire::state::Action::Close);
                }
                _ => {}
            }
        }
        (last, closed)
    };
    tell(&mut app, &mut server, false);
    assert_eq!(app.tabs[0].client.compass_state(), Some(false));
    app.toggle_page(Page::Compass);
    frame(&mut app, &ctx, None);
    tell(&mut app, &mut server, true);
    assert_eq!(app.tabs[0].client.compass_state(), Some(true));
    assert!(app.page == Page::Compass);
    assert_eq!(asked(&server), (Some(true), false));
    // Closed in the window, as its × closes it: Escape would be Desktop's own.
    frame(&mut app, &ctx, Some((Modifiers::CTRL, Key::W)));
    frame(&mut app, &ctx, None);
    assert_eq!(asked(&server), (Some(false), true), "it wasn't closed");
    app.page = Page::Session;
    frame(&mut app, &ctx, None);
    app.toggle_page(Page::Compass);
    frame(&mut app, &ctx, None);
    frame(&mut app, &ctx, None);
    assert_eq!(asked(&server).0, Some(true), "it wasn't asked for again");
    tell(&mut app, &mut server, false);
    assert!(app.page == Page::Compass, "the first answer put it away");
    tell(&mut app, &mut server, true);
    assert!(app.page == Page::Compass);
    assert_eq!(app.tabs[0].client.compass_state(), Some(true));
    assert_ne!(asked(&server).0, Some(false), "the ask was taken back");
}

#[test]
fn compass_keeps_the_machine_selector_between_visits_without_a_live_editor() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    app.library.machines.push(Machine {
        kind: Kind::Vitrine,
        host: "Linux".into(),
        name: "Workstation".into(),
    });
    for name in ["one", "two"] {
        app.library.bookmarks.push(Bookmark {
            name: name.into(),
            kind: Kind::Vitrine,
            host: "Linux".into(),
            directory: format!("~/dev/{name}"),
            ..Default::default()
        });
    }
    for _ in 0..2 {
        app.toggle_page(Page::Compass);
        let text = frame(&mut app, &ctx, None);
        assert!(
            text.contains("Machine") && text.lines().any(|s| s == "Local"),
            "{text}"
        );
        assert_eq!(text.matches("Workstation").count(), 1, "{text}");
        assert!(text.contains("Connect a workspace"));
        assert!(app.tabs.is_empty());
        app.toggle_page(Page::Compass);
        frame(&mut app, &ctx, None);
    }
}

#[test]
#[cfg(unix)]
fn registering_a_machine_shows_live_remote_workspaces_without_opening_one() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    bootstrap::tests::executable(
        dir.path(),
        "connector",
        r#"
        case "$1" in
            *"cellix-desktop "*" --desktop-sessions") ;;
            *) exit 88 ;;
        esac
        printf '\000cellix-sessions-v1\000[["/home/work/orchard","1234567890abcdef1234567890abcdef"]]\n'
    "#,
    );
    app.edit_machine(None);
    app.draft.kind = Kind::RemoteCommand;
    app.draft.name = "Workstation".into();
    app.draft.host = dir.path().join("connector").display().to_string();
    app.save_machine(&ctx).unwrap();
    let start = std::time::Instant::now();
    loop {
        let text = frame(&mut app, &ctx, None);
        if text.contains("orchard") && text.contains("1 running workspace") {
            assert!(text.contains("Workstation"));
            break;
        }
        assert!(start.elapsed().as_secs() < 5, "{text}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let b = app.running_entries().pop().unwrap();
    assert_eq!(
        app.remote.identity(&b),
        Some("1234567890abcdef1234567890abcdef")
    );
    assert!(app.tabs.is_empty() && app.library.bookmarks.is_empty());
    assert_eq!(b.name, "orchard");
    app.forget_machine(0);
    assert!(app.running_entries().is_empty());
}

/// A machine's page lists the workspace servers still running there, with what each costs
/// (#107). Stop says first what it would end, where it would end an agent or close a window,
/// and Cancel takes that back; a server with nothing running stops at once, and Restart
/// restarts it. Each goes to `cellix server` on the machine.
#[test]
#[cfg(unix)]
fn a_machines_page_lists_its_servers_and_stops_one_only_after_saying_what_ends() {
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    bootstrap::tests::executable(
        dir.path(),
        "cellix",
        &format!(
            r#"
            here=${{0%/*}}
            case "$1" in
                --version) echo 'cellix {version}' ;;
                --help) echo 'cellix --desktop-attach TOKEN'; echo 'cellix --desktop-sessions'
                    echo 'cellix server restart [FOLDER]' ;;
                --desktop-sessions) printf '[]\n' ;;
                server)
                    shift
                    echo "$*" >> "$here/calls"
                    notes='{{"folder":"/home/lab/notes","windows":0,"running_known":true,"token":"t-notes","memory_kb":65536,"cpu":0.0}}'
                    orchard='{{"folder":"/home/lab/orchard","windows":1,"running":["claude-1","watch-the-integration-tests-until-they-pass","rebuild-the-documentation-site-on-every-change"],"running_known":true,"token":"t-orchard","memory_kb":217088,"cpu":3.4}}'
                    for last; do :; done
                    case "$1" in
                        ls) if [ -e "$here/stopped" ]; then echo "[$notes]"; else echo "[$orchard,$notes]"; fi ;;
                        stop) [ "$last" != /home/lab/orchard ] || touch "$here/stopped" ;;
                        restart) ;;
                        *) exit 92 ;;
                    esac ;;
                *) exit 92 ;;
            esac
        "#,
            version = env!("CARGO_PKG_VERSION"),
        ),
    );
    let machine = connector_machine(
        dir.path(),
        r#"[ "$#" = 1 ] || exit 91
export PATH="${0%/*}:/usr/bin:/bin"
exec sh -c "$1""#,
    );
    app.edit_machine(None);
    app.draft.kind = Kind::RemoteCommand;
    app.draft.name = machine.name.clone();
    app.draft.host = machine.host.clone();
    app.save_machine(&ctx).unwrap();
    let calls = || {
        std::fs::read_to_string(dir.path().join("calls"))
            .unwrap_or_default()
            .lines()
            .filter(|line| !line.starts_with("ls "))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    type Words = [(String, egui::Pos2)];
    let until = |app: &mut Desktop, ready: &dyn Fn(&Words) -> bool| {
        let start = Instant::now();
        loop {
            let words = painted(app, &ctx, vec![]);
            if ready(&words) {
                return words;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "{words:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let has = |words: &[(String, egui::Pos2)], word: &str| words.iter().any(|(t, _)| t == word);
    // Each row's button of that name, top row first.
    let buttons = |words: &[(String, egui::Pos2)], label: &str| {
        let mut at: Vec<_> = (words.iter())
            .filter(|(t, _)| t == label)
            .map(|(_, p)| *p)
            .collect();
        at.sort_by(|a, b| a.y.total_cmp(&b.y));
        at
    };

    // The server list and workspace discovery arrive separately. The Refresh
    // row moves both Stop buttons down, so take their positions once it's there.
    let words = until(&mut app, &|w| {
        has(w, "Refresh") && buttons(w, "Stop…").len() == 2
    });
    assert!(has(&words, "Running servers"), "{words:?}");
    assert!(has(&words, "orchard") && has(&words, "notes"), "{words:?}");
    // Where the line is too long, the folder is cut from its start, so its name stays.
    assert!(
        words
            .iter()
            .any(|(t, _)| t.contains("orchard  ·  1 window  ·  claude-1")),
        "{words:?}"
    );
    assert!(has(&words, "/home/lab/notes  ·  No windows"), "{words:?}");
    assert!(
        has(&words, "212 MB  ·  3% CPU") && has(&words, "64 MB  ·  0% CPU"),
        "{words:?}"
    );

    // Stop on a server with an agent running and a window says so first, and Cancel takes
    // it back without stopping anything.
    press(&mut app, &ctx, buttons(&words, "Stop…")[0]);
    let words = until(&mut app, &|w| has(w, "Cancel"));
    // All of it, with its folder whole, wrapped and never cut (Codex's recheck of #107, 12).
    let scope = "Stop /home/lab/orchard? This stops all 3 running: claude-1, \
        watch-the-integration-tests-until-they-pass and \
        rebuild-the-documentation-site-on-every-change, and closes its window.";
    assert!(has(&words, scope), "{words:?}");
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1024., 720.))),
        ..Default::default()
    };
    let cut = headless(&ctx, input, |ui| app.draw(ui))
        .shapes
        .into_iter()
        .find_map(|s| match s.shape {
            Shape::Text(t) if t.galley.text() == scope => Some(t.galley.elided),
            _ => None,
        });
    assert_eq!(cut, Some(false), "shown whole");
    assert_eq!(buttons(&words, "Stop…").len(), 1, "{words:?}");
    press(&mut app, &ctx, buttons(&words, "Cancel")[0]);
    let words = until(&mut app, &|w| buttons(w, "Stop…").len() == 2);
    assert!(!has(&words, "Cancel"), "{words:?}");
    std::thread::sleep(Duration::from_millis(200));
    assert!(calls().is_empty(), "{:?}", calls());

    // Asked again, then Stop: it stops, and its row goes.
    press(&mut app, &ctx, buttons(&words, "Stop…")[0]);
    let words = until(&mut app, &|w| has(w, "Cancel"));
    press(&mut app, &ctx, buttons(&words, "Stop")[0]);
    let words = until(&mut app, &|w| {
        !has(w, "orchard") && buttons(w, "Stop…").len() == 1
    });
    // Only while it's as it was listed (Codex on #107, 11).
    assert_eq!(
        calls(),
        ["stop --yes --expect=t-orchard --json -- /home/lab/orchard"]
    );

    // Nothing runs in notes and no window shows it: Stop stops it without asking.
    press(&mut app, &ctx, buttons(&words, "Stop…")[0]);
    let start = Instant::now();
    while calls().len() < 2 {
        let words = painted(&mut app, &ctx, vec![]);
        assert!(!has(&words, "Cancel"), "{words:?}");
        assert!(start.elapsed() < Duration::from_secs(20), "{:?}", calls());
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        calls()[1],
        "stop --yes --expect=t-notes --json -- /home/lab/notes"
    );

    let words = until(&mut app, &|w| has(w, "Restart"));
    press(&mut app, &ctx, buttons(&words, "Restart")[0]);
    let start = Instant::now();
    while calls().len() < 3 {
        painted(&mut app, &ctx, vec![]);
        assert!(start.elapsed() < Duration::from_secs(20), "{:?}", calls());
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(calls()[2], "restart --json -- /home/lab/notes");
}

/// One frame of the window after ticking its workspaces, as eframe's logic
/// and ui run, with each word painted and where.
#[cfg(unix)]
pub(crate) fn painted(
    app: &mut Desktop,
    ctx: &Context,
    events: Vec<Event>,
) -> Vec<(String, egui::Pos2)> {
    for tab in &mut app.tabs {
        tab.tick(ctx);
    }
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1024., 720.))),
        events,
        ..Default::default()
    };
    headless(ctx, input, |ui| app.draw(ui))
        .shapes
        .into_iter()
        .filter_map(|s| match s.shape {
            Shape::Text(t) => Some((
                t.galley.text().to_owned(),
                t.pos + t.galley.rect.center().to_vec2(),
            )),
            _ => None,
        })
        .collect()
}

#[cfg(unix)]
pub(crate) fn press(app: &mut Desktop, ctx: &Context, pos: egui::Pos2) {
    painted(app, ctx, vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        painted(
            app,
            ctx,
            vec![Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }],
        );
    }
}

/// A machine reached through a connector at `dir`, which runs `body`.
#[cfg(unix)]
fn connector_machine(dir: &std::path::Path, body: &str) -> Machine {
    bootstrap::tests::executable(dir, "connector", body);
    Machine {
        kind: Kind::RemoteCommand,
        host: dir.join("connector").display().to_string(),
        name: "Lab".into(),
    }
}

#[test]
#[cfg(unix)]
fn a_slow_machine_shows_connecting_on_its_workspace_rows_and_pane_while_the_window_keeps_drawing() {
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    // Neither the machine's check nor a workspace on it ever answers.
    let machine = connector_machine(dir.path(), "exec sleep 30");
    app.library.machines.push(machine.clone());
    let host = machine.entry(&app.space);
    let at = |folder: &str| Bookmark {
        name: folder.into(),
        directory: format!("~/{folder}"),
        ..host.clone()
    };
    app.library.bookmarks.push(at("notes"));
    app.open(at("workplace"), None);
    // Kept running there, and opened again, as after Keep Running.
    app.open(at("garden"), Some("c".repeat(32)));
    assert_eq!(app.tabs.len(), 2);
    app.browse_machine(host.clone(), &ctx);
    app.select(0);
    // The first frame lays out fonts; time the ones after it.
    painted(&mut app, &ctx, vec![]);
    let mut slowest = Duration::ZERO;
    let mut words = vec![];
    for _ in 0..20 {
        let began = Instant::now();
        words = painted(&mut app, &ctx, vec![]);
        slowest = slowest.max(began.elapsed());
        std::thread::sleep(Duration::from_millis(20));
    }
    // The connections are the connector's to wait on, never the window's: a
    // frame waiting on one would take its 30 seconds.
    assert!(slowest < Duration::from_secs(2), "a frame took {slowest:?}");
    let count = |words: &[(String, egui::Pos2)], word: &str| {
        words.iter().filter(|(text, _)| text == word).count()
    };
    let shown =
        |words: &[(String, egui::Pos2)], word: &str| words.iter().any(|(text, _)| text == word);
    assert_eq!(
        app.tabs[0].client.connection_state(),
        recovery::State::Connecting
    );
    assert!(matches!(
        app.remote.reach(&host),
        remote_sessions::Reach::Checking
    ));
    // The open workspace's row and its pane, and the saved one's row while
    // its machine is being reached; the reopened one's row.
    assert_eq!(count(&words, "Connecting…"), 3, "{words:?}");
    assert_eq!(count(&words, "Reconnecting…"), 1, "{words:?}");
    assert!(shown(&words, "Opening workplace on Lab."), "{words:?}");
    assert!(shown(&words, "Details"));
    app.select(1);
    let words = painted(&mut app, &ctx, vec![]);
    assert_eq!(
        app.tabs[1].client.connection_state(),
        recovery::State::Reattaching
    );
    assert_eq!(count(&words, "Reconnecting…"), 2, "{words:?}");
    assert!(
        shown(&words, "garden kept running on Lab. Joining it again."),
        "{words:?}"
    );
}

#[test]
#[cfg(unix)]
fn a_machine_that_cant_be_reached_says_why_on_its_rows_and_pane_and_retries_from_a_row() {
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    let machine = connector_machine(
        dir.path(),
        "echo 'Permission denied (publickey).' >&2\nexit 255",
    );
    app.library.machines.push(machine.clone());
    let host = machine.entry(&app.space);
    let at = |folder: &str| Bookmark {
        name: folder.into(),
        directory: format!("~/{folder}"),
        ..host.clone()
    };
    app.library.bookmarks.push(at("notes"));
    app.open(at("workplace"), None);
    app.browse_machine(host.clone(), &ctx);
    app.select(0);
    let start = Instant::now();
    while !(app.tabs[0]
        .client
        .connection_state()
        .couldnt_connect()
        .is_some()
        && matches!(app.remote.reach(&host), remote_sessions::Reach::Failed(_)))
    {
        painted(&mut app, &ctx, vec![]);
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(20));
    }
    let words = painted(&mut app, &ctx, vec![]);
    let side = |word: &str| {
        words
            .iter()
            .filter(|(text, pos)| text == word && pos.x < 263.)
            .map(|(_, pos)| *pos)
            .collect::<Vec<_>>()
    };
    assert_eq!(side("Couldn't connect").len(), 2, "{words:?}");
    assert!(
        words
            .iter()
            .any(|(text, _)| text == "Couldn't connect · Check connection and authentication"),
        "{words:?}"
    );
    let retries = side("Retry");
    assert_eq!(retries.len(), 2, "{words:?}");
    let on = |row: &str| {
        let y = side(row)[0].y;
        *retries.iter().find(|r| (r.y - y).abs() < 26.).unwrap()
    };
    let (notes, workplace) = (on("notes"), on("workplace"));
    // The saved workspace's Retry reaches its machine again.
    press(&mut app, &ctx, notes);
    assert!(matches!(
        app.remote.reach(&host),
        remote_sessions::Reach::Checking
    ));
    assert_eq!(app.tabs.len(), 1, "a row's Retry opens nothing");
    // The open workspace's Retry connects it again, in the same workspace.
    press(&mut app, &ctx, workplace);
    assert_eq!(
        app.tabs[0].client.connection_state(),
        recovery::State::Connecting
    );
    assert_eq!(app.tabs.len(), 1);
}

#[test]
#[cfg(unix)]
fn creating_a_workspace_on_a_machine_opens_only_that_one_and_home_only_when_chosen() {
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    // A machine whose home already has a Cellix running in it, started there
    // some other way. Its HOME is named through a link.
    std::fs::create_dir_all(dir.path().join("real/hyurts")).unwrap();
    std::os::unix::fs::symlink(dir.path().join("real"), dir.path().join("home")).unwrap();
    let (home_id, work_id) = ("a".repeat(32), "b".repeat(32));
    bootstrap::tests::executable(
        dir.path(),
        "cellix",
        &format!(
            r#"
            home=$(cd -P "$HOME" && pwd -P)
            case "$1" in
                --version) echo 'cellix {version}' ;;
                --help) echo 'cellix --desktop-attach TOKEN'; echo 'cellix --desktop-sessions' ;;
                --desktop-sessions)
                    if [ -d "$home/workplace" ]; then
                        printf '[["%s","{home_id}"],["%s/workplace","{work_id}"]]\n' "$home" "$home"
                    else
                        printf '[["%s","{home_id}"]]\n' "$home"
                    fi ;;
                --desktop) printf '\033]777;cellix;1;ready;{work_id}\033\\'; exec sleep 30 ;;
                --desktop-attach) printf '\033]777;cellix;1;ready;%s\033\\' "$2"; exec sleep 30 ;;
                *) exit 92 ;;
            esac
        "#,
            version = env!("CARGO_PKG_VERSION"),
        ),
    );
    let machine = connector_machine(
        dir.path(),
        r#"[ "$#" = 1 ] || exit 91
export HOME="${0%/*}/home/hyurts" PATH="${0%/*}:/usr/bin:/bin"
cd "$HOME" && exec sh -c "$1""#,
    );
    app.edit_machine(None);
    app.draft.kind = Kind::RemoteCommand;
    app.draft.name = machine.name.clone();
    app.draft.host = machine.host.clone();
    app.save_machine(&ctx).unwrap();
    let host = app.library.machines[0].entry(&app.space);
    let start = Instant::now();
    // The machine's page counts its running workspaces once it has asked.
    let settle = |app: &mut Desktop| loop {
        let words = painted(app, &ctx, vec![]);
        if words
            .iter()
            .any(|(t, _)| t.starts_with("Cellix ") && t.contains(" running workspace"))
        {
            return words;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "{words:?}");
        std::thread::sleep(Duration::from_millis(20));
    };
    let words = settle(&mut app);
    // Home is running there, but nobody chose it here: no workspace of its own.
    assert!(!words.iter().any(|(t, _)| t == "hyurts"), "{words:?}");
    assert!(
        words
            .iter()
            .any(|(t, _)| t.ends_with("0 running workspaces")),
        "{words:?}"
    );
    assert!(app.sidebar_groups()[&host.machine_key()].is_empty());

    // Add workspace, type the new folder's name and create it.
    app.add_workspace(Some(host.clone()));
    let find = |words: &[(String, egui::Pos2)], word: &str| {
        words.iter().find(|(t, _)| t == word).map(|(_, p)| *p)
    };
    let mut words = painted(&mut app, &ctx, vec![]);
    while find(&words, "No visible subfolders. Type a name to create one.").is_none() {
        assert!(start.elapsed() < Duration::from_secs(20), "{words:?}");
        std::thread::sleep(Duration::from_millis(20));
        words = painted(&mut app, &ctx, vec![]);
    }
    painted(&mut app, &ctx, vec![Event::Text("workplace".into())]);
    let words = painted(&mut app, &ctx, vec![]);
    let create = find(&words, "Create and open");
    press(
        &mut app,
        &ctx,
        create.unwrap_or_else(|| panic!("{words:?}")),
    );
    while app
        .tabs
        .first()
        .is_none_or(|tab| tab.client.connection_state() != recovery::State::Connected)
    {
        painted(&mut app, &ctx, vec![]);
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(dir.path().join("real/hyurts/workplace").is_dir());

    // Its machine is asked again, and now lists home and the new workspace.
    app.browse_machine(host.clone(), &ctx);
    let words = settle(&mut app);
    assert_eq!(app.tabs.len(), 1);
    assert!(!words.iter().any(|(t, _)| t == "hyurts"), "{words:?}");
    let rows = app.sidebar_groups()[&host.machine_key()].clone();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].0.name, "workplace");
    assert_eq!(rows[0].1, Some(0));
    assert_eq!(
        app.remote.identity(&rows[0].0),
        Some(work_id.as_str()),
        "the open workspace is the one its machine lists"
    );

    // Home chosen on purpose is a workspace, once, and finds the Cellix there.
    let mut chosen = host.clone();
    chosen.name = machines::folder_name(&chosen);
    app.library.bookmarks.push(chosen.clone());
    let rows = app.sidebar_groups()[&host.machine_key()].clone();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows.iter().filter(|(b, _)| b.directory == "~").count(), 1);
    assert_eq!(app.remote.identity(&chosen), Some(home_id.as_str()));
}

#[test]
#[cfg(unix)]
fn a_workspace_opened_through_a_link_is_one_row_by_its_name_and_closing_it_leaves_none() {
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    // As on a cloud desktop: ~/workplace is a link to /workplace/<user>, and
    // the CLI names a workspace by its folder with links resolved.
    std::fs::create_dir_all(dir.path().join("home/hyurts")).unwrap();
    std::fs::create_dir_all(dir.path().join("workplace/hyurts")).unwrap();
    std::os::unix::fs::symlink(
        dir.path().join("workplace/hyurts"),
        dir.path().join("home/hyurts/workplace"),
    )
    .unwrap();
    let id = "d".repeat(32);
    bootstrap::tests::executable(
        dir.path(),
        "cellix",
        &format!(
            r#"
            running="${{0%/*}}/running"
            case "$1" in
                --version) echo 'cellix {version}' ;;
                --help) echo 'cellix --desktop-attach TOKEN'; echo 'cellix --desktop-sessions' ;;
                --desktop-sessions)
                    if [ -f "$running" ]; then
                        printf '[["%s","{id}"]]\n' "$(cat "$running")"
                    else
                        echo '[]'
                    fi ;;
                --desktop) (cd -P "$3" && pwd -P) > "$running"
                    printf '\033]777;cellix;1;ready;{id}\033\\'; exec sleep 30 ;;
                --desktop-attach) printf '\033]777;cellix;1;ready;%s\033\\' "$2"; exec sleep 30 ;;
                *) exit 92 ;;
            esac
        "#,
            version = env!("CARGO_PKG_VERSION"),
        ),
    );
    let machine = connector_machine(
        dir.path(),
        r#"[ "$#" = 1 ] || exit 91
export HOME="${0%/*}/home/hyurts" PATH="${0%/*}:/usr/bin:/bin"
cd "$HOME" && exec sh -c "$1""#,
    );
    app.edit_machine(None);
    app.draft.kind = Kind::RemoteCommand;
    app.draft.name = machine.name.clone();
    app.draft.host = machine.host.clone();
    app.save_machine(&ctx).unwrap();
    let host = app.library.machines[0].entry(&app.space);
    let key = host.machine_key();
    let start = Instant::now();
    let settle = |app: &mut Desktop| loop {
        let words = painted(app, &ctx, vec![]);
        if words
            .iter()
            .any(|(t, _)| t.starts_with("Cellix ") && t.contains(" running workspace"))
        {
            return words;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "{words:?}");
        std::thread::sleep(Duration::from_millis(20));
    };
    settle(&mut app);

    // Add workspace, type the folder's name, open the link that's there.
    app.add_workspace(Some(host.clone()));
    let find = |words: &[(String, egui::Pos2)], word: &str| {
        words.iter().find(|(t, _)| t == word).map(|(_, p)| *p)
    };
    let mut words = painted(&mut app, &ctx, vec![]);
    while find(&words, "workplace").is_none() {
        assert!(start.elapsed() < Duration::from_secs(20), "{words:?}");
        std::thread::sleep(Duration::from_millis(20));
        words = painted(&mut app, &ctx, vec![]);
    }
    painted(&mut app, &ctx, vec![Event::Text("workplace".into())]);
    let words = painted(&mut app, &ctx, vec![]);
    let open = find(&words, "Open folder");
    press(&mut app, &ctx, open.unwrap_or_else(|| panic!("{words:?}")));
    while app
        .tabs
        .first()
        .is_none_or(|tab| tab.client.connection_state() != recovery::State::Connected)
    {
        painted(&mut app, &ctx, vec![]);
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(app.tabs[0].entry.name, "workplace");

    // The machine lists it by the folder the link leads to: one row, by
    // the name it was opened by.
    app.browse_machine(host.clone(), &ctx);
    let words = settle(&mut app);
    assert!(
        words
            .iter()
            .any(|(t, _)| t.ends_with("1 running workspace"))
    );
    assert!(!words.iter().any(|(t, _)| t == "hyurts"), "{words:?}");
    let rows = app.sidebar_groups()[&key].clone();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!((rows[0].0.name.as_str(), rows[0].1), ("workplace", Some(0)));
    // Opening it again by the folder's own name finds the one open.
    let mut other = host.clone();
    other.directory = dir
        .path()
        .join("workplace/hyurts")
        .canonicalize()
        .unwrap()
        .display()
        .to_string();
    app.open(other, None);
    assert_eq!(app.tabs.len(), 1);

    // Kept running and closed here, it's still one row, by its name.
    app.select(0);
    app.ask_close(closing::Scope::Workspace);
    app.confirm_close(&ctx, true);
    assert!(app.tabs.is_empty());
    let words = painted(&mut app, &ctx, vec![]);
    assert!(!words.iter().any(|(t, _)| t == "hyurts"), "{words:?}");
    let rows = app.sidebar_groups()[&key].clone();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!((rows[0].0.name.as_str(), rows[0].1), ("workplace", None));
    assert_eq!(app.remote.identity(&rows[0].0), Some(id.as_str()));

    // Opened again and stopped, nothing offers to join the session it ended.
    app.open(rows[0].0.clone(), None);
    while app.tabs[0].client.connection_state() != recovery::State::Restored {
        painted(&mut app, &ctx, vec![]);
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(20));
    }
    app.ask_close(closing::Scope::Workspace);
    app.confirm_close(&ctx, false);
    assert!(app.tabs.is_empty());
    let words = painted(&mut app, &ctx, vec![]);
    assert!(!words.iter().any(|(t, _)| t == "hyurts"), "{words:?}");
    let rows = app.sidebar_groups()[&key].clone();
    assert_eq!(rows.len(), 1, "only the saved workspace: {rows:?}");
    assert_eq!(app.remote.identity(&rows[0].0), None);
    assert!(app.running_entries().is_empty());
}

/// Ticks each workspace and settles what reopened at launch, as each frame's logic does,
/// then draws the frame, and gives back the words it drew.
#[cfg(unix)]
fn launch_frame(app: &mut Desktop, ctx: &Context) -> String {
    for tab in &mut app.tabs {
        tab.tick(ctx);
    }
    app.reopen_ended();
    frame(app, ctx, None)
}

/// Desktop's state after Keep Running: `tabs` saved with the identities that rejoin them,
/// to be reopened at the next launch.
#[cfg(unix)]
fn kept(path: &std::path::Path, tabs: Vec<(Bookmark, Option<String>)>) {
    let mut state = Library::load(path).unwrap();
    for (b, _) in &tabs {
        if b.kind != Kind::Local {
            state.machines.push(Machine {
                kind: b.kind,
                host: b.host.clone(),
                name: b.host.clone(),
            });
        }
    }
    state.tabs = tabs;
    state.kept = true;
    state.save(path).unwrap();
}

/// A workspace in a Vitrine guest that Keep Running left comes back through the guest's
/// console, as a Vitrine workspace opens, and never through SSH. The guest here, as the
/// person's, has a console and no SSH server: 0.37.0 rejoined it by its session's identity,
/// which takes SSH or a command connection, and the pane said "This guest needs an SSH
/// server…". The Cellix the console starts joins the session still running in the folder,
/// so the workspace is the one that kept running.
#[test]
#[cfg(all(unix, feature = "cli-smoke"))]
fn a_kept_vitrine_workspace_reopens_through_its_console_without_ssh() {
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("vitrine.log");
    let session = "0123456789abcdef0123456789abcdef";
    // The guest's console is signed in already, at a shell that reports its prompt. What
    // Desktop types there is read back, and the Cellix it starts answers for the session
    // still running in the folder.
    bootstrap::tests::executable(
        dir.path(),
        "vitrine",
        &format!(
            r#"
printf '%s\n' "$*" >> '{log}'
case "$1" in
    __reach) echo 'ssh=0 console=1' ;;
    console)
        stty -echo -icanon min 1
        printf '\033]633;A\007guest $ \033]633;B\007'
        IFS= read -r line
        payload=${{line##* }}
        script=$(printf %s "$payload" | base64 -d | gzip -dc)
        case "$script" in
            *"'--desktop-attach'"*) echo 'typed: rejoin by identity' >> '{log}' ;;
            *"'--desktop' 'auto' '/home/ws/dev/maven'"*) echo 'typed: open the folder' >> '{log}' ;;
            *) echo 'typed: something else' >> '{log}' ;;
        esac
        printf '\033]777;cellix;1;ready;{session}\033\\'
        printf '\033]777;cellix;1;inbox;[]\033\\'
        IFS= read -r done ;;
    *) echo 'No SSH server answers in it.' >&2; exit 255 ;;
esac
"#,
            log = log.display()
        ),
    );
    bootstrap::TEST_VITRINE.with(|v| *v.borrow_mut() = Some(dir.path().join("vitrine")));
    let maven = Bookmark {
        name: "maven".into(),
        space: "Personal".into(),
        kind: Kind::Vitrine,
        host: "Test guest".into(),
        directory: "/home/ws/dev/maven".into(),
        keepalive: None,
    };
    let path = dir.path().join("desktop.json");
    for id in [Some(session.to_owned()), None] {
        let restore = id.is_none();
        kept(&path, vec![(maven.clone(), id)]);
        if restore {
            let mut state = Library::load(&path).unwrap();
            state.restore = true;
            state.kept = false;
            state.save(&path).unwrap();
        }
        std::fs::write(&log, "").unwrap();

        let ctx = Context::default();
        let mut app = Desktop::load(path.clone(), &ctx).unwrap();
        assert_eq!(app.tabs.len(), 1, "the workspace reopens by itself");
        let read = || std::fs::read_to_string(&log).unwrap_or_default();
        let deadline = Instant::now() + Duration::from_secs(10);
        let waiting_since = Instant::now();
        let mut told = false;
        while !app.tabs[0].client.live() {
            say_what_waits(&app, dir.path(), waiting_since, &mut told);
            let words = launch_frame(&mut app, &ctx);
            assert!(!words.contains("SSH"), "{words}");
            assert!(
                Instant::now() < deadline,
                "{}\n{}",
                read(),
                app.tabs[0].client.diagnostics()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let calls = read();
        assert!(calls.contains("console Test guest"), "{calls}");
        assert!(calls.contains("typed: open the folder"), "{calls}");
        assert!(
            !calls
                .lines()
                .any(|l| l.starts_with("ssh") || l.contains("rejoin")),
            "{calls}"
        );
        let client = &app.tabs[0].client;
        assert_eq!(
            client.identity(),
            Some(session),
            "the session that kept running"
        );
        assert_eq!(client.connection_state(), recovery::State::Connected);
        app.tabs[0].client.disconnect();
    }
}

/// A local workspace that Keep Running left, whose session ended while Desktop was closed,
/// opens its folder again at launch without asking. Nothing ran in it to keep, so its
/// Cellix stopped once Desktop let go of it: 0.37.0 tried to rejoin it by its identity,
/// found nothing, and asked the person to Reopen folder.
#[test]
#[cfg(unix)]
fn a_kept_local_workspace_whose_session_ended_reopens_without_asking_for_its_folder() {
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().canonicalize().unwrap().join("adpilot");
    std::fs::create_dir(&project).unwrap();
    let log = dir.path().join("cellix.log");
    let ended = "f".repeat(32);
    let fresh = "0123456789abcdef0123456789abcdef";
    // The CLI as it answers: no session has the identity Keep Running saved, and opening
    // the folder starts one.
    bootstrap::tests::executable(
        dir.path(),
        "cellix",
        &format!(
            r#"
if [ "$1" = --help ]; then echo 'cellix --desktop-attach TOKEN THEME FOLDER'; exit 0; fi
printf '%s\n' "$*" >> '{log}'
case "$1" in
    --desktop-attach) printf '\033]777;cellix;1;missing\033\\' >&2; exit 78 ;;
    --desktop)
        printf '\033]777;cellix;1;ready;{fresh}\033\\'
        printf '\033]777;cellix;1;inbox;[]\033\\'
        exec sleep 30 ;;
esac
exit 2
"#,
            log = log.display()
        ),
    );
    TEST_CLI.with(|cli| *cli.borrow_mut() = Some(dir.path().join("cellix")));
    let adpilot = Bookmark {
        name: "adpilot".into(),
        space: "Personal".into(),
        directory: project.display().to_string(),
        ..Default::default()
    };
    let path = dir.path().join("desktop.json");
    kept(&path, vec![(adpilot, Some(ended.clone()))]);

    let ctx = Context::default();
    let mut app = Desktop::load(path.clone(), &ctx).unwrap();
    assert_eq!(app.tabs.len(), 1, "the workspace reopens by itself");
    let read = || std::fs::read_to_string(&log).unwrap_or_default();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !app.tabs[0].client.live() {
        let words = launch_frame(&mut app, &ctx);
        assert!(
            !words.contains("Reopen folder") && !words.contains("Original session ended"),
            "{words}"
        );
        assert!(
            Instant::now() < deadline,
            "{}\n{}",
            read(),
            app.tabs[0].client.diagnostics()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let folder = project.display().to_string();
    assert_eq!(
        read().lines().collect::<Vec<_>>(),
        [
            format!("--desktop-attach {ended} auto {folder}"),
            format!("--desktop auto {folder}")
        ],
        "rejoined by its identity first, then opened"
    );
    assert_eq!(app.tabs.len(), 1);
    assert_eq!(app.tabs[0].client.identity(), Some(fresh));
    assert_eq!(
        app.tabs[0].client.connection_state(),
        recovery::State::Connected
    );
    // Settled: a session that ends later is the person's to reopen, as before.
    assert!(!app.tabs[0].client.reopened);
    app.save_changes();
    assert_eq!(
        Library::load(&path).unwrap().tabs[0].1.as_deref(),
        Some(fresh)
    );
    app.tabs[0].client.disconnect();
}

#[test]
#[cfg(unix)]
fn drawing_cellix_directly_is_on_by_default_and_the_setting_survives_restart() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let path = dir.path().join("profiles.json");
    std::fs::write(&path, br#"{"restore":false}"#).unwrap();
    for fallback in [false, true] {
        let mut app = Desktop::load(path.clone(), &ctx).unwrap();
        assert_eq!(app.library.terminal_workspaces, fallback);
        app.page = Page::Settings;
        frame(&mut app, &ctx, None);
        let rows = painted(&mut app, &ctx, vec![]);
        let pos = rows
            .iter()
            .find(|(t, _)| t == "Draw Cellix directly")
            .unwrap_or_else(|| panic!("{rows:?}"))
            .1;
        press(&mut app, &ctx, pos + vec2(4., 4.));
        assert_ne!(app.library.terminal_workspaces, fallback);
        app.save_changes();
    }
    assert!(!Library::load(&path).unwrap().terminal_workspaces);
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the embedded Chromium view belongs to macOS"
)]
fn the_person_can_take_over_a_page_between_two_agent_opens() {
    #[cfg(target_os = "macos")]
    crate::browser::tests::check_takeover();
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the embedded Chromium view belongs to macOS"
)]
fn only_a_forwarded_document_can_open_another_preview_port_and_https_keeps_the_host() {
    #[cfg(target_os = "macos")]
    crate::browser::tests::check_preview_origins();
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the embedded Chromium view belongs to macOS"
)]
fn an_ssh_view_opens_pages_here_and_keeps_takeover_after_reconnect() {
    #[cfg(target_os = "macos")]
    crate::browser::tests::check_request(true);
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the embedded Chromium view belongs to macOS"
)]
fn a_pinned_comment_sends_its_text_and_selector_only_on_click() {
    #[cfg(target_os = "macos")]
    crate::browser::tests::check_card();
}

#[test]
#[cfg(unix)]
fn the_update_dialog_can_wait_and_launches_only_after_a_click() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("desktop.json"), &ctx).unwrap();
    let marker = dir.path().join("restarted");
    bootstrap::tests::executable(
        dir.path(),
        "desktop",
        &format!("echo yes >> '{}'", marker.display()),
    );
    app.updates.launch = Some(dir.path().join("desktop"));
    let button = |app: &mut Desktop, label: &str| {
        painted(app, &ctx, vec![]);
        let shown = painted(app, &ctx, vec![]);
        shown
            .iter()
            .find(|(text, _)| text == label)
            .unwrap_or_else(|| panic!("no {label} {shown:?}"))
            .1
    };
    let version = semver::Version::new(99, 1, 0);
    app.updates.installed("Cellix CLI", version.clone());
    let pos = button(&mut app, "Later");
    press(&mut app, &ctx, pos);
    assert!(app.updates.prompt().is_none());
    app.updates.installed("Cellix Desktop", version);
    assert!(app.updates.prompt().is_none(), "one offer per version");
    assert!(!marker.exists());
    app.updates
        .installed("Cellix Desktop", semver::Version::new(99, 2, 0));
    let pos = button(&mut app, "Restart Now");
    press(&mut app, &ctx, pos);
    // The shell makes the file before it writes the line: wait for the line.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while std::fs::read_to_string(&marker).unwrap_or_default() != "yes\n" {
        assert!(std::time::Instant::now() < deadline, "{}", app.error);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(app.updates.prompt().is_none());
}

/// The update dialog's buttons stand as tall as the close dialogs', under the same hairline,
/// and Restart Now is in Title Case as their buttons are (ui-expert's review of the restart
/// scenes, 2026-12-21).
#[test]
fn the_update_dialog_has_the_close_dialogs_buttons_and_hairline() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("desktop.json"), &ctx).unwrap();
    app.updates
        .installed("Cellix CLI", semver::Version::new(99, 1, 0));
    let input = || RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1024., 720.))),
        ..Default::default()
    };
    headless(&ctx, input(), |ui| app.draw(ui));
    let shapes: Vec<_> = headless(&ctx, input(), |ui| app.draw(ui))
        .shapes
        .into_iter()
        .map(|s| s.shape)
        .collect();
    let text = |label: &str| {
        shapes.iter().find_map(|s| match s {
            Shape::Text(t) if t.galley.text() == label => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        })
    };
    let restart = text("Restart Now").expect("Restart Now, in Title Case");
    let body = text("Cellix CLI 99.1.0 is installed.").expect("the body");
    // A button's frame: the smallest rectangle painted under its words.
    let frame = |at: egui::Pos2| {
        (shapes.iter())
            .filter_map(|s| match s {
                Shape::Rect(r) if r.rect.contains(at) && r.rect.height() < 100. => Some(r.rect),
                _ => None,
            })
            .min_by(|a, b| a.area().total_cmp(&b.area()))
            .expect("a button's frame")
    };
    for label in ["Restart Now", "Later"] {
        let height = frame(text(label).unwrap()).height();
        assert_eq!(height, 32., "{label} is {height} px tall");
    }
    let hairline = shapes.iter().any(|s| match s {
        Shape::LineSegment { points, .. } => {
            points[0].y == points[1].y
                && points[0].y > body.y
                && points[0].y < restart.y
                && (points[1].x - points[0].x).abs() > 300.
        }
        _ => false,
    });
    assert!(hairline, "no hairline between the words and the buttons");
}

/// Closing a machine's workspaces names the machine once, under the title, and each
/// workspace by its name alone (ui-expert's review of the quit scenes, 2026-12-21).
// `painted` is Unix's; Windows still compiles Desktop's tests (0.39.0's CI).
#[cfg(unix)]
#[test]
fn closing_a_machine_names_the_machine_once() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("desktop.json"), &ctx).unwrap();
    for name in ["Orchard", "Cider press"] {
        app.tabs.push(Tab {
            entry: Bookmark {
                name: name.into(),
                directory: dir.path().display().to_string(),
                space: app.space.clone(),
                ..Default::default()
            },
            client: Terminal::new(
                Profile::Shell {
                    executable: "/bin/sh".into(),
                    directory: dir.path().to_owned(),
                },
                None,
            ),
            shell: None,
            in_shell: false,
            shell_focus: false,
            disconnected: false,
        });
    }
    app.select(0);
    app.ask_close(closing::Scope::Machine);
    painted(&mut app, &ctx, vec![]);
    let shown: Vec<String> = painted(&mut app, &ctx, vec![])
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    let destination = app.tabs[0].entry.destination();
    assert!(
        shown
            .iter()
            .any(|t| t == &format!("{destination}   ·   2 open")),
        "the machine, under the title: {shown:?}"
    );
    for name in ["Orchard", "Cider press"] {
        assert!(
            !shown
                .iter()
                .any(|t| t == &format!("{name}   ·   {destination}")),
            "{name} names the machine again: {shown:?}"
        );
    }
    assert!(
        shown.iter().filter(|t| *t == "Cider press").count() >= 2,
        "Cider press is listed in the dialog as well as the sidebar: {shown:?}"
    );
}

#[test]
#[cfg(unix)]
fn a_failed_restart_keeps_desktop_open_and_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("desktop.json"), &ctx).unwrap();
    app.updates.launch = Some(dir.path().join("gone"));
    app.restart_now(&ctx);
    assert!(frame(&mut app, &ctx, None).contains("Could not restart Desktop"));
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the embedded Chromium view belongs to macOS"
)]
fn opening_a_second_page_keeps_the_first_tabs_comment_and_address() {
    #[cfg(target_os = "macos")]
    crate::browser::tests::check_tabs();
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the embedded Chromium view belongs to macOS"
)]
fn command_shift_b_hides_and_restores_the_same_browser_tabs() {
    #[cfg(target_os = "macos")]
    crate::browser::tabs::tests::check_shortcuts();
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the embedded Chromium view belongs to macOS"
)]
fn site_approval_is_explicit_scoped_to_the_origin_and_machine_and_revocable() {
    #[cfg(target_os = "macos")]
    crate::browser::drive::check_approvals();
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the embedded Chromium view belongs to macOS"
)]
fn a_terminal_handoff_opens_the_browser_without_restoring_or_replacing_kept_tabs() {
    #[cfg(target_os = "macos")]
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("desktop.json");
        let project = dir.path().join("fruit");
        std::fs::create_dir(&project).unwrap();
        let previous = Bookmark {
            name: "Other".into(),
            space: "Personal".into(),
            directory: dir.path().display().to_string(),
            ..Default::default()
        };
        kept(&path, vec![(previous, Some("a".repeat(32)))]);
        let before = std::fs::read(&path).unwrap();
        let url = "http://localhost:5173/fruit";
        TEST_CLI.with(|cli| *cli.borrow_mut() = Some(dir.path().join("absent")));
        let mut app = Desktop::load_window(
            path.clone(),
            &Context::default(),
            Some((project.to_str().unwrap(), url, None)),
        )
        .unwrap();
        TEST_CLI.with(|cli| *cli.borrow_mut() = None);
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(
            app.tabs[0].entry.directory,
            project.canonicalize().unwrap().display().to_string()
        );
        crate::browser::tests::check_handoff(
            &app.tabs[0].client.visual_view().unwrap().browser,
            url,
        );
        app.save_changes();
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let mut main = Library::load(&path).unwrap();
        main.tabs[0].1 = Some("b".repeat(32));
        main.keyboard
            .keybindings
            .insert("Edit: Copy".into(), vec!["Cmd+K".into()]);
        main.save(&path).unwrap();
        app.library.appearance.font.points = 19;
        app.save_changes();
        main.appearance.font.points = 19;
        assert!(Library::load(&path).unwrap() == main);
    }
}

/// A console-only guest with a working server protocol. Its terminal
/// launcher fails, but the server's view protocol is available. The bare
/// prompt is never permission to type. Only the button sends the bootstrap.
/// A guest as the console workspace tests have it: a stand-in `vitrine console` that is a shell
/// on a pty with its own home, and a stand-in `cellix` that runs `before_attach` (shell) before
/// it execs the real CLI for `attach`. Gives the real CLI's path.
#[cfg(all(unix, feature = "cli-smoke"))]
fn console_guest(dir: &std::path::Path, before_attach: &str) -> PathBuf {
    let slow = if before_attach.is_empty() {
        String::new()
    } else {
        format!("if [ \"$1\" = attach ]; then {before_attach}; fi")
    };
    let bin = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../target/debug/cellix")
        .canonicalize()
        .unwrap();
    bootstrap::tests::executable(
        dir,
        "cellix",
        &format!(
            r#"
echo "$1" >> "$HOME/calls"
if [ "$1" = --desktop ]; then printf '\033]777;cellix;1;missing\033\\'; exit 78; fi
{slow}
exec '{bin}' "$@"
"#,
            bin = bin.display(),
            slow = slow
        ),
    );
    bootstrap::tests::executable(
        dir,
        "vitrine",
        &format!(
            r#"
case "$1" in
__reach) echo 'ssh=0 console=1';;
console)
export HOME='{home}' PATH='{home}:/usr/bin:/bin' SHELL=/bin/sh XDG_CACHE_HOME='{home}/cache'
cd "$HOME" || exit 1
stty -echo -icanon min 1 time 0
printf '› '
IFS= read -r line
stty sane
exec sh -c "$line" ;;
*) exit 33;;
esac"#,
            home = dir.display()
        ),
    );
    bootstrap::TEST_VITRINE.with(|v| *v.borrow_mut() = Some(dir.join("vitrine")));
    bin
}

#[cfg(all(unix, feature = "cli-smoke"))]
const MARKER_BYTES: &str = r#"for b in '\033' ']' 7 7 7 ';' c e l l i x ';' 1 ';' s t a r t i n g '\033' '\\'; do printf "$b" >&2; sleep 0.01; done"#;

/// The workspace opens on the console's bare prompt, after `before_attach`: shell the stand-in
/// `cellix` runs first, as `attach` (empty: nothing).
#[cfg(all(unix, feature = "cli-smoke"))]
fn open_on_the_console(before_attach: &str) {
    use std::time::{Duration, Instant};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let project = dir.join("dev/maven");
    std::fs::create_dir_all(&project).unwrap();
    let bin = console_guest(dir, before_attach);
    // Its server runs as the guest's home says.
    let _served = Served::new(&bin, &[&project])
        .env("HOME", dir)
        .env("XDG_CACHE_HOME", dir.join("cache"));
    let entry = Bookmark {
        name: "maven".into(),
        space: "Personal".into(),
        kind: Kind::Vitrine,
        host: "Test guest".into(),
        directory: project.display().to_string(),
        keepalive: None,
    };
    let ctx = Context::default();
    let mut app = Desktop::load(dir.join("desktop.json"), &ctx).unwrap();
    app.open(entry, None);
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut pressed = false;
    let waiting_since = Instant::now();
    let mut told = false;
    while !app.tabs[0].client.live() {
        say_what_waits(&app, dir, waiting_since, &mut told);
        let words = painted(&mut app, &ctx, vec![]);
        if !pressed && let Some((_, pos)) = words.iter().find(|(t, _)| t == "Start Cellix") {
            assert!(!dir.join("calls").exists());
            press(&mut app, &ctx, *pos);
            pressed = true;
            assert_ne!(
                app.tabs[0].client.connection_state(),
                recovery::State::Console
            );
        }
        let client = &app.tabs[0].client;
        assert!(
            Instant::now() < deadline
                && !matches!(client.connection_state(), recovery::State::Blocked(_)),
            "{} {words:?}",
            client.diagnostics()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let log = std::fs::read_to_string(dir.join("calls")).unwrap();
    assert!(
        pressed
            && log.lines().any(|line| line == "attach")
            && !log.lines().any(|line| line == "--desktop"),
        "{log}"
    );
    assert!(app.tabs[0].client.identity().is_some());
    app.tabs[0].client.disconnect();
}

/// A workspace whose first data is larger than 32 KiB compressed stays open on a Vitrine
/// console: that message came without its end, which was sent with the next, and Desktop
/// dropped the workspace the moment it had opened (0.42.0 and 0.42.1). Dropped for another
/// reason, Retry brings it back through the console, waiting for its last connection to let
/// go, where it said that rejoining needs SSH, or that the console was in use.
#[cfg(all(unix, feature = "cli-smoke"))]
#[test]
fn a_large_workspace_stays_open_on_a_console_and_retry_brings_it_back() {
    use std::time::{Duration, Instant};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let project = dir.join("dev/maven");
    std::fs::create_dir_all(&project).unwrap();
    let mut x = 0x9e37_79b9_7f4a_7c15_u64;
    for _ in 0..4000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        std::fs::write(project.join(format!("{x:016x}.txt")), "").unwrap();
    }
    let bin = console_guest(dir, "");
    let _served = Served::new(&bin, &[&project])
        .env("HOME", dir)
        .env("XDG_CACHE_HOME", dir.join("cache"));
    let entry = Bookmark {
        name: "maven".into(),
        space: "Personal".into(),
        kind: Kind::Vitrine,
        host: "Test guest".into(),
        directory: project.display().to_string(),
        keepalive: None,
    };
    let ctx = Context::default();
    let mut app = Desktop::load(dir.join("desktop.json"), &ctx).unwrap();
    app.open(entry, None);
    for round in ["opened", "retried"] {
        let deadline = Instant::now() + Duration::from_secs(40);
        let (mut pressed, mut told) = (false, false);
        let waiting_since = Instant::now();
        let mut live = None;
        // Up, and still up two seconds on.
        while live.is_none_or(|at: Instant| at.elapsed() < Duration::from_secs(2)) {
            say_what_waits(&app, dir, waiting_since, &mut told);
            let words = painted(&mut app, &ctx, vec![]);
            if !pressed && let Some((_, pos)) = words.iter().find(|(t, _)| t == "Start Cellix") {
                press(&mut app, &ctx, *pos);
                pressed = true;
            }
            let client = &app.tabs[0].client;
            assert!(
                Instant::now() < deadline
                    && !matches!(client.connection_state(), recovery::State::Blocked(_))
                    && (live.is_none() || client.live()),
                "{round}: {} {words:?}",
                client.diagnostics()
            );
            if client.live() {
                live.get_or_insert_with(Instant::now);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(pressed, "{round} on the console");
        app.tabs[0].client.disconnect();
        if round == "opened" {
            app.tabs[0].client.retry();
        }
    }
}

#[cfg(all(unix, feature = "cli-smoke"))]
#[test]
fn bare_prompt_starts_the_workspace_on_the_console_without_a_legacy_launch() {
    open_on_the_console("");
}

/// A server that takes over a second to start makes `cellix attach` print its 'starting'
/// marker on the PTY that carries the Welcome, with no line ending; the Welcome was passed
/// over as not armored, the workspace never opened and sat at 'Opening the workspace…' until
/// the 150 s deadline. Hung every time before the marker was taken out of the stream.
#[cfg(all(unix, feature = "cli-smoke"))]
#[test]
fn a_workspace_opens_when_the_servers_starting_marker_comes_right_before_its_welcome() {
    // The marker a slow server's `cellix attach` prints, a byte at a time with no line ending,
    // on the PTY the Welcome is printed on, just before it: every byte its own read.
    open_on_the_console(MARKER_BYTES);
}

/// A Vitrine workspace over its console alone, as the person's guest, has no SSH server: the
/// browser's forward goes through the console's helper (#179). The guest here is a shell on a
/// pty with its own home, the real helper and CLI, and a small web server on the guest's
/// loopback. A page's request goes out through the forward Desktop's browser gives it, and
/// the answer, 5 MB that must arrive whole, comes back through the helper.
#[cfg(all(unix, feature = "cli-smoke"))]
#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "Desktop's browser, which forwards through the console, is macOS's"
)]
fn a_vitrine_workspaces_browser_reaches_the_guests_web_server_through_its_console() {
    #[cfg(target_os = "macos")]
    {
        use std::io::{Read, Write};
        use std::time::{Duration, Instant};
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let project = dir.join("dev/maven");
        std::fs::create_dir_all(&project).unwrap();
        let bin = repo_cli();
        bootstrap::tests::executable(
            dir,
            "cellix",
            &format!(
                r#"
echo "$1" >> "$HOME/calls"
if [ "$1" = --desktop ]; then printf '\033]777;cellix;1;missing\033\\'; exit 78; fi
exec '{}' "$@"
"#,
                bin.display()
            ),
        );
        bootstrap::tests::executable(
            dir,
            "vitrine",
            &format!(
                r#"
case "$1" in
__reach) echo 'ssh=0 console=1';;
console)
export HOME='{home}' PATH='{home}:/usr/bin:/bin' SHELL=/bin/sh XDG_CACHE_HOME='{home}/cache'
cd "$HOME" || exit 1
stty -echo -icanon min 1 time 0
printf '› '
IFS= read -r line
stty sane
exec sh -c "$line" ;;
*) exit 33;;
esac"#,
                home = dir.display()
            ),
        );
        bootstrap::TEST_VITRINE.with(|v| *v.borrow_mut() = Some(dir.join("vitrine")));
        let _served = Served::new(&bin, &[&project])
            .env("HOME", dir)
            .env("XDG_CACHE_HOME", dir.join("cache"));
        // The guest's web server: it answers any request with 5 MB of a known pattern.
        let body: Vec<u8> = (0..5_000_000u32).map(|i| (i % 251) as u8).collect();
        let guest = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let guest_port = guest.local_addr().unwrap().port();
        let served_body = body.clone();
        // The guest's server ends with the test, even where the test fails: a guard stops and
        // joins it.
        struct Listening(
            std::sync::Arc<std::sync::atomic::AtomicBool>,
            Option<std::thread::JoinHandle<()>>,
        );
        impl Drop for Listening {
            fn drop(&mut self) {
                self.0.store(true, std::sync::atomic::Ordering::SeqCst);
                if let Some(join) = self.1.take() {
                    let _ = join.join();
                }
            }
        }
        guest.set_nonblocking(true).unwrap();
        let stopped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let accepting = stopped.clone();
        let _listening = Listening(
            stopped,
            Some(std::thread::spawn(move || {
                while !accepting.load(std::sync::atomic::Ordering::SeqCst) {
                    let Ok((stream, _)) = guest.accept() else {
                        std::thread::sleep(Duration::from_millis(5));
                        continue;
                    };
                    let _ = stream.set_nonblocking(false);
                    let body = served_body.clone();
                    std::thread::spawn(move || {
                        let mut stream = stream;
                        let mut request = [0u8; 4096];
                        let n = stream.read(&mut request).unwrap_or(0);
                        // `/small/N` is a small file of its own; any other path is the big page.
                        let line = String::from_utf8_lossy(&request[..n]).into_owned();
                        let small: Option<usize> = line
                            .split_whitespace()
                            .nth(1)
                            .and_then(|path| path.strip_prefix("/small/"))
                            .and_then(|n| n.parse().ok());
                        let body = match small {
                            Some(i) => body[i..i + 3000 + i].to_vec(),
                            None => body,
                        };
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(head.as_bytes());
                        let _ = stream.write_all(&body);
                    });
                }
            })),
        );
        let entry = Bookmark {
            name: "maven".into(),
            space: "Personal".into(),
            kind: Kind::Vitrine,
            host: "Test guest".into(),
            directory: project.display().to_string(),
            keepalive: None,
        };
        let ctx = Context::default();
        let mut app = Desktop::load(dir.join("desktop.json"), &ctx).unwrap();
        app.open(entry, None);
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut pressed = false;
        let waiting_since = Instant::now();
        let mut told = false;
        while !app.tabs[0].client.live() {
            say_what_waits(&app, dir, waiting_since, &mut told);
            let words = painted(&mut app, &ctx, vec![]);
            if !pressed && let Some((_, pos)) = words.iter().find(|(t, _)| t == "Start Cellix") {
                press(&mut app, &ctx, *pos);
                pressed = true;
            }
            let client = &app.tabs[0].client;
            assert!(
                Instant::now() < deadline
                    && !matches!(client.connection_state(), recovery::State::Blocked(_)),
                "{} {words:?}",
                client.diagnostics()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        // The helper greeted with ports, so the browser has a tunnel of the console's own.
        let address = format!("http://127.0.0.1:{guest_port}/");
        let mut forwarded = None;
        while forwarded.is_none() {
            painted(&mut app, &ctx, vec![]);
            let view = app.tabs[0]
                .client
                .visual_view()
                .expect("a workspace Desktop draws");
            assert!(view.browser.uses_ssh(), "the console carries pages");
            forwarded = view.browser.forward_for_test(&address).expect("a forward");
            assert!(Instant::now() < deadline, "no forward for {address}");
            std::thread::sleep(Duration::from_millis(10));
        }
        let url = forwarded.unwrap();
        let local: u16 = url
            .trim_start_matches("http://127.0.0.1:")
            .trim_end_matches('/')
            .parse()
            .unwrap_or_else(|_| panic!("a loopback address, got {url}"));
        assert_ne!(
            local, guest_port,
            "the page does not reach the guest directly"
        );
        let page = std::thread::spawn(move || {
            let mut page = std::net::TcpStream::connect(("127.0.0.1", local)).unwrap();
            page.set_read_timeout(Some(Duration::from_secs(30)))
                .unwrap();
            page.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n")
                .unwrap();
            let mut answer = Vec::new();
            page.read_to_end(&mut answer).expect("a clean end");
            answer
        });
        // A key typed meanwhile waits for the next frame, so the longest time between the starts of
        // two frames while the page loads is the longest a key waits in Desktop (the helper's own
        // share is measured by its tests).
        let started = Instant::now();
        let mut last = Instant::now();
        let mut longest = Duration::ZERO;
        while !page.is_finished() {
            let frame = Instant::now();
            longest = longest.max(frame - last);
            last = frame;
            painted(&mut app, &ctx, vec![]);
            assert!(Instant::now() < deadline, "the page never finished");
            std::thread::sleep(Duration::from_millis(5));
        }
        let loading = started.elapsed();
        let answer = page.join().unwrap();
        eprintln!(
            "5 MB page through the console: {loading:?}, longest wait for a frame {longest:?}"
        );
        assert!(
            longest < Duration::from_millis(100),
            "a key waited {longest:?} for a frame while a page loaded"
        );
        let split = answer.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        assert!(answer.starts_with(b"HTTP/1.1 200 OK"));
        assert_eq!(
            answer.len() - split,
            body.len(),
            "a whole page, not a cut one"
        );
        assert!(answer[split..] == body[..], "the bytes the guest sent");
        // An ordinary page: forty small files asked for at once, each answered whole, while the
        // window goes on drawing. Forty is under the console's limit on page connections (64).
        let pages: Vec<_> = (0..40usize)
            .map(|i| {
                let (body, small) = (
                    body.clone(),
                    format!("GET /small/{i} HTTP/1.1\r\nHost: x\r\n\r\n"),
                );
                std::thread::spawn(move || {
                    let mut page = std::net::TcpStream::connect(("127.0.0.1", local)).unwrap();
                    page.set_read_timeout(Some(Duration::from_secs(30)))
                        .unwrap();
                    page.write_all(small.as_bytes()).unwrap();
                    let mut answer = Vec::new();
                    page.read_to_end(&mut answer).expect("a clean end");
                    let split = answer.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
                    assert!(answer[split..] == body[i..i + 3000 + i], "small file {i}");
                })
            })
            .collect();
        let mut longest = Duration::ZERO;
        let mut last = Instant::now();
        while !pages.iter().all(|p| p.is_finished()) {
            let frame = Instant::now();
            longest = longest.max(frame - last);
            last = frame;
            painted(&mut app, &ctx, vec![]);
            assert!(Instant::now() < deadline, "the small files never finished");
            std::thread::sleep(Duration::from_millis(5));
        }
        for page in pages {
            page.join().expect("every small file whole");
        }
        eprintln!("40 small files in parallel: longest wait for a frame {longest:?}");
        assert!(longest < Duration::from_millis(100), "{longest:?}");
        app.tabs[0].client.disconnect();
    }
}

/// The servers a test starts with the real CLI, stopped when it ends. Made once the test's
/// folders are named and before its windows, so it's dropped after them and before the
/// folders: it stops each folder's server (`cellix server stop --yes`, run as the server was),
/// then waits until nothing runs from the folder or its sessions folder. Left to end by
/// themselves, a server still in a git call and a session host outlived their tests, which
/// verify's guard counts as left running.
/// The CLI this checkout built.
#[cfg(all(unix, feature = "cli-smoke"))]
pub(crate) fn repo_cli() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../target/debug/cellix")
        .canonicalize()
        .unwrap()
}

#[cfg(all(unix, feature = "cli-smoke"))]
pub(crate) struct Served {
    cli: PathBuf,
    projects: Vec<PathBuf>,
    env: Vec<(String, std::ffi::OsString)>,
    clear: bool,
    /// A home whose every served folder is stopped, as a guest's picker chose them.
    under: Option<PathBuf>,
}

#[cfg(all(unix, feature = "cli-smoke"))]
impl Served {
    pub(crate) fn new(cli: &std::path::Path, projects: &[&std::path::Path]) -> Served {
        Served {
            cli: cli.to_owned(),
            projects: projects.iter().map(|p| p.to_path_buf()).collect(),
            env: Vec::new(),
            clear: false,
            under: None,
        }
    }

    /// Every folder served under `home`, the server running with `home` as its home.
    pub(crate) fn under(cli: &std::path::Path, home: &std::path::Path) -> Served {
        // A guest's console keeps its servers' sessions in its own home's cache, not the
        // test's: a stop runs as they did, and what they left is looked for there.
        let mut served = Served::new(cli, &[])
            .env("HOME", home)
            .env("XDG_CACHE_HOME", home.join(".cache"));
        served.under = Some(home.to_owned());
        served
    }

    /// The server ran with this set, as a guest's or a test's own home.
    pub(crate) fn env(mut self, name: &str, value: impl AsRef<std::ffi::OsStr>) -> Served {
        self.env.push((name.into(), value.as_ref().to_owned()));
        self
    }

    /// The server ran with nothing else of the test's environment.
    pub(crate) fn clear_env(mut self) -> Served {
        self.clear = true;
        self
    }

    fn var(&self, name: &str) -> Option<std::ffi::OsString> {
        let set = self.env.iter().rev().find(|(n, _)| n == name);
        match set {
            Some((_, value)) => Some(value.clone()),
            None if self.clear => None,
            None => std::env::var_os(name),
        }
    }

    /// Where the server keeps the folder's sessions, as `cellix` finds it: the folder under
    /// the sessions base whose `project` names it.
    fn sessions_of(&self, project: &std::path::Path) -> Option<PathBuf> {
        let named = project.display().to_string();
        (self.served().into_iter()).find_map(|(folder, p)| (p == named).then_some(folder))
    }

    /// Each sessions folder the server keeps, with the folder it's for, as its `project` says.
    fn served(&self) -> Vec<(PathBuf, String)> {
        let cache = (self.var("XDG_CACHE_HOME").map(PathBuf::from))
            .or_else(|| {
                self.var("HOME")
                    .map(|home| PathBuf::from(home).join(".cache"))
            })
            .unwrap_or_else(std::env::temp_dir);
        let base = cache.join("cellix").join("sessions");
        let Ok(folders) = std::fs::read_dir(base) else {
            return Vec::new();
        };
        (folders.flatten().map(|entry| entry.path()))
            .filter_map(|folder| {
                let project = std::fs::read_to_string(folder.join("project")).ok()?;
                Some((folder, project))
            })
            .collect()
    }
}

#[cfg(all(unix, feature = "cli-smoke"))]
impl Drop for Served {
    fn drop(&mut self) {
        use std::time::{Duration, Instant};
        if let Some(home) = &self.under {
            // A server with no session keeps no sessions folder: each is found as it runs.
            let home = home.display().to_string();
            let found = (serving().into_iter()).filter(|folder| folder.starts_with(&home));
            self.projects
                .extend(found.map(PathBuf::from).collect::<Vec<_>>());
        }
        let projects: Vec<PathBuf> = (self.projects.iter())
            .map(|p| p.canonicalize().unwrap_or_else(|_| p.clone()))
            .collect();
        let mut within: Vec<PathBuf> = self.under.iter().cloned().collect();
        within.extend(projects.iter().filter_map(|p| self.sessions_of(p)));
        within.extend(projects.iter().cloned());
        within.extend(self.projects.iter().cloned());
        let mut said = Vec::new();
        self.stop(&projects, &mut said);
        // A server still stopping, as one in a git call or told by another already, says it
        // didn't stop: it's asked again once, and only what still runs at the end fails.
        let again = Instant::now() + Duration::from_secs(10);
        let end = Instant::now() + Duration::from_secs(30);
        let mut asked_again = false;
        while let Some(left) = running_from(&within) {
            if !asked_again && Instant::now() > again {
                asked_again = true;
                self.stop(&projects, &mut said);
            }
            if Instant::now() > end {
                if !std::thread::panicking() {
                    panic!(
                        "still running from the test's folders:\n{left}\nstopped:\n{}",
                        said.join("\n")
                    );
                }
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[cfg(all(unix, feature = "cli-smoke"))]
impl Served {
    /// `cellix server stop --yes` on each of `projects`, as the server ran, saying what each
    /// answered into `said`.
    fn stop(&self, projects: &[PathBuf], said: &mut Vec<String>) {
        for project in projects {
            let mut command = std::process::Command::new(&self.cli);
            if self.clear {
                command.env_clear();
            }
            command
                .args(["server", "stop", "--yes"])
                .arg(project)
                .envs(self.env.iter().map(|(n, v)| (n, v)))
                .stdin(std::process::Stdio::null());
            let stopped = command.output();
            said.push(format!("{}: {stopped:?}", project.display()));
        }
    }
}

/// The folder of each `cellix serve` running, as `ps` lists it.
#[cfg(all(unix, feature = "cli-smoke"))]
fn serving() -> Vec<String> {
    let Ok(out) = std::process::Command::new("ps")
        .args(["-axo", "command="])
        .output()
    else {
        return Vec::new();
    };
    (String::from_utf8_lossy(&out.stdout).lines())
        .filter_map(|line| Some(line.split_once("cellix serve ")?.1.to_string()))
        .collect()
}

/// What still runs from any of `within`, as `ps` lists it, or None.
#[cfg(all(unix, feature = "cli-smoke"))]
fn running_from(within: &[PathBuf]) -> Option<String> {
    let out = std::process::Command::new("ps")
        .args(["-axo", "pid=,command="])
        .output()
        .ok()?;
    let within: Vec<String> = within.iter().map(|p| p.display().to_string()).collect();
    let left: Vec<&str> = (std::str::from_utf8(&out.stdout).ok()?.lines())
        .filter(|line| within.iter().any(|w| line.contains(w.as_str())))
        .collect();
    (!left.is_empty()).then(|| left.join("\n"))
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the embedded Chromium view belongs to macOS"
)]
fn chromium_replies_belong_to_the_approved_document_even_after_a_same_url_reload() {
    #[cfg(target_os = "macos")]
    crate::browser::drive::check_document_reply();
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the embedded Chromium view belongs to macOS"
)]
fn stop_and_take_over_pause_the_browser_until_the_person_hands_it_back() {
    #[cfg(target_os = "macos")]
    crate::browser::controls::check_stop();
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the embedded Chromium view belongs to macOS"
)]
fn extension_actions_open_a_local_tab_and_leave_the_original_draft_alone() {
    #[cfg(target_os = "macos")]
    crate::browser::tabs::tests::check_action_tabs();
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the embedded Chromium view belongs to macOS"
)]
fn only_local_browser_options_open_the_chromium_extension_manager() {
    #[cfg(target_os = "macos")]
    crate::browser::controls::check_extensions();
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the embedded Chromium view belongs to macOS"
)]
fn the_extension_link_box_takes_a_press_typing_and_a_paste_and_gives_the_keys_back() {
    #[cfg(target_os = "macos")]
    crate::browser::market::check_link_box();
}

#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "the browser pane belongs to macOS")]
fn a_port_stays_reserved_for_as_long_as_a_page_is_open_on_it() {
    #[cfg(target_os = "macos")]
    crate::browser::forward::tests::check_reserved_port();
}

#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "the browser pane belongs to macOS")]
fn a_retired_port_whose_rebind_failed_is_still_kept_out_of_reuse() {
    #[cfg(target_os = "macos")]
    crate::browser::forward::tests::check_retired_port();
}

#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "the browser pane belongs to macOS")]
fn an_emulated_tab_says_so_and_clear_is_one_press() {
    #[cfg(target_os = "macos")]
    crate::browser::controls::emulation_tests::check_emulated_tab();
}

#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "the browser pane belongs to macOS")]
fn a_loading_page_shows_stop_and_a_line_inside_the_fields_straight_part() {
    #[cfg(target_os = "macos")]
    crate::browser::controls::loading_tests::check_loading_line();
}

#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "the browser pane belongs to macOS")]
fn a_strip_that_is_clearing_says_so_and_offers_nothing_to_press() {
    #[cfg(target_os = "macos")]
    crate::browser::controls::emulation_tests::check_clearing_strip();
}

#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "the browser pane belongs to macOS")]
fn a_tab_that_was_asked_for_nothing_is_idle_but_an_action_still_waits_for_it() {
    #[cfg(target_os = "macos")]
    crate::browser::controls::loading_tests::check_idle_tab();
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the embedded Chromium view belongs to macOS"
)]
fn legacy_browser_cleanup_keeps_local_data_and_does_not_follow_links() {
    #[cfg(target_os = "macos")]
    crate::browser::migration::check_cleanup();
}

#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "macOS Chromium profiles")]
fn a_slow_browser_save_shows_progress_and_keeps_offline_changes_until_reconnect() {
    #[cfg(target_os = "macos")]
    crate::closing::check_browser_close();
}

#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "macOS Chromium profiles")]
fn closing_offline_retries_only_on_the_same_machine_even_after_a_lost_ack() {
    #[cfg(target_os = "macos")]
    crate::browser::remote::check_reconnect();
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the embedded Chromium view belongs to macOS"
)]
fn remote_profile_reloads_grants_history_and_session_cookies_and_shared_clear_revokes_them() {
    #[cfg(target_os = "macos")]
    crate::browser::remote::check_restore();
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "The Chromium extension manager is a Mac surface"
)]
fn store_install_shows_content_access_and_requires_the_person_to_confirm() {
    #[cfg(target_os = "macos")]
    browser::market::check_review();
}

/// Desktop's pointer after the pointer moves to `pos`, two frames on.
#[cfg(unix)]
fn pointer_over(app: &mut Desktop, ctx: &Context, pos: egui::Pos2) -> egui::CursorIcon {
    let screen = Some(Rect::from_min_size(pos2(0., 0.), vec2(1024., 720.)));
    let mut events = vec![Event::PointerMoved(pos)];
    let mut icon = egui::CursorIcon::Default;
    for _ in 0..2 {
        let input = RawInput {
            screen_rect: screen,
            events: std::mem::take(&mut events),
            ..Default::default()
        };
        icon = headless(ctx, input, |ui| app.draw(ui))
            .platform_output
            .cursor_icon;
    }
    icon
}

/// Whatever Desktop draws to be pressed shows the hand, as in VS Code and in Cellix itself:
/// the launcher's choices and the sidebar's workspaces. Where nothing is pressed, no hand
/// (#118).
#[test]
#[cfg(unix)]
fn the_pointer_is_the_hand_over_what_desktop_draws_to_press() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    let check = |app: &mut Desktop, words: &[&str]| {
        let painted = painted(app, &ctx, Vec::new());
        for word in words {
            // The last painted, which stands over the rest: the pane's Retry, not the row's.
            let Some((_, pos)) = painted.iter().rev().find(|(w, _)| w == word) else {
                panic!("no {word} in {painted:?}");
            };
            assert_eq!(
                pointer_over(app, &ctx, *pos),
                egui::CursorIcon::PointingHand,
                "over {word}"
            );
        }
    };
    check(
        &mut app,
        &[
            "Local folder",
            "SSH connection",
            "Custom command",
            "Vitrine",
        ],
    );
    let painted_home = painted(&mut app, &ctx, Vec::new());
    let (_, heading) = painted_home
        .iter()
        .find(|(w, _)| w == "Welcome to Cellix")
        .expect("the welcome");
    assert_ne!(
        pointer_over(&mut app, &ctx, *heading),
        egui::CursorIcon::PointingHand,
        "nothing to press in a heading"
    );
    app.open(
        Bookmark {
            name: "Orchard".into(),
            space: "Personal".into(),
            kind: Kind::Ssh,
            host: "orchard".into(),
            directory: "~".into(),
            ..Default::default()
        },
        Some("invalid".into()),
    );
    let rows = painted(&mut app, &ctx, Vec::new());
    let row = rows
        .iter()
        .filter(|(w, _)| w == "Orchard")
        .map(|(_, p)| *p)
        .min_by(|a, b| a.x.total_cmp(&b.x))
        .unwrap_or_else(|| panic!("no Orchard row in {rows:?}"));
    assert_eq!(
        pointer_over(&mut app, &ctx, row),
        egui::CursorIcon::PointingHand,
        "over the workspace's row in the sidebar: {rows:?}"
    );
    // The pane's buttons, and Settings' tabs, choices and boxes, are egui's own widgets.
    check(&mut app, &["Retry", "Details"]);
    let desktop = if ctx.os().is_mac() {
        Modifiers::COMMAND
    } else {
        Modifiers::CTRL | Modifiers::SHIFT
    };
    frame(&mut app, &ctx, Some((desktop, Key::Comma)));
    check(
        &mut app,
        &["This window", "Dark", "Motion", "Check and install", "Done"],
    );
}

#[test]
fn a_page_handed_to_a_new_window_names_the_agent_that_asked_for_it() {
    let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        crate::browser_args(&args(&["/work", "http://localhost:5173/"])),
        Some(("/work", "http://localhost:5173/", None))
    );
    assert_eq!(
        crate::browser_args(&args(&["/work", "http://localhost:5173/", "Codex"])),
        Some(("/work", "http://localhost:5173/", Some("Codex")))
    );
    assert_eq!(crate::browser_args(&args(&["/work"])), None);
    assert_eq!(crate::browser_args(&args(&["/work", "u", ""])), None);
}

/// Cancel on a long wait ends the attempt: the pane goes back to Retry, nothing of the attempt
/// is left running on the console, and a Welcome that would have come late opens nothing. The
/// stand-in `cellix` takes four seconds before it attaches; the long wait is made 300 ms.
#[cfg(all(unix, feature = "cli-smoke"))]
#[test]
fn cancel_on_a_long_wait_ends_the_attempt_and_a_late_welcome_opens_nothing() {
    use std::time::{Duration, Instant};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let project = dir.join("dev/maven");
    std::fs::create_dir_all(&project).unwrap();
    let bin = console_guest(dir, "sleep 4");
    let _served = Served::new(&bin, &[&project])
        .env("HOME", dir)
        .env("XDG_CACHE_HOME", dir.join("cache"));
    let entry = Bookmark {
        name: "maven".into(),
        space: "Personal".into(),
        kind: Kind::Vitrine,
        host: "Test guest".into(),
        directory: project.display().to_string(),
        keepalive: None,
    };
    let ctx = Context::default();
    let mut app = Desktop::load(dir.join("desktop.json"), &ctx).unwrap();
    app.open(entry, None);
    // The long wait counts from the first connect too, and under load that outlasts 300 ms: a
    // Cancel pressed then cancelled the login's connect, not the attempt under test, and raced
    // the console's greeting. Only the attempt after Start Cellix gets the short wait.
    app.tabs[0].client.long_after(Duration::from_secs(3600));
    let deadline = Instant::now() + Duration::from_secs(30);
    let (mut pressed, mut cancelled) = (false, false);
    while !cancelled {
        let words = painted(&mut app, &ctx, vec![]);
        if !pressed && let Some((_, pos)) = words.iter().find(|(t, _)| t == "Start Cellix") {
            press(&mut app, &ctx, *pos);
            app.tabs[0].client.long_after(Duration::from_millis(300));
            pressed = true;
        }
        if let Some((_, pos)) = words.iter().find(|(t, _)| t == "Cancel") {
            assert!(
                words.iter().any(|(t, _)| t
                    .starts_with("Cellix on Test guest hasn't answered for")
                    || t.starts_with("Cellix on Linux hasn't answered for")
                    || t.contains("hasn't answered for")),
                "{words:?}"
            );
            press(&mut app, &ctx, *pos);
            cancelled = true;
        }
        assert!(Instant::now() < deadline, "no long wait said {words:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
    // Back to Retry, as after any ended attempt.
    for _ in 0..20 {
        painted(&mut app, &ctx, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        app.tabs[0].client.connection_state(),
        recovery::State::Disconnected
    );
    // The stand-in's four seconds go by, and its Welcome would come after them.
    let until = Instant::now() + Duration::from_secs(7);
    while Instant::now() < until {
        painted(&mut app, &ctx, vec![]);
        assert!(
            !app.tabs[0].client.live(),
            "a late Welcome opened the workspace"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        app.tabs[0].client.connection_state(),
        recovery::State::Disconnected
    );
    // Nothing of the attempt is left on the console: no attach and no waiting stand-in.
    let listing = std::process::Command::new("ps")
        .args(["-axo", "command"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let here = dir.display().to_string();
    let left: Vec<&str> = listing
        .lines()
        .filter(|l| l.contains(&here) && (l.contains("attach") || l.contains("sleep 4")))
        .collect();
    assert!(left.is_empty(), "left running: {left:?}");
}

// The browser's forward (browser/forward.rs) is built on macOS alone, so its #179 tests are
// bodies there and these wrappers are built everywhere, ignored where they can't run.
#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the browser's forward is built on macOS"
)]
fn a_console_forward_carries_a_pages_request_to_the_guest_and_the_answer_back() {
    #[cfg(target_os = "macos")]
    crate::browser::forward::tests::a_console_forward_carries_a_pages_request_to_the_guest_and_the_answer_back();
}
#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the browser's forward is built on macOS"
)]
fn a_connection_the_guest_loses_mid_transfer_reaches_the_page_as_a_reset_not_a_clean_end() {
    #[cfg(target_os = "macos")]
    crate::browser::forward::tests::a_connection_the_guest_loses_mid_transfer_reaches_the_page_as_a_reset_not_a_clean_end();
}
#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the browser's forward is built on macOS"
)]
fn closing_the_tunnel_stops_its_console_listeners() {
    #[cfg(target_os = "macos")]
    crate::browser::forward::tests::closing_the_tunnel_stops_its_console_listeners();
}
#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the browser's forward is built on macOS"
)]
fn a_console_listener_ends_when_its_window_goes() {
    #[cfg(target_os = "macos")]
    crate::browser::forward::tests::a_console_listener_ends_when_its_window_goes();
}
#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the browser's forward is built on macOS"
)]
fn a_page_that_reads_nothing_does_not_hold_its_writer_past_the_window() {
    #[cfg(target_os = "macos")]
    crate::browser::forward::tests::a_page_that_reads_nothing_does_not_hold_its_writer_past_the_window();
}
#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the browser's forward is built on macOS"
)]
fn a_stopped_console_forward_has_let_go_of_its_port_when_the_stop_is_done() {
    #[cfg(target_os = "macos")]
    crate::browser::forward::tests::a_stopped_console_forward_has_let_go_of_its_port_when_the_stop_is_done();
}
#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the browser's forward is built on macOS"
)]
fn the_sixty_fifth_page_connection_is_reset_and_a_closed_one_lets_the_next_in() {
    #[cfg(target_os = "macos")]
    crate::browser::forward::tests::the_sixty_fifth_page_connection_is_reset_and_a_closed_one_lets_the_next_in();
}

/// A wait for a workspace that has gone past 20 s says what each side is waiting on, once: the
/// recovery's flags, what the console has said, and the processes alive under the test's
/// folder (#179). A person could sit in front of such a wait, so it is made to tell.
#[cfg(all(unix, feature = "cli-smoke"))]
pub(crate) fn say_what_waits(
    app: &Desktop,
    dir: &std::path::Path,
    since: std::time::Instant,
    told: &mut bool,
) {
    if *told || since.elapsed() < std::time::Duration::from_secs(20) {
        return;
    }
    *told = true;
    eprintln!(
        "still waiting after 20 s: {}",
        app.tabs[0].client.stall_report()
    );
    let listing = std::process::Command::new("ps")
        .args(["-axo", "pid,ppid,etime,stat,command"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let here = dir.display().to_string();
    for line in listing.lines() {
        if line.contains(&here) || line.contains("python3 -I") || line.contains("cellix attach") {
            eprintln!("  alive: {}", line.trim());
        }
    }
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the embedded Chromium view belongs to macOS"
)]
fn the_store_pages_own_install_button_opens_cellixs_review_for_that_extension_only() {
    #[cfg(target_os = "macos")]
    crate::browser::market::check_review_from_page();
}

/// Desktop's own folders, left open by an earlier version, are closed at start, and what they're
/// in, the person's own, is as it was (0.40.1).
#[test]
#[cfg(unix)]
fn desktops_own_folders_are_the_persons_alone_from_start() {
    use std::os::unix::fs::PermissionsExt;
    let own = directories::ProjectDirs::from("dev", "Cellix", "Cellix Desktop").unwrap();
    let mode = |path: &std::path::Path| {
        let meta = std::fs::symlink_metadata(path).unwrap();
        meta.permissions().mode() & 0o777
    };
    let folders = [own.config_dir(), own.data_dir(), own.cache_dir()];
    let mut before = Vec::new();
    for folder in folders {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        before.push(mode(folder.parent().unwrap()));
    }
    close_own_folders();
    for (folder, before) in folders.into_iter().zip(before) {
        assert_eq!(mode(folder), 0o700, "{}", folder.display());
        assert_eq!(mode(folder.parent().unwrap()), before, "what it's in");
    }
}
