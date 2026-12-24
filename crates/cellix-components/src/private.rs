//! What a client keeps for the person is readable by them alone on a machine with other accounts,
//! whatever the umask: Cellix's own folders closed at start, and new files at 0600 (0.40.1). On
//! Windows a person's profile is theirs already, and these only make what's asked.

use std::fs::File;
use std::io;
use std::path::Path;

/// Closes `folder`, one of Cellix's own, to everyone else: only a real folder of this user's, and
/// only taking permissions away. A link the person made is left, and what it leads to. Another
/// account's folder or link is left too, and said to be one. Where nothing is, it's made closed,
/// if the folder it goes in is there and this user's: that one is never made or changed here, and
/// root, in another's home by `sudo`, makes nothing there they couldn't use.
pub fn close(folder: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        close_as(folder, user(), |at, mode| {
            std::fs::set_permissions(at, std::fs::Permissions::from_mode(mode))
        })
    }
    #[cfg(not(unix))]
    {
        let _ = folder;
        Ok(())
    }
}

/// `close`, for the user `me`, taking permissions away with `chmod`.
#[cfg(unix)]
pub fn close_as(
    folder: &Path,
    me: u32,
    chmod: impl Fn(&Path, u32) -> io::Result<()>,
) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    let meta = match std::fs::symlink_metadata(folder) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let within = folder.parent().and_then(|p| std::fs::metadata(p).ok());
            if !within.is_some_and(|within| within.is_dir() && within.uid() == me) {
                return Ok(());
            }
            match std::fs::DirBuilder::new().mode(0o700).create(folder) {
                Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
                // Made by another Cellix starting now, perhaps, so looked at all the same.
                _ => std::fs::symlink_metadata(folder)?,
            }
        }
        found => found?,
    };
    if meta.uid() != me {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "it's another account's",
        ));
    }
    let mode = meta.mode() & 0o7777;
    if meta.is_dir() && mode & 0o077 != 0 {
        chmod(folder, mode & !0o077)?;
    }
    Ok(())
}

#[cfg(unix)]
fn user() -> u32 {
    // SAFETY: geteuid only reads this process's user.
    unsafe { libc::geteuid() }
}

/// Makes `folder`, and what it's in that's missing, closed to everyone else, each its
/// surroundings' owner's (`give`).
pub fn make(folder: &Path) -> io::Result<()> {
    if folder.is_dir() || folder.as_os_str().is_empty() {
        return Ok(());
    }
    if let Some(parent) = folder.parent() {
        make(parent)?;
    }
    let mut made = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut made, 0o700);
    match made.create(folder) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && folder.is_dir() => Ok(()),
        Err(e) => Err(e),
        Ok(()) => give_folder(folder),
    }
}

/// Makes what root, in the person's home by `sudo`, just made in `within` that folder's owner's:
/// left root's, and closed, the person's own Cellix could never use it. Of the open file, never
/// by its name, which could be another's by now. For anyone but root it does nothing.
pub fn give(made: &File, within: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let within = std::fs::metadata(within)?;
        if let Some((uid, gid)) = owner_for(user(), (within.uid(), within.gid())) {
            std::os::unix::fs::fchown(made, Some(uid), Some(gid))?;
        }
    }
    #[cfg(not(unix))]
    let _ = (made, within);
    Ok(())
}

/// `give`, of a folder just made.
pub fn give_folder(folder: &Path) -> io::Result<()> {
    #[cfg(unix)]
    if user() == 0
        && let Some(within) = folder.parent()
    {
        use std::os::unix::fs::OpenOptionsExt;
        let made = File::options()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(folder)?;
        // Opened by its name, it could be another folder of root's moved there since: only an
        // empty one, as what was just made is, is given.
        if empty(&made)? {
            give(&made, within)?;
        }
    }
    #[cfg(not(unix))]
    let _ = folder;
    Ok(())
}

