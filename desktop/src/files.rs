//! Files the workspace's server hands this window to open on its own computer (#106): a file
//! on an SSH machine is copied down, a chunk at a time and only what the window asked for, to
//! a cache Cellix cleans; then revealed, opened with its app, or kept in Downloads. The server
//! can only offer; every name and path it sends is checked here before it touches the disk.

use cellix_wire::files::{CHUNK, MAX_UPLOAD, Open, Reply, Request, valid_name};
use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How long a copied file stays in the cache: what was opened has been read by then.
const KEEP: Duration = Duration::from_secs(24 * 60 * 60);

/// The most a copy brings down: a folder of `node_modules` or a build never fills the disk.
pub const MAX_PULL: u64 = 2 * 1024 * 1024 * 1024;

/// What a reply leads to.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Something for the person to read before what follows: what was left out of a folder.
    Note(String),
    /// Ask the server for the next piece.
    Send(Request),
    /// Bytes copied so far of the item named.
    Progress { name: String, bytes: u64 },
    /// The whole item is here, at `path`, to do `action` with.
    Ready { action: Open, path: PathBuf },
    /// It didn't come.
    Failed(String),
}

struct Pull {
    id: u64,
    action: Open,
    name: String,
    /// The folder this pull's copy is in, under the cache.
    home: PathBuf,
    /// Where the item itself is: `home/name`.
    item: PathBuf,
    current: Option<(File, u64)>,
    bytes: u64,
    /// What the server has said it will send, entry by entry: the size of a single file, the
    /// sum so far of a folder's.
    declared: u64,
    /// Whether the item is one file, whose size is then the whole.
    single: bool,
}

/// The copy in progress, if any, and where copies go.
pub struct Pulls {
    cache: PathBuf,
    active: Option<Pull>,
}

impl Pulls {
    /// Copies go under `cache`; what's older than a day there is removed now.
    pub fn new(cache: PathBuf) -> Self {
        clean(&cache, KEEP);
        Self {
            cache,
            active: None,
        }
    }

    /// The name of what's being copied, while it is.
    #[cfg(test)]
    pub fn busy(&self) -> Option<&str> {
        self.active.as_ref().map(|p| p.name.as_str())
    }

    /// What's being copied, how much is here, and how much there will be where that's known.
    pub fn progress(&self) -> Option<(&str, u64, Option<u64>)> {
        let pull = self.active.as_ref()?;
        Some((
            pull.name.as_str(),
            pull.bytes,
            pull.single.then_some(pull.declared),
        ))
    }

    /// The person cancelled: what's copied so far is removed, and the server told to stop.
    pub fn cancel(&mut self) -> Option<Request> {
        let pull = self.active.take()?;
        let _ = fs::remove_dir_all(&pull.home);
        Some(Request::Cancel { id: pull.id })
    }

    /// What a reply from the server does.
    pub fn reply(&mut self, reply: Reply) -> Vec<Step> {
        match reply {
            Reply::Offer { id, action, name } => self.offer(id, action, name),
            Reply::Entry { id, path, size } => self.entry(id, &path, size),
            Reply::Data { id, bytes } => self.data(id, &bytes),
            Reply::Done { id, left_out } => self.done(id, left_out),
            Reply::Failed { id, reason } => self.failed(id, reason),
            // An upload's replies and what opens a URL or a local path aren't this copy's.
            _ => Vec::new(),
        }
    }

    fn offer(&mut self, id: u64, action: Open, name: String) -> Vec<Step> {
        // One copy at a time: a new offer replaces the one before, which the server dropped.
        if let Some(old) = self.active.take() {
            let _ = fs::remove_dir_all(old.home);
        }
        if !valid_name(&name) {
            return vec![Step::Failed(
                "The server offered a file with an unsafe name".into(),
            )];
        }
        let home = self.cache.join(format!("{}-{id}", unique()));
        // Closed itself: on a first run nothing around it was there to be closed at start.
        if let Err(e) = cellix_components::private::make(&home) {
            return vec![Step::Failed(format!("Can't copy {name} here: {e}"))];
        }
        let item = home.join(&name);
        self.active = Some(Pull {
            id,
            action,
            name,
            home,
            item,
            current: None,
            bytes: 0,
            declared: 0,
            single: false,
        });
        vec![Step::Send(Request::Next { id })]
    }

    fn entry(&mut self, id: u64, path: &str, size: Option<u64>) -> Vec<Step> {
        let Some(pull) = self.active.as_mut().filter(|p| p.id == id) else {
            return Vec::new();
        };
        if pull.current.as_ref().is_some_and(|(_, left)| *left > 0) {
            return self.fail("The server started a file before the last was whole");
        }
        let target = match inside(&pull.item, path) {
            Some(target) => target,
            None => return self.fail("The server named a path outside what it offered"),
        };
        pull.declared = pull.declared.saturating_add(size.unwrap_or(0));
        pull.single = path.is_empty() && size.is_some();
        if pull.declared > MAX_PULL {
            let why = format!(
                "{} is over the {} a copy to this computer takes",
                pull.name,
                size_words(MAX_PULL)
            );
            return self.fail(&why);
        }
        let made = match size {
            None => fs::create_dir_all(&target).map(|()| None),
            Some(size) => target
                .parent()
                .map_or(Ok(()), fs::create_dir_all)
                .and_then(|()| File::create_new(&target))
                .map(|file| Some((file, size))),
        };
        let pull = self.active.as_mut().expect("still active");
        match made {
            Ok(current) => {
                pull.current = current.filter(|(_, size)| *size > 0);
                vec![Step::Send(Request::Next { id })]
            }
            Err(e) => {
                let why = format!("Can't copy {}: {e}", pull.name);
                self.fail(&why)
            }
        }
    }

