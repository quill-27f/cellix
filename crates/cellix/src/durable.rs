//! Writing what must survive: the only copy of unsaved edits is the workspace's `state.json`
//! once a window has let go of them (#107). A write counts only once it's on disk: written to
//! a file of its own, made here and nowhere else, synced, renamed over the last, the folder
//! synced, and read back. One writer at a time, under the folder's lock.
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// A new id no other copy has had: what tells copies of kept state apart (Codex's third look
/// at #107, 4).
pub(crate) fn fresh_id() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    #[cfg(unix)]
    io::Read::read_exact(&mut File::open("/dev/urandom")?, &mut bytes)?;
    #[cfg(not(unix))]
    {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        bytes = (nanos ^ u128::from(std::process::id()) << 96).to_le_bytes();
    }
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// An exclusive lock on a file beside what's written, released when it's dropped. While it's
/// wanted or held, a save is under way (`saving`). Its file closes before that ends.
pub(crate) struct Lock {
    _file: File,
    _busy: Busy,
}

/// How many saves are under way in this process: waiting for the lock or holding it.
static UNDER_WAY: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// One save under way, for as long as it lives.
struct Busy;

impl Busy {
    fn new() -> Self {
        UNDER_WAY.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Self
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        UNDER_WAY.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Whether a save is under way in this process: a stop's watch lets it finish before it ends
/// Cellix.
pub(crate) fn saving() -> bool {
    UNDER_WAY.load(std::sync::atomic::Ordering::SeqCst) > 0
}

#[cfg(unix)]
impl Drop for Lock {
    fn drop(&mut self) {
        // Let go of by name: a program being started just then has a copy of the descriptor till
        // it runs, and closing this one alone would leave the lock taken as long.
        let _ = flocked(&self._file, libc::LOCK_UN);
    }
}

/// Takes `path`'s lock, waiting for another writer to finish. Made private to this account.
pub(crate) fn lock(path: &Path) -> io::Result<Lock> {
    let busy = Busy::new();
    let file = lock_file(path)?;
    #[cfg(unix)]
    flocked(&file, libc::LOCK_EX)?;
    Ok(Lock {
        _file: file,
        _busy: busy,
    })
}

/// The same, never waiting: None where another writer has it. No save is under way then.
pub(crate) fn try_lock(path: &Path) -> io::Result<Option<Lock>> {
    let busy = Busy::new();
    let file = lock_file(path)?;
    #[cfg(unix)]
    match flocked(&file, libc::LOCK_EX | libc::LOCK_NB) {
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(None),
        locked => locked?,
    }
    Ok(Some(Lock {
        _file: file,
        _busy: busy,
    }))
}

/// The file at `path` that's locked, made if it isn't there.
fn lock_file(path: &Path) -> io::Result<File> {
    if let Some(folder) = path.parent() {
        crate::private::folder(folder)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Never through a link someone left there.
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    cellix_components::private::open_or_make(&mut options, path)
}

/// `flock` on `file`, begun again where a signal cut it short.
#[cfg(unix)]
fn flocked(file: &File, how: i32) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    loop {
        // SAFETY: flock on a descriptor this owns; released when the file closes at the latest.
        if unsafe { libc::flock(file.as_raw_fd(), how) } == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// The folder `path` is in, made closed to everyone else if `make` and it isn't there, and only
/// if it's a folder of its own: never a link to another, as to another workspace's (Codex's recheck of #107, 8).
fn own_folder(path: &Path, make: bool) -> io::Result<&Path> {
    let folder = path
        .parent()
        .ok_or_else(|| io::Error::other("no folder to write in"))?;
    if make {
        crate::private::folder(folder)?;
    }
    let meta = std::fs::symlink_metadata(folder)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(io::Error::other(format!(
            "{} isn't a folder of its own",
            folder.display()
        )));
    }
    Ok(folder)
}

/// What's at `path`, read only from its own folder and never through a link: None where
/// nothing is, and an error where something is but can't be read, which is never taken for
/// nothing (Codex's recheck of #107, 4 and 8). Only a plain file is read: a pipe or a device
/// put there is never waited on (its third look).
pub(crate) fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    #[cfg(test)]
    if FAIL_READS.with(|fail| fail.get() > 0) {
        FAIL_READS.with(|fail| fail.set(fail.get() - 1));
        return Err(io::Error::other("couldn't be read (a test's)"));
    }
    match own_folder(path, false) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        other => other?,
    };
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Opening a pipe to read waits for a writer; this never does.
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    match options.open(path) {
        Ok(mut file) => {
            if !file.metadata()?.is_file() {
                return Err(io::Error::other(format!("{} isn't a file", path.display())));
            }
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut file, &mut bytes)?;
            Ok(Some(bytes))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Puts `bytes` at `path` so that once this says Ok they're there after a crash or a power
/// loss, and nothing else was: a file of its own beside it, created only if nothing has that
/// name (so never through a link), private, synced, then renamed over `path`, the folder
/// synced, and what's there read back. On a failure before the rename `path` holds what it
/// held; after it, `path` may hold `bytes` without their being sure, which a caller reads to
/// know (`read`).
/// Only where `still` says so once all but the rename is done: `path` is left as it was where it
/// doesn't.
pub(crate) fn write_while(path: &Path, bytes: &[u8], still: &dyn Fn() -> bool) -> io::Result<()> {
    #[cfg(test)]
    if FAIL_WRITES.with(|fail| fail.get() > 0) {
        FAIL_WRITES.with(|fail| fail.set(fail.get() - 1));
        return Err(io::Error::new(
            io::ErrorKind::StorageFull,
            "No space left on device (a test's)",
        ));
    }
    let folder = own_folder(path, true)?;
    let fresh = fresh_beside(path);
    let mut created = false;
    let written = (|| {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&fresh)?;
        created = true;
        cellix_components::private::give(&file, folder)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        #[cfg(debug_assertions)]
        held_for_test(bytes);
        #[cfg(test)]
        happens(&BEFORE_RENAME);
        if !still() {
            return Err(io::Error::other("what it was written for is over"));
        }
        std::fs::rename(&fresh, path)
    })();
    if let Err(error) = written {
        // Only what this made: a name taken before was someone else's.
        if created {
            let _ = std::fs::remove_file(&fresh);
        }
        return Err(error);
    }
    #[cfg(test)]
    happens(&AFTER_RENAME);
    #[cfg(test)]
    if FAIL_AFTER_RENAME.with(|fail| fail.replace(false)) {
        let unread = UNREAD_AFTER_RENAME.with(|unread| unread.replace(0));
        FAIL_READS.with(|fail| fail.set(fail.get() + unread));
        return Err(io::Error::other("the folder couldn't be synced (a test's)"));
    }
    sync_folder(folder)?;
    if read(path)?.as_deref() != Some(bytes) {
        return Err(io::Error::other(format!(
            "{} didn't read back as written",
            path.display()
        )));
    }
    Ok(())
}

/// A test's stand-in for a disk that's slow to take a save: written, and not yet in the last
/// one's place, one that has the words in the file `CELLIX_SAVE_HELD_FOR_TEST` names stands for
/// as long as that file is there. In no release: it would stand there with the lock.
#[cfg(debug_assertions)]
fn held_for_test(bytes: &[u8]) {
    let Some(at) = std::env::var_os("CELLIX_SAVE_HELD_FOR_TEST") else {
        return;
    };
    while std::fs::read(&at).is_ok_and(|words| {
        !words.is_empty() && bytes.windows(words.len()).any(|part| part == words)
    }) {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// What a test has happen at a point of the next write, once.
#[cfg(test)]
pub(crate) type Happens = std::cell::RefCell<Option<Box<dyn FnOnce()>>>;

#[cfg(test)]
fn happens(point: &'static std::thread::LocalKey<Happens>) {
    let then = point.with(|then| then.borrow_mut().take());
    if let Some(then) = then {
        then();
    }
}

#[cfg(test)]
thread_local! {
    /// Just before the next write is looked at once more and renamed into place.
    pub(crate) static BEFORE_RENAME: Happens = const { std::cell::RefCell::new(None) };
    /// Just after the next write was renamed into place.
    pub(crate) static AFTER_RENAME: Happens = const { std::cell::RefCell::new(None) };
    /// The next write fails just after its rename, as when the folder can't be synced.
    pub(crate) static FAIL_AFTER_RENAME: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The next this many reads fail, as when the disk won't answer for a moment.
    pub(crate) static FAIL_READS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// The next this many writes fail before they write anything, as on a full disk.
    pub(crate) static FAIL_WRITES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// As many reads as this fail after the write `FAIL_AFTER_RENAME` fails.
    pub(crate) static UNREAD_AFTER_RENAME: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// A name beside `path` no other write has: this process's, and a count it keeps.
fn fresh_beside(path: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let name = path
        .file_name()
        .map_or_else(|| "kept".to_string(), |n| n.to_string_lossy().into_owned());
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    path.with_file_name(format!(
        ".{name}.{}.{}.{nanos:x}.new",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    ))
}

/// Moves `from` beside itself as `{prefix}{when}.json`, under a name nothing has: linked there
/// only where nothing is, then let go of where it was, and the folder synced. Says where it
/// went. On a failure it's where it was, or under both names: never lost, and never put over
/// another (codex-106 on 7a7f1727, 6).
pub(crate) fn move_fresh(from: &Path, prefix: &str) -> io::Result<PathBuf> {
    let folder = own_folder(from, false)?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    for n in 0..64u32 {
        let tail = if n == 0 {
            String::new()
        } else {
            format!("-{n}")
        };
        let to = folder.join(format!("{prefix}{nanos:x}{tail}.json"));
        match std::fs::hard_link(from, &to) {
            Ok(()) => {
                std::fs::remove_file(from).map_err(|error| {
                    io::Error::other(format!(
                        "it's at {} too, but couldn't be let go of at {}: {error}",
                        to.display(),
                        from.display()
                    ))
                })?;
                sync_folder(folder)?;
                return Ok(to);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other("no name beside it is free"))
}

/// Keeps `bytes` at `path`, or where anything else is there, whatever it is, beside it under the
/// next name nothing has (`name-2.ext` and on): never in another's place. A file that holds these
/// very bytes already is the one. Says where they are, on disk as `write_while` puts them (#322).
pub(crate) fn keep_apart(path: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let end = path
        .extension()
        .map_or_else(String::new, |e| format!(".{}", e.to_string_lossy()));
    let mut fresh: Option<PathBuf> = None;
    let mut kept = Err(io::Error::other("no name beside it is free"));
    for n in 1..=64u32 {
        let to = match n {
            1 => path.to_path_buf(),
            n => path.with_file_name(format!("{stem}-{n}{end}")),
        };
        let holds = || read(&to).is_ok_and(|there| there.as_deref() == Some(bytes));
        if holds() {
            kept = Ok(to);
            break;
        }
        if std::fs::symlink_metadata(&to).is_ok() {
            continue;
        }
        let from = match &fresh {
            Some(from) => from.clone(),
            None => {
                let from = fresh_beside(path);
                write_while(&from, bytes, &|| true)?;
                fresh.insert(from).clone()
            }
        };
        match std::fs::hard_link(&from, &to) {
            Ok(()) => {
                kept = Ok(to);
                break;
            }
            // Another process took the name meanwhile, for the same bytes perhaps.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                if holds() {
                    kept = Ok(to);
                    break;
                }
            }
            Err(error) => {
                kept = Err(error);
                break;
            }
        }
    }
    if let Some(fresh) = fresh {
        let _ = std::fs::remove_file(&fresh);
        sync_folder(own_folder(path, false)?)?;
    }
    kept
}

/// Syncs the folder `path` is in, a folder of its own, so a removal there is on disk.
pub(crate) fn sync_folder_of(path: &Path) -> io::Result<()> {
    sync_folder(own_folder(path, false)?)
}

/// Syncs the folder, so the rename itself is on disk. Where a folder can't be opened to
/// sync, as on Windows, the rename is as durable as the system makes it.
fn sync_folder(folder: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        File::open(folder)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        let _ = folder;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A lock let go of is free at once, though a program being started has a copy of its
    /// descriptor yet: a tick that only tries would find it taken by no one.
    #[test]
    #[cfg(unix)]
    fn a_lock_let_go_of_is_free_whoever_has_a_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kept").join("state.lock");
        let first = lock(&path).unwrap();
        let copy = first._file.try_clone().unwrap();
        assert!(try_lock(&path).unwrap().is_none(), "taken twice");
        drop(first);
        assert!(try_lock(&path).unwrap().is_some(), "still taken by a copy");
        drop(copy);
    }

    /// What's kept apart goes in no other file's place: the same bytes are kept once, and beside
    /// anything else by that name, a folder or a link to nothing too, under the next (#322).
    #[test]
    fn what_is_kept_apart_replaces_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("kept");
        let at = |name: &str| folder.join(name);
        let first = keep_apart(&at("results.ipynb"), b"one").unwrap();
        assert_eq!(first, at("results.ipynb"));
        assert_eq!(keep_apart(&first, b"one").unwrap(), first);
        std::fs::write(&first, "the person's").unwrap();
        std::fs::create_dir(at("results-2.ipynb")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("nowhere", at("results-3.ipynb")).unwrap();
        #[cfg(not(unix))]
        std::fs::write(at("results-3.ipynb"), "other").unwrap();
        for _ in 0..2 {
            assert_eq!(keep_apart(&first, b"one").unwrap(), at("results-4.ipynb"));
        }
        assert_eq!(std::fs::read(&first).unwrap(), b"the person's");
        assert_eq!(std::fs::read(at("results-4.ipynb")).unwrap(), b"one");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 4);
        assert!(!folder.join("nowhere").exists());
    }

    fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
        write_while(path, bytes, &|| true)
    }

    /// A link left where the new file would be is never followed: what it points at stays.
    #[test]
    #[cfg(unix)]
    fn a_write_never_follows_a_link_left_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let sentinel = dir.path().join("sentinel");
        std::fs::write(&sentinel, "mine").unwrap();
        let path = dir.path().join("state.json");
        // The old fixed name, and a lock that's a link.
        std::os::unix::fs::symlink(&sentinel, dir.path().join("state.json.new")).unwrap();
        std::os::unix::fs::symlink(&sentinel, dir.path().join("state.lock")).unwrap();
        assert!(lock(&dir.path().join("state.lock")).is_err());
        write(&path, b"kept").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"kept");
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"mine");
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "private to this account");
    }

    /// A folder that's a link, as to another workspace's, is never read or written through,
    /// and something that can't be read is never taken for nothing (Codex's recheck of #107,
    /// 4 and 8).
    #[test]
    #[cfg(unix)]
    fn a_linked_folder_or_file_is_never_read_or_written_through() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("other");
        std::fs::create_dir(&other).unwrap();
        std::fs::write(other.join("state.json"), "theirs").unwrap();
        let linked = dir.path().join("linked");
        std::os::unix::fs::symlink(&other, &linked).unwrap();
        assert!(read(&linked.join("state.json")).is_err());
        assert!(write(&linked.join("state.json"), b"mine").is_err());
        assert_eq!(std::fs::read(other.join("state.json")).unwrap(), b"theirs");

        let own = dir.path().join("own");
        std::fs::create_dir(&own).unwrap();
        std::os::unix::fs::symlink(other.join("state.json"), own.join("state.json")).unwrap();
        assert!(
            read(&own.join("state.json")).is_err(),
            "a file that's a link"
        );
        assert_eq!(
            read(&own.join("none.json")).unwrap(),
            None,
            "nothing is nothing"
        );
    }

    /// A write that can't be made leaves what was there, and says so.
    #[test]
    fn a_failed_write_leaves_the_last_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        write(&path, b"first").unwrap();
        // A folder where the file should be renamed to can't be replaced by a file.
        let blocked = dir.path().join("blocked");
        std::fs::create_dir(&blocked).unwrap();
        std::fs::write(blocked.join("inside"), "x").unwrap();
        assert!(write(&blocked, b"second").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"first");
        let left: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".new"))
            .collect();
        assert!(left.is_empty(), "nothing left beside it: {left:?}");
    }

    /// A pipe, or anything but a plain file, put where the kept state goes is never waited on
    /// or taken for it: reading it says at once that it can't be read (Codex's third look at
    /// #107, hardening).
    #[cfg(unix)]
    #[test]
    fn a_pipe_in_place_of_the_kept_state_is_never_waited_on() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: mkfifo with a NUL-terminated path this owns.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let (said, heard) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = said.send(read(&path).is_err());
        });
        let answer = heard.recv_timeout(std::time::Duration::from_secs(5));
        assert_eq!(answer, Ok(true), "said at once, and not taken for a file");
    }
}
