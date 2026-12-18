//! One transfer in each direction per attached window. Closing the window
//! drops the partial upload. Only Commit publishes a name in the workspace.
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
    /// The folder it lands in.
    dir: PathBuf,
    file: NamedTempFile,
    name: String,
    size: u64,
    written: u64,
}

impl Files {
    /// What an upload published since, taken: where it is now.
    pub fn take_published(&mut self) -> Option<PathBuf> {
        self.published.take()
    }

    /// `dest` is the folder an upload that starts now lands in.
    pub fn request(&mut self, dest: &Path, request: Request) -> Option<Reply> {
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
            request => Some(self.push(dest, request).unwrap_or_else(|e| {
                self.upload = None;
                Reply::UploadFailed {
                    reason: e.to_string(),
                }
            })),
        }
    }

    fn push(&mut self, dest: &Path, request: Request) -> io::Result<Reply> {
        match request {
            Request::Upload { name, size } => {
                if !cellix_wire::files::valid_name(&name) || size > MAX_UPLOAD {
                    return Err(io::Error::other("Invalid name or file over 512 MiB"));
                }
                if dest.join(&name).try_exists()? {
                    return Err(io::Error::other(format!("{name} already exists there")));
                }
                self.upload = Some(Upload {
                    dir: dest.to_path_buf(),
                    file: NamedTempFile::new_in(dest)?,
                    name,
                    size,
                    written: 0,
                });
                Ok(Reply::Written { bytes: 0 })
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
                Ok(Reply::Written { bytes: up.written })
            }
            Request::Commit => {
                let up = self
                    .upload
                    .take()
                    .ok_or_else(|| io::Error::other("No upload"))?;
                if up.written != up.size {
                    return Err(io::Error::other("Incomplete upload"));
                }
                let at = up.dir.join(&up.name);
                up.file.persist_noclobber(&at).map_err(|e| e.error)?;
                self.published = Some(at);
                Ok(Reply::Uploaded { name: up.name })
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

/// Keep only the ancestors and the current file open. Every lookup is
/// relative to a held directory handle and refuses symbolic links.
#[derive(Default)]
struct Download {
    #[cfg(unix)]
    directories: Vec<(PathBuf, rustix::fs::Dir)>,
    reader: Option<(Box<dyn Read + Send>, u64)>,
    first: Option<Option<u64>>,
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
            let name = entry
                .file_name()
                .to_str()
                .map_err(|_| io::Error::other("Non-UTF-8 filename"))?;
            if matches!(name, "." | "..") {
                continue;
            }
            let file = Self::child(&dir.fd()?, name.as_ref())?;
            let path = parent.join(name);
            let size = self.enter(path.clone(), file)?;
            return Ok(Reply::Entry {
                id,
                path: path.display().to_string(),
                size,
            });
        }
        Ok(Reply::Done { id })
    }
}
