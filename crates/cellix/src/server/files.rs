//! One transfer in each direction per attached window. Closing the window
//! drops the partial upload. Only Commit publishes a name in the workspace. An upload's folder
//! is opened component by component without following a link, from the workspace's own folder,
//! so nothing lands outside it; its bytes wait in a private folder, not in the workspace.
use cellix_wire::files::{CHUNK, MAX_UPLOAD, Open, Reply, Request};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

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
    file: NamedTempFile,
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
                    self.upload = Some(Upload {
                        dir,
                        path: dest.to_path_buf(),
                        file: private_temp()?,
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
                publish(&up.dir, &up.name, up.file.path())?;
                self.published = Some(at);
                Ok(Reply::Uploaded {
                    id: up.id,
                    name: up.name,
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

/// Where an upload's bytes wait, a folder of the server's own and not the workspace's: no tool
/// watching the workspace sees them, and a crash leaves them to be swept, not in the person's
/// folder.
#[cfg(unix)]
fn private_temp() -> io::Result<NamedTempFile> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    // SAFETY: getuid has no preconditions.
    let uid = unsafe { libc::getuid() };
    let dir = std::env::temp_dir().join(format!("cellix-uploads-{uid}"));
    match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let meta = std::fs::symlink_metadata(&dir)?;
    if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
        return Err(io::Error::other("The server's upload folder isn't private"));
    }
    static SWEPT: std::sync::Once = std::sync::Once::new();
    SWEPT.call_once(|| sweep(&dir));
    tempfile::Builder::new().prefix("upload-").tempfile_in(&dir)
}

/// Ends the leftovers of uploads a server was killed in: files a day old or more.
#[cfg(unix)]
fn sweep(dir: &Path) {
    let day = std::time::Duration::from_secs(24 * 60 * 60);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age >= day);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Gives the temp file `name` in the folder, never over what's there: a hard link where the two
/// are on one filesystem, else a copy into a file created new.
#[cfg(unix)]
fn publish(dir: &std::fs::File, name: &str, from: &Path) -> io::Result<()> {
    use rustix::fs::{AtFlags, CWD, Mode, OFlags, linkat, openat, unlinkat};
    match linkat(CWD, from, dir, name, AtFlags::empty()) {
        Ok(()) => return Ok(()),
        Err(rustix::io::Errno::EXIST) => {
            return Err(io::Error::other(format!("{name} already exists there")));
        }
        Err(_) => {}
    }
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut out: std::fs::File = openat(dir, name, flags, Mode::from_raw_mode(0o644))
        .map_err(|e| {
            if e == rustix::io::Errno::EXIST {
                io::Error::other(format!("{name} already exists there"))
            } else {
                e.into()
            }
        })?
        .into();
    if let Err(e) = io::copy(&mut std::fs::File::open(from)?, &mut out) {
        let _ = unlinkat(dir, name, AtFlags::empty());
        return Err(e);
    }
    Ok(())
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
                // A link (refused when opened), a socket or pipe, a folder too deep.
                Err(_) => {
                    self.left_out += 1;
                    continue;
                }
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
}