/// Whether the open folder `at` holds nothing.
#[cfg(unix)]
fn empty(at: &File) -> io::Result<bool> {
    use std::os::fd::IntoRawFd;
    let copy = at.try_clone()?.into_raw_fd();
    // SAFETY: the stream takes the descriptor copied for it, is read only here, and closed once;
    // each entry is looked at before the next is read.
    unsafe {
        let stream = libc::fdopendir(copy);
        if stream.is_null() {
            let failed = io::Error::last_os_error();
            libc::close(copy);
            return Err(failed);
        }
        let mut empty = true;
        loop {
            let entry = libc::readdir(stream);
            if entry.is_null() {
                break;
            }
            let name = std::ffi::CStr::from_ptr((*entry).d_name.as_ptr()).to_bytes();
            if name != b"." && name != b".." {
                empty = false;
                break;
            }
        }
        libc::closedir(stream);
        Ok(empty)
    }
}

/// Whose what `me` makes in a folder of `within`'s should be, where it isn't `me`'s.
#[cfg(unix)]
fn owner_for(me: u32, within: (u32, u32)) -> Option<(u32, u32)> {
    (me == 0 && within.0 != 0).then_some(within)
}

/// The plain file at `path`, emptied to be written, readable by this user alone, one there
/// already too: never through a link, nor waiting on a pipe.
pub fn file(path: &Path) -> io::Result<File> {
    let (file, closed) = open(path)?;
    closed?;
    file.set_len(0)?;
    Ok(file)
}

/// `file`, in Cellix's own folders, which are closed themselves: one whose permissions can't be
/// changed, as on a disk that keeps none, is written all the same.
pub fn own_file(path: &Path) -> io::Result<File> {
    let (file, _) = open(path)?;
    file.set_len(0)?;
    Ok(file)
}

/// Opens `path` with `options`, made if it isn't there. Only one made here is given to its
/// folder's owner (`give`): the making itself says which it is, as a look beforehand can't. Root,
/// in the person's home by `sudo`, gave away whatever was put there after the look, as a second
/// name of a file of root's own (claude-check on 0.40.1).
pub fn open_or_make(options: &mut std::fs::OpenOptions, path: &Path) -> io::Result<File> {
    open_or_make_with(options, path, |made| {
        match path.parent().filter(|p| !p.as_os_str().is_empty()) {
            Some(within) => give(made, within),
            None => Ok(()),
        }
    })
}

fn open_or_make_with(
    options: &mut std::fs::OpenOptions,
    path: &Path,
    give: impl Fn(&File) -> io::Result<()>,
) -> io::Result<File> {
    options.create(false);
    // Again only where it went between the two, as another Cellix's can.
    for _ in 0..8 {
        match options.create_new(true).open(path) {
            Ok(made) => {
                give(&made)?;
                return Ok(made);
            }
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            Err(_) => {}
        }
        match options.create_new(false).open(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            opened => return opened,
        }
    }
    Err(io::Error::other(format!(
        "{} comes and goes",
        path.display()
    )))
}

