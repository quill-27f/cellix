//! What Cellix keeps of the person's is theirs alone on a machine with other accounts. Its folders
//! are made closed to everyone else (0700), and its files readable only by them (0600), whatever
//! the umask, through `folder` and `write`. A folder that's there already is used only where it's
//! this user's own, or in Cellix's own folders a link this user made to one, which is followed and
//! never changed: never another account's, nor a link of theirs, which in the shared temporary
//! folder anyone could have made first. Every process closes Cellix's own folders at start
//! (`fence`), so what an earlier version left readable in them can't be reached (0.40.1).

use std::io;
use std::path::{Path, PathBuf};

/// Cellix's own folders, each the fence for what's under it: its cache, data and config, where
/// XDG names them, else under the home. The settings are under the home's `.config` whatever
/// XDG says, so both are here where they differ.
pub fn tops() -> Vec<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let home = var("HOME");
    let mut tops = Vec::new();
    if let Some(cache) = crate::hold::sessions_base().parent() {
        tops.push(cache.to_path_buf());
    }
    let data = var("XDG_DATA_HOME").or_else(|| home.as_ref().map(|h| h.join(".local/share")));
    let configs = [
        var("XDG_CONFIG_HOME"),
        home.as_ref().map(|h| h.join(".config")),
    ];
    for root in std::iter::once(data).chain(configs).flatten() {
        let top = root.join("cellix");
        if !tops.contains(&top) {
            tops.push(top);
        }
    }
    tops
}

/// Closes Cellix's own folders to everyone else, making those that aren't there: the first thing
/// every process does, so whichever writes first, what it writes is behind them. One that can't
/// be closed stops nothing: it's kept to be logged once, where there's a log (`unfenced`).
pub fn fence() {
    for top in tops() {
        #[cfg(unix)]
        let closed = cellix_components::private::close_as(&top, user(), chmod);
        #[cfg(not(unix))]
        let closed = cellix_components::private::close(&top);
        if let Err(e) = closed {
            note(&top, &e);
        }
    }
}

/// Keeps word that `folder`, one of Cellix's own, couldn't be closed, to be logged: once for
/// each, however often it's tried. Whether it's the first.
fn note(folder: &Path, why: &io::Error) -> bool {
    static NOTED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
    let (Ok(mut noted), Ok(mut failed)) = (NOTED.lock(), UNFENCED.lock()) else {
        return false;
    };
    if noted.iter().any(|at| at == folder) {
        return false;
    }
    noted.push(folder.to_path_buf());
    let folder = folder.display();
    failed.push(format!(
        "{folder} couldn't be closed to other accounts: {why}"
    ));
    true
}

static UNFENCED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// What couldn't be closed and hasn't been told yet.
pub(crate) fn unfenced() -> Vec<String> {
    UNFENCED
        .lock()
        .map(|mut failed| std::mem::take(&mut *failed))
        .unwrap_or_default()
}

/// Where a document is written as a page to open in a browser: Cellix's own cache, closed to
/// everyone else. It was a fixed folder in the shared temporary one, where on Linux every
/// account could read it, and another could have made it first, or put a link at its place.
pub fn pages() -> PathBuf {
    let cache = crate::hold::sessions_base();
    cache.parent().unwrap_or(&cache).join("pages")
}