    fn data(&mut self, id: u64, bytes: &[u8]) -> Vec<Step> {
        let Some(pull) = self.active.as_mut().filter(|p| p.id == id) else {
            return Vec::new();
        };
        let Some((file, left)) = pull.current.as_mut() else {
            return self.fail("The server sent bytes for no file");
        };
        if bytes.len() as u64 > *left {
            return self.fail("The server sent more than the file's size");
        }
        if let Err(e) = file.write_all(bytes) {
            let why = format!("Can't copy {}: {e}", pull.name);
            return self.fail(&why);
        }
        *left -= bytes.len() as u64;
        pull.bytes += bytes.len() as u64;
        if *left == 0 {
            pull.current = None;
        }
        vec![
            Step::Progress {
                name: pull.name.clone(),
                bytes: pull.bytes,
            },
            Step::Send(Request::Next { id }),
        ]
    }

    fn done(&mut self, id: u64, left_out: u32) -> Vec<Step> {
        if self.active.as_ref().is_none_or(|p| p.id != id) {
            return Vec::new();
        }
        let pull = self.active.take().expect("checked");
        if pull.current.is_some() {
            let _ = fs::remove_dir_all(&pull.home);
            return vec![Step::Failed(format!("{} didn't come whole", pull.name))];
        }
        protect(&pull.item, pull.action != Open::Download);
        let mut steps = Vec::new();
        if left_out > 0 {
            steps.push(Step::Note(format!(
                "{} left out of {}: links, sockets and names this computer can't keep",
                if left_out == 1 {
                    "1 item".to_string()
                } else {
                    format!("{left_out} items")
                },
                pull.name
            )));
        }
        steps.push(Step::Ready {
            action: pull.action,
            path: pull.item,
        });
        steps
    }

    fn failed(&mut self, id: u64, reason: String) -> Vec<Step> {
        if let Some(pull) = self.active.take_if(|p| p.id == id) {
            let _ = fs::remove_dir_all(&pull.home);
        }
        vec![Step::Failed(reason)]
    }

    /// Ends the copy in progress, with what was wrong, and tells the server to stop.
    fn fail(&mut self, why: &str) -> Vec<Step> {
        let mut steps = Vec::new();
        if let Some(request) = self.cancel() {
            steps.push(Step::Send(request));
        }
        steps.push(Step::Failed(why.to_string()));
        steps
    }
}

/// What an upload leads to.
#[derive(Debug, PartialEq, Eq)]
pub enum UpStep {
    /// Tell the server.
    Send(Request),
    /// Something for the person to read: a refusal, a failure, or that it's done.
    Said(String),
}

struct Up {
    file: File,
    /// The number the server's replies to this upload carry.
    id: u64,
    name: String,
    size: u64,
    /// The folder the server says it lands in, once it has said.
    to: String,
}

/// Files being copied up to the workspace, one at a time, a chunk for each acknowledgement.
#[derive(Default)]
pub struct Uploads {
    queue: VecDeque<PathBuf>,
    active: Option<Up>,
    /// The last number given an upload: each gets its own, so a late reply to a cancelled one
    /// is no reply to the next.
    last_id: u64,
    /// How many have gone up since the queue was last empty, for the closing word.
    done: usize,
}

impl Uploads {
    /// A picture of an upload part way, for a scene: nothing goes anywhere.
    #[cfg(feature = "visual")]
    pub fn picture(name: &str, size: u64) -> Self {
        let file = File::open(std::env::current_exe().expect("this program")).expect("itself");
        Self {
            active: Some(Up {
                file,
                id: 1,
                name: name.into(),
                size,
                to: "docs".into(),
            }),
            ..Self::default()
        }
    }

    /// Whether anything is going up or waiting to.
    pub fn busy(&self) -> bool {
        self.active.is_some() || !self.queue.is_empty()
    }

    /// The file going up, and how many of its bytes the server has: for a progress line.
    pub fn progress(&self, written: u64) -> Option<(&str, u64, u64)> {
        let up = self.active.as_ref()?;
        Some((up.name.as_str(), written.min(up.size), up.size))
    }

    /// Whether `id` is the upload going up: a reply for another is nothing to it.
    pub fn is_going(&self, id: u64) -> bool {
        self.active.as_ref().is_some_and(|up| up.id == id)
    }

    /// Where the file going up lands, once the server has said.
    pub fn going_to(&self) -> Option<&str> {
        self.active
            .as_ref()
            .map(|up| up.to.as_str())
            .filter(|to| !to.is_empty())
    }

