//! One transfer in each direction per attached window. Closing the window
//! drops the partial upload. Only Commit publishes a name in the workspace. An upload's folder
//! is opened component by component without following a link, from the workspace's own folder,
//! so nothing lands outside it. Its bytes wait in that folder, on its filesystem, with no name
//! at all where the system allows (Linux's O_TMPFILE) or else under a hidden one, and are
//! published whole by a link that can't overwrite: never copied into the real name, and no
//! copy to freeze the server over.
use cellix_wire::files::{CHUNK, MAX_UPLOAD, Open, Reply, Request};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(super) struct Files {
    upload: Option<Upload>,
    download: Option<Download>,
    id: u64,
    /// The path the last upload was published at, until it's taken.
    published: Option<PathBuf>,
}

struct Upload {
    /// The folder it lands in, held open: nothing is looked up by path again.
    #[cfg(unix)]
    dir: std::fs::File,
    /// Where it lands, for saying so.
    path: PathBuf,
    file: std::fs::File,
    /// The hidden name its bytes wait under, where they have one: removed when it's dropped.
    #[cfg(unix)]
    hidden: Option<String>,
    /// The window's number for it, said back in every reply.
    id: u64,
    name: String,
    size: u64,
    written: u64,
}

impl Files {
    /// What an upload published since, taken: where it is now.
    pub fn take_published(&mut self) -> Option<PathBuf> {
        self.published.take()
    }

    /// `dest` is the folder an upload that starts now lands in, which must be inside `root`.
    pub fn request(&mut self, root: &Path, dest: &Path, request: Request) -> Option<Reply> {
        match request {
            Request::Cancel { id } => {
                if id == self.id {
                    self.download = None;
                }
                None
            }
            Request::Next { id } => {
                if id != self.id {
                    return None;
                }
                let result = self.download.as_mut()?.next(id);
                if matches!(result, Err(_) | Ok(Reply::Done { .. })) {
                    self.download = None;
                }
                Some(result.unwrap_or_else(|e| Reply::Failed {
                    id,
                    reason: e.to_string(),
                }))
            }
            Request::CancelUpload => {
                self.upload = None;
                None
            }
            Request::Unknown => None,
            request => {
                let id = match &request {
                    Request::Upload { id, .. } => *id,
                    _ => self.upload.as_ref().map_or(0, |u| u.id),
                };
                Some(self.push(root, dest, request).unwrap_or_else(|e| {
                    self.upload = None;
                    Reply::UploadFailed {
                        id,
                        reason: e.to_string(),
                    }
                }))
            }
        }
    }

    fn push(&mut self, root: &Path, dest: &Path, request: Request) -> io::Result<Reply> {
        match request {
            Request::Upload { id, name, size } => {
                if !cellix_wire::files::valid_name(&name) || size > MAX_UPLOAD {
                    return Err(io::Error::other("Invalid name or file over 512 MiB"));
                }
                #[cfg(unix)]
                let dir = open_folder(root, dest)?;
                #[cfg(not(unix))]
                {
                    let _ = (root, dest);
                    return Err(io::Error::other("SSH workspace servers require Unix"));
                }
                #[cfg(unix)]
                {
                    if exists_in(&dir, &name)? {
                        return Err(io::Error::other(format!("{name} already exists there")));
                    }
                    sweep(&dir);
                    let (file, hidden) = temp_in(&dir, id)?;
                    self.upload = Some(Upload {
                        dir,
                        path: dest.to_path_buf(),
                        file,
                        hidden,
                        id,
                        name,
                        size,
                        written: 0,
                    });
                }
                Ok(Reply::Written {
                    id,
                    bytes: 0,
                    to: dest
                        .strip_prefix(root)
                        .ok()
                        .map(|p| p.display().to_string())
                        .filter(|p| !p.is_empty())
                        .unwrap_or_else(|| "the workspace".to_string()),
                })
            }
            Request::Write(bytes) if !bytes.is_empty() && bytes.len() <= CHUNK => {
                let up = self
                    .upload
                    .as_mut()
                    .ok_or_else(|| io::Error::other("No upload"))?;
                up.written += bytes.len() as u64;
                if up.written > up.size {
                    return Err(io::Error::other("Upload grew"));
                }
                up.file.write_all(&bytes)?;
                Ok(Reply::Written {
                    id: up.id,
                    bytes: up.written,
                    to: String::new(),
                })
            }
            Request::Commit => {
                let up = self
                    .upload
                    .take()
                    .ok_or_else(|| io::Error::other("No upload"))?;
                if up.written != up.size {
                    return Err(io::Error::other("Incomplete upload"));
                }
                let at = up.path.join(&up.name);
                #[cfg(unix)]
                publish(&up)?;
                self.published = Some(at);
                Ok(Reply::Uploaded {
                    id: up.id,
                    name: up.name.clone(),
                })
            }
            _ => Err(io::Error::other("Invalid upload packet")),
        }
    }