/// Makes `path`, and what it's in that's missing, closed to everyone else, and closes each
/// that's there from Cellix's own folder down, only taking permissions away. Refuses where one of
/// those is another account's, or a link this user didn't make. One of this user's own that
/// can't be closed, as on a disk that keeps no permissions, is used and noted (`unfenced`):
/// refused, nothing the person did would be kept. Outside Cellix's folders, what
/// it's in is as it is, only `path` is held to the rule, and no link is followed.
pub fn folder(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        let Some(top) = top_of(path) else {
            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent)?;
            }
            return one(path, false, false);
        };
        let below = path.strip_prefix(&top).map_err(io::Error::other)?;
        let within = top.parent().unwrap_or(&top);
        cellix_components::private::make(within)?;
        // Under `sudo` with the person's home, their folders are used as before. In a folder
        // everyone can write to, as the temporary one with no home, whose they are still counts.
        let theirs = {
            use std::os::unix::fs::MetadataExt;
            user() == 0 && std::fs::metadata(within)?.mode() & 0o002 == 0
        };
        let below = below.to_path_buf();
        let mut at = top;
        one(&at, true, theirs)?;
        for part in below.components() {
            let std::path::Component::Normal(name) = part else {
                return Err(refused(path, "isn't a plain path"));
            };
            at.push(name);
            one(&at, true, theirs)?;
        }
        Ok(())
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(path)
}

/// Which of Cellix's own folders `path` is, or is in.
fn top_of(path: &Path) -> Option<PathBuf> {
    tops().into_iter().find(|top| path.starts_with(top))
}

/// Makes the folder `file` goes in: as `folder` does in Cellix's own, and anywhere else, a
/// project's or another program's, as any program makes it.
pub fn parent(file: &Path) -> io::Result<()> {
    let Some(parent) = file.parent() else {
        return Ok(());
    };
    match top_of(parent) {
        Some(_) => folder(parent),
        None => std::fs::create_dir_all(parent),
    }
}

/// The file at `path`, emptied to be written as it goes, as a log is: readable by this user
/// alone in Cellix's own folders, and anywhere else as any program makes it.
pub fn create(path: &Path) -> io::Result<std::fs::File> {
    parent(path)?;
    match top_of(path) {
        Some(_) => cellix_components::private::own_file(path),
        None => std::fs::File::create(path),
    }
}

/// Whether what's at `path` can be read, or nothing is there. What can't be read, as root's own
/// or on a failing disk, isn't known, so it's never taken for nothing and written over.
pub fn known(path: &Path) -> io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NONBLOCK);
    match options.open(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// `write`, of what was read from `path` and changed: only where that could be read (`known`).
pub fn rewrite(path: &Path, bytes: &[u8]) -> io::Result<()> {
    known(path)?;
    write(path, bytes)
}

/// Puts `bytes` at `path`, readable by this user alone, in a folder made as `folder` makes it:
/// written to a new file of its own beside it and renamed over `path`, so nothing there before,
/// a link someone put there included, is written through.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| io::Error::other("no folder to write in"))?;
    folder(parent)?;
    if path.file_name().is_none() {
        return Err(io::Error::other("no name to write at"));
    }
    for _ in 0..8 {
        // A short name of its own: added to `path`'s, a long one no longer fitted.
        let fresh = parent.join(format!(".{}.new", random_word()?));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        let mut file = match options.open(&fresh) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            opened => opened?,
        };
        // Not synced: what must outlive a power loss goes through `durable`.
        let written = cellix_components::private::give(&file, parent)
            .and_then(|()| std::io::Write::write_all(&mut file, bytes))
            .and_then(|()| std::fs::rename(&fresh, path));
        if written.is_err() {
            let _ = std::fs::remove_file(&fresh);
        }
        return written;
    }
    Err(io::Error::other("no free name to write beside it"))
}

/// A folder made new in the system's temporary one, at a name nobody could have taken first,
/// closed to everyone else, and gone when dropped. `tempfile` alone leaves a folder as open as
/// the umask does, which is to every account.
pub fn scratch() -> io::Result<tempfile::TempDir> {
    let mut made = tempfile::Builder::new();
    made.prefix("cellix-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        made.permissions(std::fs::Permissions::from_mode(0o700));
    }
    made.tempdir()
}