    /// Takes files to upload. A file over the limit, or one that isn't a regular file, is
    /// refused with why; the rest wait their turn.
    pub fn add(&mut self, paths: Vec<PathBuf>) -> Vec<UpStep> {
        let mut steps = Vec::new();
        for path in paths {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            match path.metadata() {
                Ok(meta) if meta.is_file() && !valid_name(&name) => steps.push(UpStep::Said(
                    format!("{name} has a name the workspace can't keep"),
                )),
                Ok(meta) if meta.is_file() && meta.len() > MAX_UPLOAD => {
                    steps.push(UpStep::Said(format!(
                        "{name} is {}; the most a drop uploads is {}",
                        size_words(meta.len()),
                        size_words(MAX_UPLOAD)
                    )));
                }
                Ok(meta) if meta.is_file() => self.queue.push_back(path),
                Ok(_) => steps.push(UpStep::Said(format!(
                    "{name} isn't a file; drop files, not folders"
                ))),
                Err(e) => steps.push(UpStep::Said(format!("Couldn't read {name} · {e}"))),
            }
        }
        if self.active.is_none() {
            steps.extend(self.start_next());
        }
        steps
    }

    /// The person cancelled: the server drops what it has, and what waited is forgotten.
    pub fn cancel(&mut self) -> Vec<UpStep> {
        self.queue.clear();
        self.done = 0;
        match self.active.take() {
            Some(up) => vec![
                UpStep::Send(Request::CancelUpload),
                UpStep::Said(format!("Cancelled uploading {}", up.name)),
            ],
            None => Vec::new(),
        }
    }

    /// What the server's reply to the upload leads to; replies of other kinds lead nowhere.
    pub fn reply(&mut self, reply: &Reply) -> Vec<UpStep> {
        // A reply to an upload that's no longer the one going up is nothing to this one.
        let theirs = match reply {
            Reply::Written { id, .. }
            | Reply::Uploaded { id, .. }
            | Reply::UploadFailed { id, .. } => Some(*id),
            _ => None,
        };
        if theirs.is_some_and(|id| self.active.as_ref().is_none_or(|up| up.id != id)) {
            return Vec::new();
        }
        match reply {
            Reply::Written { bytes, to, .. } => {
                if let Some(up) = self.active.as_mut().filter(|_| !to.is_empty()) {
                    up.to = to.clone();
                }
                self.written(*bytes)
            }
            Reply::Uploaded { .. } => {
                self.active = None;
                self.done += 1;
                let mut steps = self.start_next();
                if !self.busy() {
                    let n = std::mem::take(&mut self.done);
                    steps.push(UpStep::Said(if n == 1 {
                        "Uploaded 1 file".to_string()
                    } else {
                        format!("Uploaded {n} files")
                    }));
                }
                steps
            }
            Reply::UploadFailed { reason, .. } => {
                let name = self.active.take().map(|u| u.name).unwrap_or_default();
                self.queue.clear();
                self.done = 0;
                vec![UpStep::Said(format!("Couldn't upload {name} · {reason}"))]
            }
            _ => Vec::new(),
        }
    }

    /// Starts the next file that can be read; one that can't is said, and the next tried.
    fn start_next(&mut self) -> Vec<UpStep> {
        let mut steps = Vec::new();
        while let Some(path) = self.queue.pop_front() {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            match File::open(&path).and_then(|file| Ok((file.metadata()?.len(), file))) {
                Ok((size, file)) => {
                    self.last_id += 1;
                    let id = self.last_id;
                    steps.push(UpStep::Send(Request::Upload {
                        id,
                        name: name.clone(),
                        size,
                    }));
                    self.active = Some(Up {
                        file,
                        id,
                        name,
                        size,
                        to: String::new(),
                    });
                    break;
                }
                Err(e) => steps.push(UpStep::Said(format!("Couldn't read {name} · {e}"))),
            }
        }
        steps
    }

    /// The server holds `bytes` of the active file: the next chunk goes, or the end.
    fn written(&mut self, bytes: u64) -> Vec<UpStep> {
        let Some(up) = self.active.as_mut() else {
            return Vec::new();
        };
        if bytes >= up.size {
            return vec![UpStep::Send(Request::Commit)];
        }
        let mut chunk = vec![0; (up.size - bytes).min(CHUNK as u64) as usize];
        if let Err(e) = up.file.read_exact(&mut chunk) {
            let name = self.active.take().map(|u| u.name).unwrap_or_default();
            self.queue.clear();
            self.done = 0;
            return vec![
                UpStep::Send(Request::CancelUpload),
                UpStep::Said(format!("{name} changed while it went up · {e}")),
            ];
        }
        vec![UpStep::Send(Request::Write(chunk))]
    }
}

/// A size as a person reads it.
fn size_words(bytes: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    let mib = bytes as f64 / MIB;
    if mib >= 1024.0 {
        format!("{:.1} GiB", mib / 1024.0)
    } else {
        format!("{mib:.0} MiB")
    }
}

/// Bytes as a count in MiB (GiB from 1 GiB), where the whole isn't known.
pub fn bytes_words(bytes: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.1} GiB", bytes as f64 / (MIB * 1024.0))
    } else {
        format!("{:.1} MiB", bytes as f64 / MIB)
    }
}

/// How far an upload is, as the banner says it: `12.4 of 30.0 MiB`, in the unit of the whole.
pub fn of(sent: u64, total: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    let (unit, scale) = if total >= 1024 * 1024 * 1024 {
        ("GiB", MIB * 1024.0)
    } else {
        ("MiB", MIB)
    };
    format!(
        "{:.1} of {:.1} {unit}",
        sent as f64 / scale,
        total as f64 / scale
    )
}