/// The file at `path`, not emptied yet, and whether it could be closed to everyone else.
fn open(path: &Path) -> io::Result<(File, io::Result<()>)> {
    let mut options = File::options();
    options.write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = open_or_make(&mut options, path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::other(format!("{} isn't a file", path.display())));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        // Another name of it could be anyone's file: never emptied, nor its permissions changed.
        if meta.nlink() != 1 {
            let path = path.display();
            return Err(io::Error::other(format!("{path} has another name too")));
        }
        if meta.mode() & 0o077 != 0 {
            let closed = file.set_permissions(std::fs::Permissions::from_mode(0o600));
            return Ok((file, closed));
        }
    }
    Ok((file, Ok(())))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn mode(path: &Path) -> u32 {
        let meta = std::fs::symlink_metadata(path).unwrap();
        meta.permissions().mode() & 0o777
    }

    fn open_to_all(path: &Path) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn only_cellixs_own_folder_is_closed_never_what_its_in_or_linked_to() {
        let dir = tempfile::tempdir().unwrap();
        open_to_all(dir.path());
        let own = dir.path().join("cellix");
        close(&own).unwrap();
        assert_eq!(mode(&own), 0o700, "made closed");
        open_to_all(&own);
        close(&own).unwrap();
        assert_eq!(mode(&own), 0o700, "closed");
        assert_eq!(mode(dir.path()), 0o755, "what it's in was changed");
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        open_to_all(&elsewhere);
        let link = dir.path().join("linked");
        std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
        close(&link).unwrap();
        assert_eq!(mode(&elsewhere), 0o755, "changed through a link");
        close(&dir.path().join("none/cellix")).unwrap();
        assert!(!dir.path().join("none").exists(), "a parent was made");
    }

    #[test]
    fn a_file_is_the_persons_alone_and_never_written_through_a_link() {
        // SAFETY: umask only sets this process's mask.
        unsafe { libc::umask(0o022) };
        let dir = tempfile::tempdir().unwrap();
        let new = dir.path().join("new");
        drop(file(&new).unwrap());
        assert_eq!(mode(&new), 0o600);
        let old = dir.path().join("old");
        std::fs::write(&old, "longer than before").unwrap();
        open_to_all(&old);
        io::Write::write_all(&mut file(&old).unwrap(), b"now").unwrap();
        assert_eq!(mode(&old), 0o600);
        assert_eq!(std::fs::read(&old).unwrap(), b"now");
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&old, &link).unwrap();
        assert!(file(&link).is_err());
        assert_eq!(std::fs::read(&old).unwrap(), b"now");
    }

    /// Nothing is made in a folder that isn't this user's, as root's would be in a person's home
    /// by `sudo`, and another account's folder is said to be one (claude-check on 0.40.1, A).
    #[test]
    fn nothing_is_made_in_anothers_folder_and_anothers_is_said() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("cellix");
        let another = user() + 1;
        let chmod = |_: &Path, _: u32| panic!("another's was changed");
        close_as(&own, another, chmod).unwrap();
        assert!(!own.exists(), "made in another's folder");
        std::fs::create_dir(&own).unwrap();
        open_to_all(&own);
        assert!(close_as(&own, another, chmod).is_err(), "passed as fine");
        // What root makes there is the folder's owner's; anyone else's stays theirs.
        assert_eq!(owner_for(0, (501, 20)), Some((501, 20)));
        assert_eq!(owner_for(0, (0, 0)), None);
        assert_eq!(owner_for(501, (502, 20)), None);
    }

    /// Only a file made here is given to its folder's owner, never one found there, and one with
    /// a second name is refused as it is (claude-check on 0.40.1).
    #[test]
    fn a_file_found_there_is_never_given_away_and_one_with_two_names_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log");
        let given = std::cell::Cell::new(0);
        let open = || {
            open_or_make_with(File::options().write(true), &path, |_| {
                given.set(given.get() + 1);
                Ok(())
            })
        };
        open().unwrap();
        assert_eq!(given.get(), 1, "one made here");
        open().unwrap();
        assert_eq!(given.get(), 1, "one found there was given away");
        let theirs = dir.path().join("theirs");
        std::fs::write(&theirs, "kept").unwrap();
        open_to_all(&theirs);
        std::fs::remove_file(&path).unwrap();
        std::fs::hard_link(&theirs, &path).unwrap();
        open().unwrap();
        assert_eq!(given.get(), 1, "another name of a file was given away");
        assert!(file(&path).is_err() && own_file(&path).is_err());
        assert_eq!(std::fs::read(&theirs).unwrap(), b"kept");
        assert_eq!(mode(&theirs), 0o755);
    }

    /// Only an empty folder is given, as one just made is: another moved to its name isn't.
    #[test]
    fn a_folder_with_something_in_it_isnt_taken_for_one_just_made() {
        let dir = tempfile::tempdir().unwrap();
        let made = dir.path().join("made");
        make(&made).unwrap();
        assert!(empty(&File::open(&made).unwrap()).unwrap());
        std::fs::write(made.join("theirs"), "kept").unwrap();
        assert!(!empty(&File::open(&made).unwrap()).unwrap());
    }
}