/// Closes a folder Cellix used before 0.40.1 in the shared temporary one, where it's a real one
/// of this user's own: nothing in it is deleted, or followed.
pub fn close_old(folder: &Path) {
    #[cfg(unix)]
    if let Ok(meta) = std::fs::symlink_metadata(folder)
        && meta.is_dir()
        && mine(&meta)
    {
        let _ = tighten(folder, &meta);
    }
    #[cfg(not(unix))]
    let _ = folder;
}

/// Eight random bytes in hex, for a name nobody could have taken first.
fn random_word() -> io::Result<String> {
    let mut bytes = [0u8; 8];
    #[cfg(unix)]
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom")?, &mut bytes)?;
    #[cfg(not(unix))]
    {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        bytes = (nanos as u64 ^ u64::from(std::process::id())).to_le_bytes();
    }
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// One folder: made closed to everyone else where it isn't there, and where it is, used only as a
/// real folder of this user's own, closed, or with `linked`, as a link this user made to a folder
/// of theirs, left as it is. With `theirs`, whoever's it is.
#[cfg(unix)]
fn one(at: &Path, linked: bool, theirs: bool) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    let found = match std::fs::symlink_metadata(at) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            match std::fs::DirBuilder::new().mode(0o700).create(at) {
                Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
                made => {
                    if made.is_ok() && theirs {
                        cellix_components::private::give_folder(at)?;
                    }
                    std::fs::symlink_metadata(at)?
                }
            }
        }
        found => found?,
    };
    let ours = |meta: &std::fs::Metadata| theirs || mine(meta);
    if linked && found.is_symlink() && ours(&found) {
        let led = std::fs::metadata(at)?;
        if led.is_dir() && ours(&led) {
            return Ok(());
        }
    }
    if !found.is_dir() || !ours(&found) {
        return Err(refused(at, "isn't a folder of this user's own"));
    }
    match tighten(at, &found) {
        // Cellix's own folder: used all the same, and said once.
        Err(e) if linked => {
            note(at, &e);
            Ok(())
        }
        closed => closed,
    }
}

/// Takes from a real folder of this user's own what lets anyone else in, and nothing else.
#[cfg(unix)]
fn tighten(at: &Path, meta: &std::fs::Metadata) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = meta.permissions().mode() & 0o7777;
    if mode & 0o077 == 0 {
        return Ok(());
    }
    chmod(at, mode & !0o077)
}

#[cfg(unix)]
fn chmod(at: &Path, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    #[cfg(test)]
    if FAIL_CHMOD.with(std::cell::Cell::get) {
        return Err(io::Error::from_raw_os_error(libc::EPERM));
    }
    std::fs::set_permissions(at, std::fs::Permissions::from_mode(mode))
}

#[cfg(unix)]
fn refused(at: &Path, why: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("{} {why}, so nothing is kept in it", at.display()),
    )
}

/// Whether what `meta` describes is this user's: another account's is never used.
#[cfg(unix)]
fn mine(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    meta.uid() == user()
}

/// This process's user, or in a test, the one it stands in for.
#[cfg(unix)]
fn user() -> u32 {
    #[cfg(test)]
    if let Some(uid) = AS_USER.with(std::cell::Cell::get) {
        return uid;
    }
    // SAFETY: geteuid only reads this process's user.
    unsafe { libc::geteuid() }
}

