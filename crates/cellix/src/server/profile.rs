//! Private per-installation storage on the workspace machine. Only the
//! requesting Desktop receives replies. No profile contents pass through
//! the App, workspace snapshots, agent commands or diagnostics.
use cellix_wire::profile::{Key, MAX_CHUNK, MAX_STATE, Reply, Request};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use tempfile::NamedTempFile;

/// The wire is stop-and-wait. Bound memory even if a peer ignores the
/// acknowledgement. Do file I/O and wait for other workspaces off the UI.
#[derive(Default)]
pub(super) struct Storage {
    worker: Option<(SyncSender<Request>, Receiver<Reply>)>,
    pending: bool,
}

impl Storage {
    pub fn submit(&mut self, request: Request) -> bool {
        if self.pending {
            return false;
        }
        let (send, _) = self.worker.get_or_insert_with(|| {
            let (send, input) = mpsc::sync_channel(1);
            let (output, recv) = mpsc::sync_channel(1);
            let home = crate::settings::home().filter(|p| p.is_absolute());
            std::thread::spawn(move || {
                let mut store = Store::default();
                while let Ok(request) = input.recv() {
                    let result = home.as_deref().and_then(|h| store.handle(h, request).ok());
                    if output.send(result.unwrap_or(Reply::Failed)).is_err() {
                        break;
                    }
                }
            });
            (send, recv)
        });
        self.pending = send.try_send(request).is_ok();
        self.pending
    }

    pub fn poll(&mut self) -> Option<Reply> {
        if !self.pending {
            return None;
        }
        let reply = match self.worker.as_ref()?.1.try_recv() {
            Ok(reply) => reply,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Reply::Failed,
        };
        self.pending = false;
        Some(reply)
    }

    pub fn pending(&self) -> bool {
        self.pending
    }
}

#[derive(Default)]
struct Store {
    dir: Option<PathBuf>,
    download: Option<(PathBuf, NamedTempFile)>,
}

fn private_dir(home: &Path, desktop: Key) -> io::Result<PathBuf> {
    let name = format!("{:x}", Sha256::digest(desktop));
    let path = home.join(".local/share/cellix/browser").join(name);
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(&path)?;
    let meta = fs::symlink_metadata(&path)?;
    if !meta.is_dir() {
        return Err(io::Error::other("Invalid profile directory"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        // SAFETY: geteuid has no preconditions or side effects.
        if meta.uid() != unsafe { libc::geteuid() } {
            return Err(io::Error::other("Invalid profile owner"));
        }
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(path)
}

fn read_state(path: &Path) -> io::Result<Vec<u8>> {
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = match options.open(path) {
        Ok(f) if f.metadata()?.is_file() => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        _ => return Err(io::Error::other("Cannot open profile")),
    };
    let mut state = Vec::new();
    file.take(MAX_STATE as u64 + 1).read_to_end(&mut state)?;
    if state.len() > MAX_STATE {
        return Err(io::Error::other("Profile too large"));
    }
    Ok(state)
}

fn revision(data: &[u8]) -> Key {
    Sha256::digest(data).into()
}

impl Store {
    fn handle(&mut self, home: &Path, request: Request) -> io::Result<Reply> {
        if let Request::Load { desktop } = request {
            if self.dir.is_some() {
                return Ok(Reply::Failed);
            }
            let dir = private_dir(home, desktop)?;
            let state = read_state(&dir.join("state"))?;
            self.dir = Some(dir);
            return Ok(Reply::Loaded {
                revision: revision(&state),
                state,
            });
        }
        let Some(dir) = &self.dir else {
            return Ok(Reply::Failed);
        };
        let path = dir.join("state");
        match request {
            Request::Save { previous, state } if !state.is_empty() && state.len() <= MAX_STATE => {
                let _lock = lock(dir)?;
                if revision(&read_state(&path)?) != previous {
                    return Ok(Reply::Conflict);
                }
                let mut file = NamedTempFile::new_in(dir)?;
                file.write_all(&state)?;
                file.as_file().sync_all()?;
                file.persist(&path)?;
                Ok(Reply::Saved {
                    revision: revision(&state),
                })
            }
            Request::Clear => {
                let _lock = lock(dir)?;
                match fs::remove_file(path) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                    _ => {}
                }
                Ok(Reply::Cleared)
            }
            Request::Begin { name } if self.download.is_none() => {
                if name.is_empty()
                    || name.len() > 255
                    || name.starts_with('.')
                    || name.contains(['/', '\\', ':'])
                    || name.contains(char::is_control)
                {
                    return Ok(Reply::Failed);
                }
                let folder = home.join("Downloads");
                fs::create_dir_all(&folder)?;
                self.download = Some((folder.join(name), NamedTempFile::new_in(folder)?));
                Ok(Reply::Continue)
            }
            Request::Chunk(bytes) if !bytes.is_empty() && bytes.len() <= MAX_CHUNK => {
                let Some((_, file)) = &mut self.download else {
                    return Ok(Reply::Failed);
                };
                file.write_all(&bytes)?;
                Ok(Reply::Continue)
            }
            Request::Finish => {
                let Some((dest, file)) = self.download.take() else {
                    return Ok(Reply::Failed);
                };
                file.persist_noclobber(dest)?;
                Ok(Reply::Downloaded)
            }
            Request::Cancel => {
                self.download = None;
                Ok(Reply::Cancelled)
            }
            _ => Ok(Reply::Failed),
        }
    }
}

// Serialize the compare-and-replace across separate workspace servers.
// The lock contains no state. The snapshot is replaced atomically.
fn lock(dir: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.create(true).truncate(false).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(dir.join("lock"))?;
    file.lock()?;
    Ok(file)
}

#[test]
fn remote_downloads_stay_in_downloads_and_never_overwrite_an_existing_file() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let mut store = Store::default();
    let mut ask = |request| store.handle(home, request).unwrap_or(Reply::Failed);
    let start = || Request::Begin {
        name: "page.pdf".into(),
    };
    assert_eq!(ask(start()), Reply::Failed);
    assert!(matches!(
        ask(Request::Load { desktop: [1; 32] }),
        Reply::Loaded { .. }
    ));
    for name in ["../bad", "/tmp/bad", "a\\b", ".profile", "x\nx", ""] {
        assert_eq!(ask(Request::Begin { name: name.into() }), Reply::Failed);
    }
    let target = home.join("Downloads/page.pdf");
    assert_eq!(ask(start()), Reply::Continue);
    assert_eq!(ask(Request::Chunk(vec![1; MAX_CHUNK])), Reply::Continue);
    assert_eq!(ask(Request::Chunk(vec![9])), Reply::Continue);
    assert!(!target.exists());
    assert_eq!(ask(Request::Finish), Reply::Downloaded);
    assert_eq!(ask(start()), Reply::Continue);
    assert_eq!(ask(Request::Chunk(vec![2])), Reply::Continue);
    assert_eq!(ask(Request::Finish), Reply::Failed);
    let bytes = fs::read(target).unwrap();
    assert_eq!(bytes.len(), MAX_CHUNK + 1);
    assert_eq!(bytes[MAX_CHUNK], 9);
    assert_eq!(ask(start()), Reply::Continue);
    assert_eq!(ask(Request::Cancel), Reply::Cancelled);
    assert_eq!(fs::read_dir(home.join("Downloads")).unwrap().count(), 1);
}