    pub fn offer(
        &mut self,
        root: &Path,
        action: Open,
        path: PathBuf,
        html: Option<Vec<u8>>,
    ) -> Reply {
        self.id += 1;
        let id = self.id;
        self.download = None;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if !cellix_wire::files::valid_name(name) {
            return Reply::Failed {
                id,
                reason: "Invalid file name".into(),
            };
        }
        let source = match html {
            Some(data) => Ok(Download::page(data)),
            None => Download::open(root, &path),
        };
        match source {
            Ok(download) => {
                self.download = Some(download);
                Reply::Offer {
                    id,
                    action,
                    name: name.to_owned(),
                }
            }
            Err(e) => Reply::Failed {
                id,
                reason: e.to_string(),
            },
        }
    }
}

/// The workspace's folder `dest` opened one component at a time from `root`, a link refused at
/// each: a folder chosen through a link can't take the upload out of the workspace.
#[cfg(unix)]
fn open_folder(root: &Path, dest: &Path) -> io::Result<std::fs::File> {
    use rustix::fs::{Mode, OFlags, openat};
    use std::path::Component;
    let outside = || io::Error::other("Choose a folder inside this workspace");
    let relative = dest.strip_prefix(root).map_err(|_| outside())?;
    let mut dir = std::fs::File::open(root)?;
    for part in relative.components() {
        let Component::Normal(name) = part else {
            return Err(outside());
        };
        let flags = OFlags::RDONLY
            | OFlags::DIRECTORY
            | OFlags::NOFOLLOW
            | OFlags::CLOEXEC
            | OFlags::NONBLOCK
            | OFlags::NOCTTY;
        dir = openat(&dir, name, flags, Mode::empty())
            .map_err(|_| outside())?
            .into();
    }
    Ok(dir)
}