#[cfg(all(test, unix))]
thread_local! {
    /// The user a test stands in for, so a folder of this one's is another account's to it.
    static AS_USER: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
    /// Permissions can't be changed, as on a disk that keeps none.
    pub(crate) static FAIL_CHMOD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn mode(path: &Path) -> u32 {
        std::fs::symlink_metadata(path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777
    }

    #[test]
    fn a_folder_is_made_closed_whatever_the_umask() {
        // SAFETY: umask only sets this process's mask.
        unsafe { libc::umask(0o022) };
        let dir = tempfile::tempdir().unwrap();
        let deep = dir.path().join("a/b");
        folder(&deep).unwrap();
        assert_eq!(mode(&deep), 0o700);
        write(&deep.join("kept.txt"), b"the person's").unwrap();
        assert_eq!(mode(&deep.join("kept.txt")), 0o600);
        assert_eq!(
            std::fs::read(deep.join("kept.txt")).unwrap(),
            b"the person's"
        );
    }

    #[test]
    fn a_scratch_folder_is_closed_whatever_the_umask() {
        // SAFETY: umask only sets this process's mask.
        unsafe { libc::umask(0o022) };
        assert_eq!(mode(scratch().unwrap().path()), 0o700);
    }

    #[test]
    fn an_open_folder_of_ones_own_is_closed_and_anothers_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let open = dir.path().join("open");
        std::fs::create_dir(&open).unwrap();
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o755)).unwrap();
        folder(&open).unwrap();
        assert_eq!(mode(&open), 0o700, "closed");
        // Another account's, as one that made it first in the shared temporary folder.
        let theirs = dir.path().join("theirs");
        std::fs::create_dir(&theirs).unwrap();
        std::fs::set_permissions(&theirs, std::fs::Permissions::from_mode(0o777)).unwrap();
        // SAFETY: geteuid only reads this process's user.
        let me = unsafe { libc::geteuid() };
        AS_USER.with(|user| user.set(Some(me + 1)));
        let refused = folder(&theirs).unwrap_err();
        let written = write(&theirs.join("page.html"), b"the person's");
        AS_USER.with(|user| user.set(None));
        assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
        assert!(written.is_err(), "written into another's folder");
        assert!(!theirs.join("page.html").exists());
        assert_eq!(mode(&theirs), 0o777, "another's changed");
    }

    #[test]
    fn a_link_is_never_written_through_or_changed() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o755)).unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
        assert!(folder(&link).is_err(), "a link taken for a folder");
        assert_eq!(mode(&elsewhere), 0o755, "changed through the link");
        // A file there that's a link is replaced, and what it leads to is as it was.
        let victim = dir.path().join("victim");
        std::fs::write(&victim, "theirs").unwrap();
        let kept = dir.path().join("kept");
        folder(&kept).unwrap();
        std::os::unix::fs::symlink(&victim, kept.join("page.html")).unwrap();
        write(&kept.join("page.html"), b"the person's").unwrap();
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "theirs");
        let page = std::fs::symlink_metadata(kept.join("page.html")).unwrap();
        assert!(page.is_file() && mode(&kept.join("page.html")) == 0o600);
    }

    /// In Cellix's own folders a link the person made, as a cache on another disk, is followed
    /// and never changed; one another account made isn't followed (0.40.1).
    #[test]
    fn a_link_in_cellixs_own_folders_is_followed_only_where_the_person_made_it() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o755)).unwrap();
        let own = crate::hold::sessions_base().parent().unwrap().to_owned();
        let link = own.join(format!("linked-{}", random_word().unwrap()));
        folder(&own).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
        write(&link.join("in/kept.txt"), b"the person's").unwrap();
        assert_eq!(mode(&elsewhere), 0o755, "changed through the link");
        assert_eq!(mode(&elsewhere.join("in")), 0o700);
        assert_eq!(mode(&elsewhere.join("in/kept.txt")), 0o600);
        // SAFETY: geteuid only reads this process's user.
        let me = unsafe { libc::geteuid() };
        AS_USER.with(|user| user.set(Some(me + 1)));
        let followed = one(&link, true, false);
        AS_USER.with(|user| user.set(None));
        std::fs::remove_file(&link).unwrap();
        assert!(followed.is_err(), "another's link was followed");
    }

    #[test]
    fn an_old_folder_in_the_temporary_one_is_closed_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("cellix-pages");
        std::fs::create_dir(&old).unwrap();
        std::fs::write(old.join("notes.html"), "kept").unwrap();
        std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o755)).unwrap();
        close_old(&old);
        assert_eq!(mode(&old), 0o700);
        assert!(old.join("notes.html").exists(), "deleted");
        // A link there is left as it is, and what it leads to too.
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o755)).unwrap();
        let link = dir.path().join("cellix-pages-link");
        std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
        close_old(&link);
        assert_eq!(mode(&elsewhere), 0o755);
    }

    /// What Cellix keeps for a folder, as its side conversations, is readable by the person
    /// alone, in folders of theirs alone, under the usual umask (0.40.1).
    #[test]
    fn what_cellix_keeps_for_a_folder_is_the_persons_alone() {
        // SAFETY: umask only sets this process's mask.
        unsafe { libc::umask(0o022) };
        let root = tempfile::tempdir().unwrap();
        let kept = crate::hold::folder_of(root.path());
        let sessions = crate::hold::sessions_base();
        std::fs::create_dir_all(&sessions).unwrap();
        std::fs::set_permissions(&sessions, std::fs::Permissions::from_mode(0o755)).unwrap();
        crate::ask::save(root.path(), &crate::ask::Conversations::default());
        assert_eq!(mode(&kept.join("asks.json")), 0o600);
        for folder in [&kept, &sessions, sessions.parent().unwrap()] {
            assert_eq!(mode(folder), 0o700, "{}", folder.display());
        }
    }

    /// A name as long as a folder takes is written: what's written first beside it had a longer
    /// one, which didn't fit (claude-check on 0.40.1, 4).
    #[test]
    fn a_name_as_long_as_fits_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let page = dir.path().join("kept").join("a".repeat(250) + ".html");
        write(&page, b"words").unwrap();
        assert_eq!(std::fs::read(&page).unwrap(), b"words");
        let beside = std::fs::read_dir(page.parent().unwrap()).unwrap().count();
        assert_eq!(beside, 1);
    }

    /// Where permissions can't be changed, what Cellix keeps in its own folder is still kept, and
    /// that it couldn't be closed is noted once. Anywhere else it's still an error
    /// (claude-check on 0.40.1, B).
    #[test]
    fn a_folder_that_cant_be_closed_is_used_and_noted_once() {
        let root = tempfile::tempdir().unwrap();
        let kept = crate::hold::folder_of(root.path());
        folder(&kept).unwrap();
        let elsewhere = root.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        for at in [&kept, &elsewhere] {
            std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        FAIL_CHMOD.with(|fail| fail.set(true));
        let written = write(&kept.join("words"), b"kept");
        let outside = write(&elsewhere.join("words"), b"kept");
        FAIL_CHMOD.with(|fail| fail.set(false));
        written.unwrap();
        assert_eq!(std::fs::read(kept.join("words")).unwrap(), b"kept");
        assert!(outside.is_err(), "used outside Cellix's folders");
        assert!(
            !note(&kept, &io::Error::other("again")),
            "not noted, or twice"
        );
        // Another account's is still refused.
        AS_USER.with(|user| user.set(Some(super::user() + 1)));
        let theirs = write(&kept.join("words"), b"theirs");
        AS_USER.with(|user| user.set(None));
        assert!(theirs.is_err());
    }

    /// What can't be read is never taken for nothing and written over (claude-check on 0.40.1,
    /// A): the person's word list, unreadable for once, was lost to the next word learned.
    #[test]
    fn what_cant_be_read_is_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let words = dir.path().join("words.txt");
        std::fs::write(&words, "cellix\n").unwrap();
        let close = |mode| {
            std::fs::set_permissions(&words, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        let speller = crate::spell::Spell::start(Some(words.clone()));
        close(0o000);
        speller.learn("graphite");
        assert!(rewrite(&words, b"over").is_err());
        close(0o600);
        assert_eq!(std::fs::read_to_string(&words).unwrap(), "cellix\n");
        speller.learn("graphite");
        let now = std::fs::read_to_string(&words).unwrap();
        assert_eq!(now, "cellix\ngraphite\n");
    }
}