/// `item` or what's under it at `path` (empty for the item itself), where `path` is only
/// ordinary names under it, so nothing a server names lands outside the copy.
fn inside(item: &Path, path: &str) -> Option<PathBuf> {
    let mut target = item.to_path_buf();
    if path.is_empty() {
        return Some(target);
    }
    for part in path.split('/') {
        if !valid_name(part) {
            return None;
        }
        target.push(part);
    }
    Some(target)
}

/// A name no other copy has: the time and the process, so two windows don't meet.
fn unique() -> String {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("{now:x}{:x}", std::process::id())
}

/// Removes what's in `cache` that hasn't changed for `older`.
fn clean(cache: &Path, older: Duration) {
    let Ok(entries) = fs::read_dir(cache) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|at| at.elapsed().ok())
            .is_some_and(|age| age > older);
        if old {
            let path = entry.path();
            let _ = if path.is_dir() {
                fs::remove_dir_all(path)
            } else {
                fs::remove_file(path)
            };
        }
    }
}

/// Where a download goes: `name` in `folder`, or `name (1)` and on, never over a file there.
/// Moves `item` there and says where it landed.
pub fn keep(item: &Path, folder: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let name = item
        .file_name()
        .ok_or_else(|| io::Error::other("nothing to keep"))?
        .to_string_lossy()
        .into_owned();
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem.to_string(), format!(".{ext}")),
        _ => (name.clone(), String::new()),
    };
    for n in 0.. {
        let candidate = if n == 0 {
            folder.join(&name)
        } else {
            folder.join(format!("{stem} ({n}){ext}"))
        };
        let landed = if item.is_dir() {
            // Claiming the name first, so a folder that appears meanwhile isn't merged into.
            fs::create_dir(&candidate).and_then(|()| move_into(item, &candidate))
        } else {
            // A hard link fails where the name is taken; the cache's copy goes after.
            fs::hard_link(item, &candidate)
                .or_else(|e| {
                    if e.kind() == io::ErrorKind::AlreadyExists {
                        Err(e)
                    } else {
                        copy_new(item, &candidate)
                    }
                })
                .and_then(|()| fs::remove_file(item))
        };
        match landed {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    unreachable!("a free name is always found")
}

/// A copy of `from` at `to` that fails where `to` exists.
fn copy_new(from: &Path, to: &Path) -> io::Result<()> {
    let mut source = File::open(from)?;
    let mut target = File::create_new(to)?;
    io::copy(&mut source, &mut target).map(|_| ())
}

/// What's in `from` moved into the folder `to`, which is new.
fn move_into(from: &Path, to: &Path) -> io::Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            fs::create_dir(&target)?;
            move_into(&entry.path(), &target)?;
        } else {
            fs::rename(entry.path(), &target)?;
        }
    }
    fs::remove_dir_all(from)
}

/// Where copies are kept, and where a download goes: this computer's own.
pub fn cache() -> PathBuf {
    directories::ProjectDirs::from("dev", "Cellix", "Cellix Desktop")
        .map_or_else(one_homeless, |dirs| dirs.cache_dir().join("opened"))
}

/// The one folder this process keeps copies in with no home: each view made its own.
fn one_homeless() -> PathBuf {
    static MADE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    MADE.get_or_init(homeless).clone()
}

/// Where copies are kept with no home to keep them in: a folder made new in the temporary one,
/// closed to everyone else, which `tempfile` alone leaves to the umask. A fixed name there, as
/// it was, could be one another account made first (0.40.1). Copies over a day old in those an
/// earlier Desktop of this user's made go now, as they do from the cache at home.
fn homeless() -> PathBuf {
    let mut made = tempfile::Builder::new();
    made.prefix("cellix-opened-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        made.permissions(fs::Permissions::from_mode(0o700));
    }
    // None at all: a place nothing can be made in, so a copy fails rather than go somewhere
    // shared.
    let made = made
        .tempdir()
        .map_or_else(|_| PathBuf::from("/dev/null/cellix-opened"), |d| d.keep());
    #[cfg(unix)]
    if let Ok(me) = fs::symlink_metadata(&made).map(|m| std::os::unix::fs::MetadataExt::uid(&m)) {
        for entry in fs::read_dir(std::env::temp_dir())
            .into_iter()
            .flatten()
            .flatten()
        {
            use std::os::unix::fs::MetadataExt;
            let ours = entry
                .file_name()
                .to_string_lossy()
                .starts_with("cellix-opened-")
                && fs::symlink_metadata(entry.path())
                    .is_ok_and(|m| m.is_dir() && m.uid() == me && m.mode() & 0o077 == 0);
            if ours {
                clean(&entry.path(), KEEP);
            }
        }
    }
    made
}

pub fn downloads() -> io::Result<PathBuf> {
    directories::UserDirs::new()
        .and_then(|dirs| dirs.download_dir().map(Path::to_path_buf))
        .ok_or_else(|| io::Error::other("no Downloads folder"))
}