/// Whether `name` is in the folder, as a link too (a link isn't followed).
#[cfg(unix)]
fn exists_in(dir: &std::fs::File, name: &str) -> io::Result<bool> {
    use rustix::fs::{AtFlags, statat};
    match statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(_) => Ok(true),
        Err(rustix::io::Errno::NOENT) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// Where an upload's bytes wait: in the folder they land in, so publishing is a link on one
/// filesystem and never a copy. With no name where the system has O_TMPFILE, else a hidden one
/// (`.cellix-upload-…`) that goes with the upload. Made in the mode an ordinary new file has.
#[cfg(unix)]
fn temp_in(dir: &std::fs::File, id: u64) -> io::Result<(std::fs::File, Option<String>)> {
    use rustix::fs::{Mode, OFlags, openat};
    let mode = Mode::from_raw_mode(0o666);
    #[cfg(target_os = "linux")]
    if let Ok(fd) = openat(
        dir,
        ".",
        OFlags::TMPFILE | OFlags::WRONLY | OFlags::CLOEXEC,
        mode,
    ) {
        return Ok((fd.into(), None));
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let name = format!(".cellix-upload-{}-{id}-{nanos}", std::process::id());
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    Ok((openat(dir, &name, flags, mode)?.into(), Some(name)))
}

/// Ends the hidden leftovers of uploads a server was killed in: ones a day old or more.
#[cfg(unix)]
fn sweep(dir: &std::fs::File) {
    use rustix::fs::{AtFlags, Dir, statat, unlinkat};
    let day = 24 * 60 * 60;
    let Ok(clone) = dir.try_clone() else {
        return;
    };
    let Ok(entries) = Dir::new(clone) else {
        return;
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().to_str() else {
            continue;
        };
        if !name.starts_with(".cellix-upload-") {
            continue;
        }
        if statat(dir, name, AtFlags::SYMLINK_NOFOLLOW).is_ok_and(|s| now - s.st_mtime >= day) {
            let _ = unlinkat(dir, name, AtFlags::empty());
        }
    }
}

/// Gives the upload its name in the folder, whole, by a link: it can't overwrite what's there
/// (EEXIST), and nothing is copied. Where the filesystem has no hard links, the hidden file is
/// renamed after a look, which is all there is to go on.
#[cfg(unix)]
fn publish(up: &Upload) -> io::Result<()> {
    use rustix::fs::{AtFlags, CWD, linkat, renameat, statat, unlinkat};
    use rustix::io::Errno;
    let taken = || io::Error::other(format!("{} already exists there", up.name));
    let linked = match &up.hidden {
        None => {
            use std::os::fd::AsRawFd;
            let proc = format!("/proc/self/fd/{}", up.file.as_raw_fd());
            linkat(
                CWD,
                proc.as_str(),
                &up.dir,
                &up.name,
                AtFlags::SYMLINK_FOLLOW,
            )
        }
        Some(hidden) => linkat(
            &up.dir,
            hidden.as_str(),
            &up.dir,
            &up.name,
            AtFlags::empty(),
        ),
    };
    match linked {
        Ok(()) => {}
        Err(Errno::EXIST) => return Err(taken()),
        Err(e) => {
            // No links here: a hidden file can still be renamed into place.
            let Some(hidden) = &up.hidden else {
                return Err(e.into());
            };
            if statat(&up.dir, up.name.as_str(), AtFlags::SYMLINK_NOFOLLOW).is_ok() {
                return Err(taken());
            }
            renameat(&up.dir, hidden.as_str(), &up.dir, up.name.as_str())?;
            return Ok(());
        }
    }
    if let Some(hidden) = &up.hidden {
        let _ = unlinkat(&up.dir, hidden.as_str(), AtFlags::empty());
    }
    Ok(())
}

#[cfg(unix)]
impl Drop for Upload {
    fn drop(&mut self) {
        if let Some(hidden) = &self.hidden {
            let _ = rustix::fs::unlinkat(&self.dir, hidden.as_str(), rustix::fs::AtFlags::empty());
        }
    }
}

/// Keep only the ancestors and the current file open. Every lookup is
/// relative to a held directory handle and refuses symbolic links.
#[derive(Default)]
struct Download {
    #[cfg(unix)]
    directories: Vec<(PathBuf, rustix::fs::Dir)>,
    reader: Option<(Box<dyn Read + Send>, u64)>,
    first: Option<Option<u64>>,
    /// Entries of a folder that can't be offered: links, sockets, names another system can't
    /// keep. They're left out and counted, not a reason to fail the folder.
    left_out: u32,
}

impl Download {
    fn page(data: Vec<u8>) -> Self {
        let size = data.len() as u64;
        Self {
            first: Some(Some(size)),
            reader: Some((Box::new(io::Cursor::new(data)), size)),
            ..Default::default()
        }
    }

    #[cfg(unix)]
    fn child(parent: &impl std::os::fd::AsFd, name: &std::ffi::OsStr) -> io::Result<std::fs::File> {
        use rustix::fs::{Mode, OFlags, openat};
        let flags =
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::NOCTTY;
        Ok(openat(parent, name, flags, Mode::empty())?.into())
    }

    #[cfg(unix)]
    fn open(root: &Path, path: &Path) -> io::Result<Self> {
        use std::path::Component;
        let outside = || io::Error::other("Choose a file inside this workspace");
        let relative = path.strip_prefix(root).map_err(|_| outside())?;
        let mut file = std::fs::File::open(root)?;
        for part in relative.components() {
            let Component::Normal(name) = part else {
                return Err(outside());
            };
            file = Self::child(&file, name)?;
        }
        let mut download = Self::default();
        download.first = Some(download.enter(PathBuf::new(), file)?);
        Ok(download)
    }

    #[cfg(not(unix))]
    fn open(_: &Path, _: &Path) -> io::Result<Self> {
        Err(io::Error::other("SSH workspace servers require Unix"))
    }

    #[cfg(unix)]
    fn enter(&mut self, path: PathBuf, file: std::fs::File) -> io::Result<Option<u64>> {
        let meta = file.metadata()?;
        if meta.is_file() {
            self.reader = Some((Box::new(file), meta.len()));
            Ok(Some(meta.len()))
        } else if meta.is_dir() && self.directories.len() < 128 {
            self.directories.push((path, rustix::fs::Dir::new(file)?));
            Ok(None)
        } else {
            Err(io::Error::other("Unsupported file or folder too deep"))
        }
    }

    fn next(&mut self, id: u64) -> io::Result<Reply> {
        if let Some(size) = self.first.take() {
            return Ok(Reply::Entry {
                id,
                path: String::new(),
                size,
            });
        }
        if let Some((reader, left)) = &mut self.reader
            && *left > 0
        {
            let mut bytes = vec![0; (*left).min(CHUNK as u64) as usize];
            reader.read_exact(&mut bytes)?;
            *left -= bytes.len() as u64;
            return Ok(Reply::Data { id, bytes });
        }
        self.reader = None;
        #[cfg(unix)]
        while let Some((parent, dir)) = self.directories.last_mut() {
            let Some(entry) = dir.read() else {
                self.directories.pop();
                continue;
            };
            let entry = entry?;
            let Ok(name) = entry.file_name().to_str() else {
                self.left_out += 1;
                continue;
            };
            if matches!(name, "." | "..") {
                continue;
            }
            if !cellix_wire::files::valid_name(name) {
                self.left_out += 1;
                continue;
            }
            let opened = Self::child(&dir.fd()?, name.as_ref());
            let path = parent.join(name);
            let entered = opened.and_then(|file| self.enter(path.clone(), file));
            let size = match entered {
                Ok(size) => size,
                // A link (refused when opened), a socket or pipe, a folder too deep: left
                // out. What the server isn't allowed to read, or a disk fault, is not that, and
                // stops the copy saying why.
                Err(e) if left_out_reason(&e) => {
                    self.left_out += 1;
                    continue;
                }
                Err(e) => return Err(e),
            };
            return Ok(Reply::Entry {
                id,
                path: path.display().to_string(),
                size,
            });
        }
        Ok(Reply::Done {
            id,
            left_out: self.left_out,
        })
    }
}

/// Whether an error opening an entry means it isn't something a copy takes (a link, a socket,
/// a pipe, our own "too deep" or "not a file"), rather than a fault the person should hear of.
#[cfg(unix)]
fn left_out_reason(e: &io::Error) -> bool {
    use rustix::io::Errno;
    match e.raw_os_error() {
        None => true,
        Some(code) => {
            let code = Errno::from_raw_os_error(code);
            // A link; a socket or device (macOS says "not supported", Linux "no such device or
            // address"); something that isn't a folder where one was named.
            [
                Errno::LOOP,
                Errno::NXIO,
                Errno::NODEV,
                Errno::OPNOTSUPP,
                Errno::NOTDIR,
            ]
            .contains(&code)
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn upload(files: &mut Files, root: &Path, dest: &Path, name: &str, bytes: &[u8]) -> Reply {
        let size = bytes.len() as u64;
        let first = files
            .request(
                root,
                dest,
                Request::Upload {
                    id: 1,
                    name: name.into(),
                    size,
                },
            )
            .unwrap();
        if matches!(first, Reply::UploadFailed { .. }) {
            return first;
        }
        files.request(root, dest, Request::Write(bytes.to_vec()));
        files.request(root, dest, Request::Commit).unwrap()
    }

    /// An upload into a folder that is a link out of the workspace is refused, however the
    /// folder was chosen: nothing is written outside it, and nothing is left in it.
    #[test]
    fn an_upload_into_a_linked_folder_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), root.path().join("home")).unwrap();
        std::fs::create_dir(root.path().join("real")).unwrap();
        std::os::unix::fs::symlink(root.path().join("real"), root.path().join("alias")).unwrap();
        let root_path = dunce::canonicalize(root.path()).unwrap();
        let mut files = Files::default();
        let reply = upload(
            &mut files,
            &root_path,
            &root_path.join("home"),
            "x.bin",
            b"abc",
        );
        assert!(matches!(reply, Reply::UploadFailed { .. }), "{reply:?}");
        assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
        // Even a link that stays inside the workspace is refused: no link is followed.
        let reply = upload(
            &mut files,
            &root_path,
            &root_path.join("alias"),
            "y.bin",
            b"abc",
        );
        assert!(matches!(reply, Reply::UploadFailed { .. }), "{reply:?}");
        // A plain folder works, and the temp file was never in the workspace.
        let reply = upload(
            &mut files,
            &root_path,
            &root_path.join("real"),
            "z.bin",
            b"abc",
        );
        assert!(matches!(reply, Reply::Uploaded { .. }), "{reply:?}");
        assert_eq!(std::fs::read(root_path.join("real/z.bin")).unwrap(), b"abc");
    }

    /// A folder with a link, a socket and a name another system can't keep comes with the rest
    /// and says what it left out, instead of failing whole.
    #[test]
    fn a_folder_with_a_link_a_socket_and_an_odd_name_comes_without_them() {
        let root = tempfile::tempdir().unwrap();
        let root_path = dunce::canonicalize(root.path()).unwrap();
        let folder = root_path.join("pkg");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("ok.txt"), "ok").unwrap();
        std::fs::write(folder.join("12:30 notes.md"), "x").unwrap();
        std::os::unix::fs::symlink("/etc/hosts", folder.join("link")).unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(folder.join("run.sock")).unwrap();
        let mut files = Files::default();
        let Reply::Offer { id, .. } = files.offer(&root_path, Open::Download, folder, None) else {
            panic!("no offer")
        };
        let mut paths = Vec::new();
        let left_out = loop {
            match files
                .request(&root_path, &root_path, Request::Next { id })
                .unwrap()
            {
                Reply::Entry { path, .. } => paths.push(path),
                Reply::Data { .. } => {}
                Reply::Done { left_out, .. } => break left_out,
                other => panic!("{other:?}"),
            }
        };
        paths.sort();
        assert_eq!(paths, ["", "ok.txt"]);
        assert_eq!(left_out, 3);
    }

    /// A file the server may not read is not "left out" with the links and sockets: the copy
    /// stops and says why, so the person isn't told a lie about what was skipped.
    #[test]
    fn a_file_the_server_cannot_read_stops_the_copy_with_its_reason() {
        use std::os::unix::fs::PermissionsExt;
        if rustix::process::geteuid().is_root() {
            return; // root reads anything
        }
        let root = tempfile::tempdir().unwrap();
        let root_path = dunce::canonicalize(root.path()).unwrap();
        let folder = root_path.join("pkg");
        std::fs::create_dir(&folder).unwrap();
        let secret = folder.join("secret.txt");
        std::fs::write(&secret, "x").unwrap();
        std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o000)).unwrap();
        let mut files = Files::default();
        let Reply::Offer { id, .. } = files.offer(&root_path, Open::Download, folder, None) else {
            panic!("no offer")
        };
        let reason = loop {
            match files.request(&root_path, &root_path, Request::Next { id }) {
                Some(Reply::Entry { .. } | Reply::Data { .. }) => {}
                Some(Reply::Failed { reason, .. }) => break reason,
                other => panic!("{other:?}"),
            }
        };
        assert!(reason.contains("Permission denied"), "{reason}");
    }

    /// The upload waits in the folder it lands in, on that filesystem, and never under its real
    /// name: with no name at all where the system allows (Linux's O_TMPFILE), else a hidden one
    /// that Cancel and Commit remove. It is published whole by a link that can't overwrite, in
    /// the mode an ordinary new file has, and a name taken meanwhile is not overwritten.
    #[test]
    fn an_upload_waits_in_its_own_folder_and_is_published_whole_and_never_over_a_name() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let root_path = dunce::canonicalize(root.path()).unwrap();
        let mut files = Files::default();
        let names = |dir: &Path| -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(dir)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        };
        let begin = |files: &mut Files, name: &str| {
            files.request(
                &root_path,
                &root_path,
                Request::Upload {
                    id: 1,
                    name: name.into(),
                    size: 3,
                },
            )
        };
        // Waiting: only a hidden temp (or nothing) is in the folder, never the real name.
        begin(&mut files, "a.bin");
        files.request(&root_path, &root_path, Request::Write(b"abc".to_vec()));
        let waiting = names(&root_path);
        assert!(!waiting.contains(&"a.bin".to_string()), "{waiting:?}");
        assert!(
            waiting.iter().all(|n| n.starts_with(".cellix-upload-")),
            "{waiting:?}"
        );
        // Cancelled: nothing is left.
        files.request(&root_path, &root_path, Request::CancelUpload);
        assert!(names(&root_path).is_empty(), "{:?}", names(&root_path));
        // Committed: the file, whole, in an ordinary file's mode, and no temp left.
        begin(&mut files, "b.bin");
        files.request(&root_path, &root_path, Request::Write(b"abc".to_vec()));
        let done = files
            .request(&root_path, &root_path, Request::Commit)
            .unwrap();
        assert!(matches!(done, Reply::Uploaded { .. }), "{done:?}");
        assert_eq!(names(&root_path), ["b.bin"]);
        let mode = std::fs::metadata(root_path.join("b.bin"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(
            mode & 0o044,
            0o044,
            "readable by others as any new file: {mode:o}"
        );
        // A name taken while it waited is not overwritten, and the temp goes.
        begin(&mut files, "c.bin");
        files.request(&root_path, &root_path, Request::Write(b"abc".to_vec()));
        std::fs::write(root_path.join("c.bin"), "theirs").unwrap();
        let refused = files
            .request(&root_path, &root_path, Request::Commit)
            .unwrap();
        assert!(matches!(refused, Reply::UploadFailed { .. }), "{refused:?}");
        assert_eq!(std::fs::read(root_path.join("c.bin")).unwrap(), b"theirs");
        assert_eq!(names(&root_path), ["b.bin", "c.bin"]);
    }
}