/// What a file's own app would run rather than show: a script, a program, an app bundle. These
/// are revealed, never opened for the person, since the file came from another machine.
pub fn risky(path: &Path) -> bool {
    const CODE: &[&str] = &[
        "app",
        "command",
        "sh",
        "bash",
        "zsh",
        "csh",
        "ksh",
        "exe",
        "bat",
        "cmd",
        "com",
        "scr",
        "msi",
        "msp",
        "jar",
        "ps1",
        "vbs",
        "js",
        "jse",
        "wsf",
        "lnk",
        "pkg",
        "dmg",
        "workflow",
        "terminal",
        "tool",
        "action",
        "desktop",
        "appimage",
        "run",
        "deb",
        "rpm",
        // Links Finder follows to somewhere else, installers and profiles, Shortcuts.
        "fileloc",
        "inetloc",
        "webloc",
        "url",
        "mobileconfig",
        "mpkg",
        "shortcut",
        "scpt",
        "scptd",
        "hta",
        "reg",
        "pif",
    ];
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    CODE.contains(&ext.as_str())
        || path.is_dir() && !ext.is_empty()
        // An executable file with no extension runs where its kind says nothing.
        || is_executable(path)
}

/// What a copy of another machine's file gets so the system treats it as it does one from the
/// network: the quarantine mark on a Mac (Gatekeeper and Finder check what carries it), and,
/// for what's opened, not writable, since an edit made to a copy never goes back to the server.
fn protect(item: &Path, read_only: bool) {
    #[cfg(target_os = "macos")]
    {
        let when = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let mark = format!("0081;{when:x};Cellix;");
        let _ = std::process::Command::new("xattr")
            .args(["-rw", "com.apple.quarantine", &mark])
            .arg(item)
            .output();
    }
    if read_only {
        let mut stack = vec![item.to_path_buf()];
        while let Some(path) = stack.pop() {
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                stack.extend(
                    fs::read_dir(&path)
                        .into_iter()
                        .flatten()
                        .flatten()
                        .map(|e| e.path()),
                );
            } else if meta.is_file() {
                let mut permissions = meta.permissions();
                permissions.set_readonly(true);
                let _ = fs::set_permissions(&path, permissions);
            }
        }
    }
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(_: &Path) -> bool {
    false
}

/// Reveals `path` in the system's file manager, or opens it with its default app.
pub fn open_locally(action: Open, path: &Path) -> io::Result<()> {
    use std::process::Command;
    let mut command = match (action, cfg!(target_os = "macos"), cfg!(windows)) {
        (Open::Reveal, true, _) => {
            let mut c = Command::new("open");
            c.arg("-R").arg(path);
            c
        }
        (Open::Reveal, false, true) => {
            let mut c = Command::new("explorer");
            c.arg(format!("/select,{}", path.display()));
            c
        }
        (Open::Reveal, false, false) => {
            let mut c = Command::new("xdg-open");
            c.arg(path.parent().unwrap_or(path));
            c
        }
        (_, true, _) => {
            let mut c = Command::new("open");
            c.arg(path);
            c
        }
        (_, false, true) => {
            let mut c = Command::new("cmd");
            c.args(["/C", "start", ""]).arg(path);
            c
        }
        (_, false, false) => {
            let mut c = Command::new("xdg-open");
            c.arg(path);
            c
        }
    };
    command.spawn().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pulls() -> (tempfile::TempDir, Pulls) {
        let dir = tempfile::tempdir().unwrap();
        let pulls = Pulls::new(dir.path().join("cache"));
        (dir, pulls)
    }

    /// With no home, copies of the person's files go in a new folder closed to everyone else,
    /// never at a name another account could have taken first (0.40.1).
    #[test]
    #[cfg(unix)]
    fn copies_with_no_home_are_the_persons_alone() {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(one_homeless(), one_homeless(), "one for this process");
        let one = homeless();
        // A copy an earlier Desktop left there goes after a day, and a newer one stays.
        let (old, new) = (one.join("old.txt"), one.join("new.txt"));
        fs::write(&new, "new").unwrap();
        fs::write(&old, "old").unwrap();
        let long_ago = std::time::SystemTime::now() - KEEP - Duration::from_secs(60);
        let file = fs::File::options().write(true).open(&old).unwrap();
        file.set_modified(long_ago).unwrap();
        let two = homeless();
        assert_ne!(one, two, "a name anyone could have taken first");
        assert!(!old.exists() && new.exists());
        fs::remove_file(new).unwrap();
        for folder in [one, two] {
            let mode = fs::symlink_metadata(&folder).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
            fs::remove_dir(folder).unwrap();
        }
    }

    fn only(mut steps: Vec<Step>) -> Step {
        assert_eq!(steps.len(), 1, "{steps:?}");
        steps.remove(0)
    }

    /// A file comes entry, then bytes, then done; each step asks for the next piece, and the
    /// copy is whole in the cache, named as offered.
    #[test]
    fn a_file_is_copied_a_piece_at_a_time_into_the_cache() {
        let (dir, mut pulls) = pulls();
        let offer = Reply::Offer {
            id: 1,
            action: Open::DefaultApp,
            name: "été 1.txt".into(),
        };
        assert_eq!(
            only(pulls.reply(offer)),
            Step::Send(Request::Next { id: 1 })
        );
        assert_eq!(pulls.busy(), Some("été 1.txt"));
        // On a first run nothing there was closed at start, so what's made is closed itself
        // (claude-check on 0.40.1, E).
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let cache = dir.path().join("cache");
            let home = fs::read_dir(&cache).unwrap().next().unwrap().unwrap();
            for folder in [cache, home.path()] {
                let mode = fs::metadata(&folder).unwrap().permissions().mode();
                assert_eq!(mode & 0o777, 0o700, "{}", folder.display());
            }
        }
        let entry = Reply::Entry {
            id: 1,
            path: String::new(),
            size: Some(5),
        };
        assert_eq!(
            only(pulls.reply(entry)),
            Step::Send(Request::Next { id: 1 })
        );
        let steps = pulls.reply(Reply::Data {
            id: 1,
            bytes: b"hello".to_vec(),
        });
        assert_eq!(
            steps,
            [
                Step::Progress {
                    name: "été 1.txt".into(),
                    bytes: 5
                },
                Step::Send(Request::Next { id: 1 })
            ]
        );
        let Step::Ready { action, path } = only(pulls.reply(Reply::Done { id: 1, left_out: 0 }))
        else {
            panic!("not ready")
        };
        assert_eq!(action, Open::DefaultApp);
        assert_eq!(fs::read(&path).unwrap(), b"hello");
        assert!(path.starts_with(dir.path().join("cache")));
        assert_eq!(pulls.busy(), None);
    }

    /// A folder keeps its shape, empty files and folders included.
    #[test]
    fn a_folder_comes_whole_with_its_empty_files() {
        let (_dir, mut pulls) = pulls();
        pulls.reply(Reply::Offer {
            id: 2,
            action: Open::Download,
            name: "site".into(),
        });
        for (path, size) in [
            ("", None),
            ("a", None),
            ("a/x.txt", Some(2)),
            ("empty.txt", Some(0)),
        ] {
            pulls.reply(Reply::Entry {
                id: 2,
                path: path.into(),
                size,
            });
            if path == "a/x.txt" {
                pulls.reply(Reply::Data {
                    id: 2,
                    bytes: b"hi".to_vec(),
                });
            }
        }
        let Step::Ready { path, .. } = only(pulls.reply(Reply::Done { id: 2, left_out: 0 })) else {
            panic!("not ready")
        };
        assert_eq!(fs::read(path.join("a/x.txt")).unwrap(), b"hi");
        assert_eq!(fs::read(path.join("empty.txt")).unwrap(), b"");
    }

    /// Nothing a server says puts a byte outside its copy, or past its own declared size.
    #[test]
    fn a_hostile_server_writes_nothing_outside_its_copy() {
        let (dir, mut pulls) = pulls();
        for name in ["../escape", "a/b", "", "..", "a\\b", "C:x"] {
            let steps = pulls.reply(Reply::Offer {
                id: 3,
                action: Open::Reveal,
                name: name.into(),
            });
            assert!(matches!(only(steps), Step::Failed(_)), "{name:?}");
        }
        pulls.reply(Reply::Offer {
            id: 4,
            action: Open::Reveal,
            name: "ok".into(),
        });
        for path in ["../x", "/etc/passwd", "a/../../x", "a//b", "a\\b", "a/./b"] {
            let steps = pulls.reply(Reply::Entry {
                id: 4,
                path: path.into(),
                size: Some(1),
            });
            assert!(
                steps.iter().any(|s| matches!(s, Step::Failed(_))),
                "{path:?}: {steps:?}"
            );
            assert_eq!(pulls.busy(), None, "{path:?} ends the copy");
            pulls.reply(Reply::Offer {
                id: 4,
                action: Open::Reveal,
                name: "ok".into(),
            });
        }
        pulls.reply(Reply::Entry {
            id: 4,
            path: String::new(),
            size: Some(2),
        });
        let steps = pulls.reply(Reply::Data {
            id: 4,
            bytes: b"too long".to_vec(),
        });
        assert!(
            steps.iter().any(|s| matches!(s, Step::Failed(_))),
            "{steps:?}"
        );
        // A reply for a copy that isn't this one changes nothing.
        assert!(
            pulls
                .reply(Reply::Done {
                    id: 99,
                    left_out: 0
                })
                .is_empty()
        );
        let outside = dir.path().read_dir().unwrap().count();
        assert_eq!(outside, 1, "only the cache is there");
    }

    /// Cancelling removes what came and tells the server to stop; a later reply is ignored.
    #[test]
    fn cancelling_removes_the_copy_and_tells_the_server() {
        let (dir, mut pulls) = pulls();
        pulls.reply(Reply::Offer {
            id: 5,
            action: Open::Download,
            name: "big".into(),
        });
        pulls.reply(Reply::Entry {
            id: 5,
            path: String::new(),
            size: Some(10),
        });
        assert_eq!(pulls.cancel(), Some(Request::Cancel { id: 5 }));
        assert!(
            pulls
                .reply(Reply::Data {
                    id: 5,
                    bytes: vec![1]
                })
                .is_empty()
        );
        assert_eq!(dir.path().join("cache").read_dir().unwrap().count(), 0);
        assert_eq!(pulls.cancel(), None);
    }

    /// A download keeps its name, or takes a number, and never goes over what's there.
    #[test]
    fn an_upload_says_how_far_it_is_in_the_unit_of_the_whole() {
        assert_eq!(of(13_000_000, 31_457_280), "12.4 of 30.0 MiB");
        assert_eq!(of(0, 2 * 1024 * 1024 * 1024), "0.0 of 2.0 GiB");
    }

    #[test]
    fn a_download_never_overwrites_a_file_that_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let downloads = dir.path().join("Downloads");
        fs::create_dir(&downloads).unwrap();
        fs::write(downloads.join("report.pdf"), "mine").unwrap();
        let cache = dir.path().join("cache");
        fs::create_dir(&cache).unwrap();
        let one = cache.join("report.pdf");
        fs::write(&one, "theirs").unwrap();
        let landed = keep(&one, &downloads).unwrap();
        assert_eq!(landed, downloads.join("report (1).pdf"));
        assert_eq!(fs::read(downloads.join("report.pdf")).unwrap(), b"mine");
        assert_eq!(fs::read(&landed).unwrap(), b"theirs");
        assert!(!one.exists());
        // A folder goes the same way, and its contents are all there.
        let site = cache.join("site");
        fs::create_dir_all(site.join("a")).unwrap();
        fs::write(site.join("a/x.txt"), "x").unwrap();
        fs::create_dir(downloads.join("site")).unwrap();
        let landed = keep(&site, &downloads).unwrap();
        assert_eq!(landed, downloads.join("site (1)"));
        assert_eq!(fs::read(landed.join("a/x.txt")).unwrap(), b"x");
        assert!(downloads.join("site").read_dir().unwrap().next().is_none());
    }

    /// The cache is cleaned: what's older than the limit goes, what's new stays.
    #[test]
    fn the_cache_drops_what_is_old() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("kept")).unwrap();
        clean(dir.path(), Duration::from_secs(3600));
        assert!(dir.path().join("kept").exists());
        clean(dir.path(), Duration::ZERO);
        std::thread::sleep(Duration::from_millis(5));
        clean(dir.path(), Duration::ZERO);
        assert!(!dir.path().join("kept").exists());
    }

    /// An upload goes a chunk for each acknowledgement, whole and in order, and the next file
    /// starts when the last is published.
    #[test]
    fn files_go_up_a_chunk_at_a_time_and_in_turn() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.bin"), dir.path().join("été b.txt"));
        let long: Vec<u8> = (0..CHUNK + 10).map(|n| (n % 251) as u8).collect();
        fs::write(&a, &long).unwrap();
        fs::write(&b, "hi").unwrap();
        let mut ups = Uploads::default();
        let steps = ups.add(vec![a, b]);
        assert_eq!(
            steps,
            [UpStep::Send(Request::Upload {
                id: 1,
                name: "a.bin".into(),
                size: (CHUNK + 10) as u64
            })]
        );
        let mut sent = Vec::new();
        let mut written = 0;
        let mut reply = Reply::Written {
            id: 1,
            bytes: 0,
            to: "docs".into(),
        };
        loop {
            let mut steps = ups.reply(&reply);
            let UpStep::Send(request) = steps.remove(0) else {
                panic!("said")
            };
            match request {
                Request::Write(bytes) => {
                    written += bytes.len() as u64;
                    sent.extend(bytes);
                    reply = Reply::Written {
                        id: 1,
                        bytes: written,
                        to: String::new(),
                    };
                }
                Request::Commit => break,
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(sent, long);
        assert_eq!(ups.progress(written), Some(("a.bin", written, written)));
        let steps = ups.reply(&Reply::Uploaded {
            id: 1,
            name: "a.bin".into(),
        });
        assert_eq!(
            steps,
            [UpStep::Send(Request::Upload {
                id: 2,
                name: "été b.txt".into(),
                size: 2
            })]
        );
        let steps = ups.reply(&Reply::Written {
            id: 2,
            bytes: 0,
            to: String::new(),
        });
        assert_eq!(steps, [UpStep::Send(Request::Write(b"hi".to_vec()))]);
        assert_eq!(
            ups.reply(&Reply::Written {
                id: 2,
                bytes: 2,
                to: String::new()
            }),
            [UpStep::Send(Request::Commit)]
        );
        let steps = ups.reply(&Reply::Uploaded {
            id: 2,
            name: "été b.txt".into(),
        });
        assert_eq!(steps, [UpStep::Said("Uploaded 2 files".into())]);
        assert!(!ups.busy());
    }

    /// A file over the limit is refused and the limit said; a failure ends the queue with
    /// the server's reason; cancelling tells the server and forgets what waited.
    #[test]
    fn the_limit_is_said_a_failure_ends_the_queue_and_cancel_tells_the_server() {
        let dir = tempfile::tempdir().unwrap();
        let big = dir.path().join("big.mov");
        File::create(&big).unwrap().set_len(MAX_UPLOAD + 1).unwrap();
        let small = dir.path().join("s.txt");
        fs::write(&small, "x").unwrap();
        let mut ups = Uploads::default();
        let steps = ups.add(vec![big, dir.path().to_path_buf(), small.clone()]);
        let UpStep::Said(refusal) = &steps[0] else {
            panic!("{steps:?}")
        };
        assert!(
            refusal.contains("big.mov") && refusal.contains("512 MiB"),
            "{refusal}"
        );
        let UpStep::Said(folder) = &steps[1] else {
            panic!("{steps:?}")
        };
        assert!(
            folder.contains("not folders") || folder.contains("folders"),
            "{folder}"
        );
        assert!(matches!(steps[2], UpStep::Send(Request::Upload { .. })));
        let failed = ups.reply(&Reply::UploadFailed {
            id: 1,
            reason: "s.txt already exists there".into(),
        });
        assert_eq!(
            failed,
            [UpStep::Said(
                "Couldn't upload s.txt · s.txt already exists there".into()
            )]
        );
        assert!(!ups.busy());
        ups.add(vec![small.clone(), small]);
        assert!(ups.busy());
        assert_eq!(
            ups.cancel(),
            [
                UpStep::Send(Request::CancelUpload),
                UpStep::Said("Cancelled uploading s.txt".into())
            ]
        );
        assert!(!ups.busy());
        assert!(ups.cancel().is_empty());
    }

    /// A reply to an upload the person cancelled is nothing to the next one: it can't commit it
    /// early or make it fail.
    #[test]
    fn a_late_reply_to_a_cancelled_upload_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.bin"), dir.path().join("b.bin"));
        fs::write(&a, vec![1u8; 100]).unwrap();
        fs::write(&b, vec![2u8; 100]).unwrap();
        let mut ups = Uploads::default();
        ups.add(vec![a]);
        ups.cancel();
        let steps = ups.add(vec![b]);
        assert!(matches!(
            steps[..],
            [UpStep::Send(Request::Upload { id: 2, .. })]
        ));
        // A's full-size acknowledgement and its failure arrive late, tagged with its id.
        let late = Reply::Written {
            id: 1,
            bytes: 100,
            to: String::new(),
        };
        assert!(ups.reply(&late).is_empty());
        let failed = Reply::UploadFailed {
            id: 1,
            reason: "No upload".into(),
        };
        assert!(ups.reply(&failed).is_empty());
        assert!(ups.busy());
        // B's own go on.
        let own = ups.reply(&Reply::Written {
            id: 2,
            bytes: 0,
            to: "src".into(),
        });
        assert!(matches!(own[..], [UpStep::Send(Request::Write(_))]));
        assert_eq!(ups.going_to(), Some("src"));
    }

    /// A copy is read-only so an app says so, and carries the Mac's quarantine mark; a
    /// download into the person's folder is theirs to change.
    #[test]
    fn a_copy_is_read_only_and_marked_but_a_download_is_writable() {
        for (action, writable) in [(Open::DefaultApp, false), (Open::Download, true)] {
            let (_dir, mut pulls) = pulls();
            pulls.reply(Reply::Offer {
                id: 1,
                action,
                name: "n.txt".into(),
            });
            pulls.reply(Reply::Entry {
                id: 1,
                path: String::new(),
                size: Some(2),
            });
            pulls.reply(Reply::Data {
                id: 1,
                bytes: b"hi".to_vec(),
            });
            // A single file says how far it is of its whole.
            assert_eq!(pulls.progress(), Some(("n.txt", 2, Some(2))));
            let steps = pulls.reply(Reply::Done { id: 1, left_out: 0 });
            let Step::Ready { path, .. } = &steps[0] else {
                panic!("{steps:?}")
            };
            let meta = fs::metadata(path).unwrap();
            assert_eq!(!meta.permissions().readonly(), writable);
            #[cfg(target_os = "macos")]
            {
                let out = std::process::Command::new("xattr")
                    .args(["-p", "com.apple.quarantine"])
                    .arg(path)
                    .output()
                    .unwrap();
                let mark = String::from_utf8_lossy(&out.stdout);
                assert!(
                    mark.starts_with("0081;") && mark.contains("Cellix"),
                    "{mark}"
                );
            }
        }
        // Links Finder follows, installers and profiles aren't opened for the person.
        for name in [
            "a.webloc",
            "b.fileloc",
            "c.inetloc",
            "d.mobileconfig",
            "e.mpkg",
        ] {
            assert!(risky(Path::new(name)), "{name}");
        }
    }

    /// What the server couldn't offer from a folder is said, and the folder still comes.
    #[test]
    fn what_a_folder_leaves_out_is_said_and_the_rest_comes() {
        let (_dir, mut pulls) = pulls();
        pulls.reply(Reply::Offer {
            id: 1,
            action: Open::Download,
            name: "pkg".into(),
        });
        pulls.reply(Reply::Entry {
            id: 1,
            path: String::new(),
            size: None,
        });
        let steps = pulls.reply(Reply::Done { id: 1, left_out: 3 });
        let Step::Note(note) = &steps[0] else {
            panic!("{steps:?}")
        };
        assert!(note.contains("3 items") && note.contains("pkg"), "{note}");
        assert!(matches!(steps[1], Step::Ready { .. }));
    }

    /// A folder past the limit stops, with the limit said, and nothing stays.
    #[test]
    fn a_copy_over_the_limit_stops_and_says_so() {
        let (dir, mut pulls) = pulls();
        pulls.reply(Reply::Offer {
            id: 1,
            action: Open::Reveal,
            name: "node_modules".into(),
        });
        pulls.reply(Reply::Entry {
            id: 1,
            path: String::new(),
            size: None,
        });
        let steps = pulls.reply(Reply::Entry {
            id: 1,
            path: "big.bin".into(),
            size: Some(MAX_PULL + 1),
        });
        let Step::Failed(why) = steps.last().unwrap() else {
            panic!("{steps:?}")
        };
        assert!(
            why.contains("node_modules") && why.contains("2.0 GiB"),
            "{why}"
        );
        assert!(pulls.busy().is_none());
        assert_eq!(fs::read_dir(dir.path().join("cache")).unwrap().count(), 0);
    }
}
