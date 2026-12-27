//! Acting on a file, and never on what stands where one was. Git takes a file's name for all
//! that's under it once a folder has that name, and writes over whatever is in a file's way, so
//! each action looks first: at the working tree, at what's staged, and at the commit it goes
//! back to (#275, codex-review).

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::diff::quoted;
use crate::git::{
    Entry, UNNAMEABLE, apply_to_index, fields, git_bytes, git_on, literal, path_of, status_entries,
};

/// The files a tree or the index holds under a folder, each with its mode and object.
pub(crate) type Held = HashMap<PathBuf, String>;

pub(crate) fn held(root: &Path, args: &[&str]) -> Result<Held, String> {
    let out = git_bytes(root, args).ok_or("Git can't say what it holds")?;
    let mut held = Held::new();
    for entry in fields(&out) {
        let at = (entry.iter().position(|b| *b == b'\t')).ok_or("Git can't say what it holds")?;
        // One this system can't have is under no name it could be asked about.
        if let Some(path) = path_of(&entry[at + 1..]) {
            held.insert(path, String::from_utf8_lossy(&entry[..at]).into_owned());
        }
    }
    Ok(held)
}

/// What's staged under `root`.
pub(crate) fn staged(root: &Path) -> Result<Held, String> {
    held(root, &["ls-files", "-s", "-z"])
}

fn is_submodule(meta: &str) -> bool {
    meta.starts_with("160000")
}

/// Every folder above `path`, up to the one it's named from.
fn above(path: &Path) -> impl Iterator<Item = &Path> {
    (path.ancestors().skip(1)).filter(|folder| !folder.as_os_str().is_empty())
}

fn a_folder(path: &Path) -> String {
    format!("{} is a folder now", path.display())
}

fn no_folder(folder: &Path, path: &Path) -> String {
    let (folder, path) = (folder.display(), path.display());
    format!("{folder} isn't a folder now, and {path} is under it")
}

/// Whether `paths` can each be handed to git as that file and nothing else: where one is a
/// folder on another side, or a folder above it is a file there, what's in the way has to be
/// among `paths` too, or it would go along unasked. `way` says what to do instead.
pub(crate) fn alone(held: &[&Held], paths: &[PathBuf], way: &str) -> Result<(), String> {
    let chosen: HashSet<&Path> = paths.iter().map(PathBuf::as_path).collect();
    for held in held {
        for name in held.keys().filter(|name| !chosen.contains(name.as_path())) {
            if let Some(path) = above(name).find(|folder| chosen.contains(folder)) {
                return Err(format!("{}: {way}", a_folder(path)));
            }
        }
        for path in paths {
            let file = above(path).find(|f| held.contains_key(*f) && !chosen.contains(f));
            if let Some(file) = file {
                return Err(format!("{}: {way}", no_folder(file, path)));
            }
        }
    }
    Ok(())
}

/// Before staging: `alone` by what's staged and by the disk.
pub(crate) fn to_stage(root: &Path, paths: &[PathBuf], way: &str) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    let staged = staged(root)?;
    alone(&[&staged], paths, way)?;
    let chosen: HashSet<&Path> = paths.iter().map(PathBuf::as_path).collect();
    for path in paths {
        let no_folder_there = |folder: &&Path| {
            fs::symlink_metadata(root.join(folder)).is_ok_and(|found| !found.is_dir())
        };
        if let Some(file) = above(path).find(no_folder_there)
            && !chosen.contains(file)
        {
            return Err(format!("{}: {way}", no_folder(file, path)));
        }
        let folder = fs::symlink_metadata(root.join(path)).is_ok_and(|found| found.is_dir());
        let meta = staged.get(path);
        if !folder || meta.is_some_and(|meta| is_submodule(meta)) {
            continue;
        }
        // One git knows as a file, a repository of its own by now: git names nothing in it, and
        // would stage it as a submodule.
        if meta.is_some() && fs::symlink_metadata(root.join(path).join(".git")).is_ok() {
            let name = path.display();
            return Err(format!(
                "{name} is a repository of its own now: stage it with git"
            ));
        }
        let args = ["ls-files", "-z", "-o", "--exclude-standard", "--"];
        let there = git_on(root, &args, &[literal(path)]).ok_or("Git can't say what it holds")?;
        for name in fields(&there) {
            if !path_of(name).is_some_and(|name| chosen.contains(name.as_path())) {
                return Err(format!("{}: {way}", a_folder(path)));
            }
        }
    }
    Ok(())
}

/// Before going back to what the last commit has, which looks at no file on disk.
pub(crate) fn to_unstage(root: &Path, paths: &[PathBuf], commit: bool) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    let mut sides = vec![staged(root)?];
    if commit {
        sides.push(held(root, &["ls-tree", "-r", "-z", "HEAD"])?);
    }
    let way = "both go together, so use Unstage All";
    alone(&sides.iter().collect::<Vec<_>>(), paths, way)
}

/// Whether a file can be written or taken away at `path`: nothing stands there but a file or a
/// link, and every folder above it that's there is a real one, or it would be another's file.
pub(crate) fn standing(root: &Path, path: &Path) -> Result<(), String> {
    for folder in above(path) {
        match fs::symlink_metadata(root.join(folder)) {
            Ok(found) if !found.is_dir() => return Err(no_folder(folder, path)),
            Err(e) if !matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                return Err(format!("{}: {e}", folder.display()));
            }
            _ => {}
        }
    }
    match fs::symlink_metadata(root.join(path)) {
        Ok(found) if found.is_dir() => Err(a_folder(path)),
        _ => Ok(()),
    }
}

/// What's on disk at a name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum OnDisk {
    #[default]
    Nothing,
    File {
        mode: u32,
        text: [u8; 32],
    },
    /// What it leads to, to the byte: as paths, `file/` and `file` are one, and they aren't.
    Link(OsString),
}

pub(crate) fn on_disk(file: &Path) -> std::io::Result<OnDisk> {
    let found = match fs::symlink_metadata(file) {
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Ok(OnDisk::Nothing);
        }
        found => found?,
    };
    if found.is_symlink() {
        return Ok(OnDisk::Link(fs::read_link(file)?.into_os_string()));
    }
    if !found.is_file() {
        return Err(ErrorKind::Unsupported.into());
    }
    #[cfg(unix)]
    let mode = std::os::unix::fs::PermissionsExt::mode(&found.permissions());
    #[cfg(not(unix))]
    let mode = u32::from(found.permissions().readonly());
    let mut text = Sha256::new();
    std::io::copy(&mut fs::File::open(file)?, &mut text)?;
    let text = text.finalize().into();
    Ok(OnDisk::File { mode, text })
}

/// One file as it was looked at: on disk, and as staged.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Half {
    path: PathBuf,
    disk: OnDisk,
    staged: Option<String>,
}

fn look(root: &Path, path: &Path) -> Result<Half, String> {
    let way = "discard what's there by itself first, or use git";
    let held = staged(root)?;
    // A file git has nothing of is only ever taken away on disk, whatever the index has around
    // it: that's how what a new folder holds goes, before the file it replaced comes back.
    if held.contains_key(path) {
        alone(&[&held], &[path.to_path_buf()], way)?;
    }
    standing(root, path).map_err(|why| format!("{why}: {way}"))?;
    Ok(Half {
        path: path.to_path_buf(),
        disk: on_disk(&root.join(path))
            .map_err(|e| format!("{} can't be read: {e}", path.display()))?,
        staged: held.get(path).cloned(),
    })
}

/// A Discard as the person was asked about it: the file as it was then, and what's to become of
/// it. It's done on just that or not at all.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Discard {
    /// What git said of it, for the question and again before anything is done.
    listed: Option<Entry>,
    file: Half,
    /// Whether it's taken away, as one git has nothing of; else it's written again as staged.
    goes: bool,
}

impl Discard {
    /// Whether the file goes for good with it, which the question has to say.
    pub fn deletes(&self) -> bool {
        self.goes
    }
}

/// Looks at what discarding an entry's unstaged change would touch, for the question.
pub fn ask_discard(root: &Path, entry: &Entry) -> Result<Discard, String> {
    if !entry.carried {
        return Err(UNNAMEABLE.into());
    }
    if entry.worktree == 'R' {
        // Two files and the index can't be changed as one, nor surely be put back when a part
        // of it fails (codex-review).
        return Err("Stage and unstage this rename, then discard each file by itself".into());
    }
    let file = look(root, &entry.path)?;
    still_listed(root, entry, "it was listed")?;
    Ok(Discard {
        listed: Some(entry.clone()),
        file,
        // Of one it knows only as meant to be added, git holds nothing.
        goes: matches!(entry.worktree, '?' | 'A' | 'C'),
    })
}

/// Whether git says of a file just what it said in `entry`: one listed as new and staged since
/// would be deleted with what's staged of it, for the list being old (codex-review).
fn still_listed(root: &Path, entry: &Entry, since: &str) -> Result<(), String> {
    if status_entries(root).contains(entry) {
        return Ok(());
    }
    Err(format!(
        "{} changed since {since}: look again",
        entry.path.display()
    ))
}

/// Why a Discard wasn't done, or not whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotDiscarded {
    pub why: String,
    /// The file is gone all the same: only git's word of it couldn't be changed.
    pub gone: bool,
}

impl From<String> for NotDiscarded {
    fn from(why: String) -> Self {
        Self { why, gone: false }
    }
}

impl std::fmt::Display for NotDiscarded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if !self.gone {
            f.write_str("Discarded nothing: ")?;
        }
        f.write_str(&self.why)
    }
}

/// Throws an unstaged change away, as asked about in `asked`. What replaces the file is ready
/// before the file goes. One known only as to be added goes from the disk first and then from
/// the index, so nothing ever has to be added back.
pub fn discard(root: &Path, asked: &Discard) -> Result<(), NotDiscarded> {
    let file = &asked.file;
    let name = file.path.display();
    if look(root, &file.path)? != *file {
        return Err(format!("{name} changed since you were asked: look again").into());
    }
    if let Some(entry) = &asked.listed {
        still_listed(root, entry, "you were asked")?;
    }
    let new = (!asked.goes).then(|| staged_file(root, file)).transpose()?;
    #[cfg(test)]
    tests::just_before();
    let done = match &new {
        Some(new) => replace(root, &file.path, new, &file.disk),
        None => take_away(root, &file.path, &file.disk),
    };
    done.map_err(|e| format!("{name}: {e}"))?;
    if let Some(meta) = file.staged.as_ref().filter(|_| asked.goes) {
        forget_added(root, &file.path, meta).map_err(|e| NotDiscarded {
            why: format!("{name} is deleted, but its name wasn't taken out of git's index: {e}"),
            gone: true,
        })?;
    }
    Ok(())
}

/// A file's name from the repository's top.
pub(crate) fn from_top(root: &Path, path: &Path) -> Option<PathBuf> {
    let prefix = git_bytes(root, &["rev-parse", "--show-prefix"])?;
    Some(path_of(prefix.strip_suffix(b"\n")?)?.join(path))
}

/// Has git forget a name it knows only as meant to be added, of which it holds nothing. It's
/// taken out as an empty file is by a patch: git compares and writes under one lock of its own,
/// so what another git staged there meanwhile makes it fail, and stays (codex-review).
fn forget_added(root: &Path, path: &Path, meta: &str) -> Result<(), String> {
    let name = path.display();
    let top = from_top(root, path).ok_or_else(|| format!("Git can't say where {name} is"))?;
    let mode = meta.split(' ').next().unwrap_or_default();
    let (a, b) = (quoted('a', &top), quoted('b', &top));
    let patch = format!("diff --git {a} {b}\ndeleted file mode {mode}\n");
    apply_to_index(root, &[], &patch).or_else(|e| {
        let now = staged(root);
        match now.as_ref().map(|now| now.get(path)) {
            // Taken out by another git already.
            Ok(None) => Ok(()),
            Ok(Some(now)) if now != meta => Err(format!("{name} was staged meanwhile: look again")),
            _ => Err(busy(e)),
        }
    })
}

/// What git said, or in plain words that another git holds the index.
fn busy(said: String) -> String {
    if said.contains("index.lock") {
        return "git is busy here: try again".into();
    }
    said
}

/// What's to stand at a name.
pub(crate) enum New {
    /// Its text, whether it can be run, and the mode to give it where that's kept.
    File(Vec<u8>, bool, Option<u32>),
    Link(PathBuf),
}

/// A file as git would check it out from what was staged when it was looked at, its line endings,
/// filter and encoding with it. Nothing is written for it, and the index isn't locked.
fn staged_file(root: &Path, half: &Half) -> Result<New, String> {
    let name = half.path.display();
    let mut meta = half.staged.as_deref().unwrap_or_default().split(' ');
    let (mode, blob) = (meta.next(), meta.next().unwrap_or_default());
    let text = |args: &[&str], names: &[OsString]| {
        let text = git_on(root, args, names);
        text.ok_or_else(|| format!("Git can't give {name} as it's staged"))
    };
    match mode {
        Some(mode @ ("100644" | "100755")) => {
            // Attributes go by the name from the top.
            let mut path = OsString::from("--path=");
            path.push(from_top(root, &half.path).ok_or("Git can't say where this folder is")?);
            let text = text(&["cat-file", "--filters"], &[path, blob.into()])?;
            Ok(New::File(text, mode == "100755", None))
        }
        Some("120000") => {
            let to = path_of(&text(&["cat-file", "blob"], &[blob.into()])?);
            to.map(New::Link).ok_or_else(|| UNNAMEABLE.to_string())
        }
        _ => Err(format!("{name} isn't a file in what's staged: use git")),
    }
}

/// Another change came between the look at a file and the write.
fn changed() -> std::io::Error {
    std::io::Error::other("it changed meanwhile")
}

/// Change just the ordinary file that Review showed. Missing and empty
/// differ in each direction. Reuse the final comparison in the open parent
/// that Source Control uses, including when restoring a prior deletion.
pub fn write_reviewed(
    root: &Path,
    path: &Path,
    was: Option<&str>,
    put: Option<&str>,
) -> std::io::Result<()> {
    if path.as_os_str().is_empty()
        || path
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err(changed());
    }
    standing(root, path).map_err(std::io::Error::other)?;
    let file = root.join(path);
    let held = on_disk(&file)?;
    let mode = match (&held, was) {
        (OnDisk::Nothing, None) => None,
        (OnDisk::File { mode, text }, Some(shown))
            if *text == <[u8; 32]>::from(Sha256::digest(shown.as_bytes())) =>
        {
            if fs::symlink_metadata(&file)?.permissions().readonly() {
                return Err(ErrorKind::PermissionDenied.into());
            }
            Some(mode & 0o777)
        }
        _ => return Err(changed()),
    };
    match put {
        Some(text) => replace(
            root,
            path,
            &New::File(text.as_bytes().to_vec(), false, mode),
            &held,
        ),
        None => take_away(root, path, &held),
    }
}

/// Puts `new` at `path` in place of what was seen there, `was`. The new file is whole beside the
/// old one before it takes its name, so a write that fails loses nothing. What's replaced is the
/// name itself: a link there is never followed, nor one where a folder above it was. Where
/// nothing was seen, nothing that came since is replaced.
pub(crate) fn replace(root: &Path, path: &Path, new: &New, was: &OnDisk) -> std::io::Result<()> {
    let mut place = Place::open(root, path, *was == OnDisk::Nothing)?;
    let own = place.name.clone();
    if *was == OnDisk::Nothing {
        #[cfg(test)]
        tests::just_before_the_last_look();
        let put = place.is_still(was).and_then(|()| place.make(&own, new));
        if put.is_err() {
            place.close_made();
        }
        return put.map(|_| ());
    }
    static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let beside: OsString = format!(".cellix-{}-{count}", std::process::id()).into();
    let made = place.make(&beside, new)?;
    #[cfg(test)]
    tests::just_before_the_last_look();
    let put = place.is_still(was).and_then(|()| {
        if !place.is_ours(&made) {
            let beside = beside.display();
            return Err(std::io::Error::other(format!(
                "{beside}, written to take its place, was changed meanwhile, and is left there"
            )));
        }
        place.rename(&beside, &own)
    });
    if put.is_err() {
        place.unmake(&made);
    }
    put
}

/// Removes the file or link seen at `path`, never a folder, nor anything through a link where a
/// folder above it was. Nothing seen there, nothing to do.
pub(crate) fn take_away(root: &Path, path: &Path, was: &OnDisk) -> std::io::Result<()> {
    if *was == OnDisk::Nothing {
        return Ok(());
    }
    let place = Place::open(root, path, false)?;
    #[cfg(test)]
    tests::just_before_the_last_look();
    place.is_still(was)?;
    place.remove(&place.name)
}

/// The folder a file is in, held open, each on the way opened from the one before it and none
/// through a link. The file is read, compared, written and removed in it and by nothing else: by
/// its path, one could be compared in a folder put there since, and another written over in the
/// folder held (codex-review).
#[cfg(unix)]
struct Place {
    root: PathBuf,
    path: PathBuf,
    folder: std::os::fd::OwnedFd,
    name: OsString,
    /// Folders made on the way, each in the one it's in, to take away again if the file isn't
    /// made.
    made: Vec<(std::os::fd::OwnedFd, OsString)>,
}

/// A file or link made here, known by what it is and not by its name, which another can take.
#[cfg(unix)]
struct Made {
    name: OsString,
    /// As it was once it was written.
    id: rustix::fs::Stat,
    /// What it leads to, for a link.
    to: Option<PathBuf>,
    /// Held open, so what it's known by isn't given to another.
    _file: Option<fs::File>,
}

#[cfg(unix)]
fn is_one(a: &rustix::fs::Stat, b: &rustix::fs::Stat) -> bool {
    (a.st_dev, a.st_ino) == (b.st_dev, b.st_ino)
}

/// Whether nothing was written to it between the two either: by its size and its times.
#[cfg(unix)]
fn is_unchanged(a: &rustix::fs::Stat, b: &rustix::fs::Stat) -> bool {
    is_one(a, b)
        && a.st_size == b.st_size
        && (a.st_mtime, a.st_mtime_nsec) == (b.st_mtime, b.st_mtime_nsec)
        && (a.st_ctime, a.st_ctime_nsec) == (b.st_ctime, b.st_ctime_nsec)
}

#[cfg(unix)]
impl Place {
    fn open(root: &Path, path: &Path, make: bool) -> std::io::Result<Self> {
        use rustix::fs::{Mode, OFlags, mkdirat, openat};
        let name = path.file_name().ok_or(ErrorKind::InvalidInput)?.to_owned();
        let mut place = Place {
            root: root.to_path_buf(),
            path: path.to_path_buf(),
            folder: fs::File::open(root)?.into(),
            name,
            made: Vec::new(),
        };
        for part in path.parent().into_iter().flat_map(Path::components) {
            let part = part.as_os_str();
            let new = make && mkdirat(&place.folder, part, Mode::from_raw_mode(0o777)).is_ok();
            let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            match openat(&place.folder, part, flags, Mode::empty()) {
                Ok(next) => {
                    let above = std::mem::replace(&mut place.folder, next);
                    if new {
                        place.made.push((above, part.to_owned()));
                    }
                }
                Err(e) => {
                    place.close_made();
                    return Err(e.into());
                }
            }
        }
        Ok(place)
    }

    /// What stands under a name in this folder, a link as itself.
    fn entry(&self, name: &std::ffi::OsStr) -> std::io::Result<Option<rustix::fs::Stat>> {
        match rustix::fs::statat(&self.folder, name, rustix::fs::AtFlags::SYMLINK_NOFOLLOW) {
            Err(rustix::io::Errno::NOENT) => Ok(None),
            found => Ok(Some(found?)),
        }
    }

    /// What's there under this file's name, with what it was known by before it was read, and
    /// the file held open, so that isn't given to another.
    fn read(&self) -> std::io::Result<(OnDisk, Option<rustix::fs::Stat>, Option<fs::File>)> {
        use rustix::fs::{FileType, Mode, OFlags, fstat, openat, readlinkat};
        use std::os::unix::{ffi::OsStringExt, fs::PermissionsExt};
        let Some(found) = self.entry(&self.name)? else {
            return Ok((OnDisk::Nothing, None, None));
        };
        if FileType::from_raw_mode(found.st_mode) == FileType::Symlink {
            let to = readlinkat(&self.folder, &self.name, Vec::new())?;
            let link = OnDisk::Link(OsString::from_vec(to.into_bytes()));
            return Ok((link, Some(found), None));
        }
        // Nothing waits here for one that isn't a file by now.
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let mut file = fs::File::from(openat(&self.folder, &self.name, flags, Mode::empty())?);
        let before = fstat(&file)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(changed());
        }
        #[cfg(test)]
        tests::as_it_is_read();
        let mut text = Sha256::new();
        std::io::copy(&mut file, &mut text)?;
        #[cfg(test)]
        tests::once_it_is_read();
        let there = OnDisk::File {
            mode: meta.permissions().mode(),
            text: text.finalize().into(),
        };
        Ok((there, Some(before), Some(file)))
    }

    /// Whether the file is as it was seen, `was`, and this folder is still the one its path
    /// leads to. The last thing asked before it's changed.
    fn is_still(&self, was: &OnDisk) -> std::io::Result<()> {
        let (there, before, _file) = self.read()?;
        if there != *was {
            return Err(changed());
        }
        let moved = || std::io::Error::other("its folder was moved");
        let now = Place::open(&self.root, &self.path, false).map_err(|_| moved())?;
        let ids = (
            rustix::fs::fstat(&self.folder)?,
            rustix::fs::fstat(&now.folder)?,
        );
        if !is_one(&ids.0, &ids.1) {
            return Err(moved());
        }
        // Reading a large file takes a while: one saved over it then left the text read here
        // the old one's (codex-review). Being the file held open, and unchanged by its times, it
        // wasn't written to as it was read either.
        let same = match (before, self.entry(&self.name)?) {
            (None, None) => true,
            (Some(before), Some(now)) => is_unchanged(&before, &now),
            _ => false,
        };
        if same { Ok(()) } else { Err(changed()) }
    }

    /// Whether what was made here still stands under its name, just as it was written.
    fn is_ours(&self, made: &Made) -> bool {
        let there = self.entry(&made.name).ok().flatten();
        there.is_some_and(|there| is_unchanged(&there, &made.id))
            && made
                .to
                .as_ref()
                .is_none_or(|to| self.leads_to(&made.name, to))
    }

    fn leads_to(&self, name: &std::ffi::OsStr, to: &Path) -> bool {
        use std::os::unix::ffi::OsStrExt;
        let found = rustix::fs::readlinkat(&self.folder, name, Vec::new());
        found.is_ok_and(|found| found.to_bytes() == to.as_os_str().as_bytes())
    }

    /// Makes `new` under a name nothing has; anything there is an error, a link too.
    fn make(&self, name: &std::ffi::OsStr, new: &New) -> std::io::Result<Made> {
        use rustix::fs::{Mode, OFlags, fstat, openat, symlinkat};
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;
        match new {
            New::Link(to) => {
                symlinkat(to, &self.folder, name)?;
                // A link can't be held open: it's known by where it leads, looked at at once.
                let id = self.entry(name)?.filter(|_| self.leads_to(name, to));
                Ok(Made {
                    name: name.to_owned(),
                    id: id.ok_or_else(changed)?,
                    to: Some(to.clone()),
                    _file: None,
                })
            }
            New::File(text, runs, mode) => {
                let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC;
                let fresh = Mode::from_raw_mode(if *runs { 0o777 } else { 0o666 });
                #[cfg(test)]
                tests::just_before_it_is_made();
                let mut file = fs::File::from(openat(&self.folder, name, flags, fresh)?);
                let written = file.write_all(text).and_then(|()| match mode {
                    Some(mode) => file.set_permissions(fs::Permissions::from_mode(*mode)),
                    None => Ok(()),
                });
                let made = Made {
                    name: name.to_owned(),
                    id: fstat(&file)?,
                    to: None,
                    _file: Some(file),
                };
                if let Err(e) = written {
                    self.unmake(&made);
                    return Err(e);
                }
                Ok(made)
            }
        }
    }

    /// Takes away what was made here, and nothing another put under its name or wrote in it.
    fn unmake(&self, made: &Made) {
        if self.is_ours(made) {
            let _ = self.remove(&made.name);
        }
    }

    fn rename(&self, from: &std::ffi::OsStr, to: &std::ffi::OsStr) -> std::io::Result<()> {
        Ok(rustix::fs::renameat(&self.folder, from, &self.folder, to)?)
    }

    fn remove(&self, name: &std::ffi::OsStr) -> std::io::Result<()> {
        let flags = rustix::fs::AtFlags::empty();
        Ok(rustix::fs::unlinkat(&self.folder, name, flags)?)
    }

    /// Takes the folders made on the way out again, those that are empty.
    fn close_made(&mut self) {
        for (above, name) in self.made.drain(..).rev() {
            let _ = rustix::fs::unlinkat(above, name, rustix::fs::AtFlags::REMOVEDIR);
        }
    }
}

/// The same by its path, looked at just before: there's no folder to hold open this way here.
#[cfg(not(unix))]
struct Place {
    root: PathBuf,
    path: PathBuf,
    folder: PathBuf,
    name: OsString,
}

/// A file made here, and what it was known by once it was written.
#[cfg(not(unix))]
struct Made {
    name: OsString,
    id: Option<Known>,
}

/// What a file is known by: its number on its volume where the system gives one, its size and
/// when it was last written.
#[cfg(not(unix))]
#[derive(Debug, PartialEq, Eq)]
struct Known {
    number: Option<[u32; 3]>,
    size: u64,
    written: Option<std::time::SystemTime>,
}

#[cfg(not(unix))]
fn known(file: &Path) -> std::io::Result<Option<Known>> {
    let found = match fs::symlink_metadata(file) {
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Ok(None);
        }
        found => found?,
    };
    #[cfg(windows)]
    let number = if found.is_file() {
        Some(number_of(&fs::File::open(file)?)?)
    } else {
        None
    };
    #[cfg(not(windows))]
    let number = None;
    Ok(Some(Known {
        number,
        size: found.len(),
        written: found.modified().ok(),
    }))
}

/// The number Windows knows a file by on its volume, and the volume's.
#[cfg(windows)]
fn number_of(file: &fs::File) -> std::io::Result<[u32; 3]> {
    use std::{mem::MaybeUninit, os::windows::io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut info = MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    // The handle is borrowed from the live File and the output has the API's exact layout.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    // A successful call initialized the output structure.
    let info = unsafe { info.assume_init() };
    Ok([
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
    ])
}

#[cfg(not(unix))]
impl Place {
    fn open(root: &Path, path: &Path, make: bool) -> std::io::Result<Self> {
        standing(root, path).map_err(std::io::Error::other)?;
        let name = path.file_name().ok_or(ErrorKind::InvalidInput)?.to_owned();
        let folder = root.join(path.parent().ok_or(ErrorKind::InvalidInput)?);
        if make {
            fs::create_dir_all(&folder)?;
        }
        Ok(Place {
            root: root.to_path_buf(),
            path: path.to_path_buf(),
            folder,
            name,
        })
    }

    fn is_still(&self, was: &OnDisk) -> std::io::Result<()> {
        let file = self.folder.join(&self.name);
        let before = known(&file)?;
        if on_disk(&file)? != *was {
            return Err(changed());
        }
        #[cfg(test)]
        tests::once_it_is_read();
        standing(&self.root, &self.path).map_err(std::io::Error::other)?;
        // One saved over it as it was read isn't the one read (codex-review).
        if known(&file)? != before {
            return Err(changed());
        }
        Ok(())
    }

    /// Whether what was made here still stands under its name, just as it was written.
    fn is_ours(&self, made: &Made) -> bool {
        let there = known(&self.folder.join(&made.name)).ok().flatten();
        there.is_some() && there == made.id
    }

    fn make(&self, name: &std::ffi::OsStr, new: &New) -> std::io::Result<Made> {
        use std::io::Write;
        let New::File(text, ..) = new else {
            return Err(std::io::Error::other("a link can't be made here"));
        };
        let path = self.folder.join(name);
        #[cfg(test)]
        tests::just_before_it_is_made();
        let mut file = fs::File::create_new(&path)?;
        // Asked of the file while it's held open: by its name, another put there would be taken
        // for the one made here (codex-review).
        #[cfg(windows)]
        let number = Some(number_of(&file)?);
        #[cfg(not(windows))]
        let number = None;
        let written = file.write_all(text);
        // Its time is only sure once it's closed.
        drop(file);
        #[cfg(test)]
        tests::once_it_is_made();
        let size = text.len() as u64;
        let ours = |id: &Known| id.number == number && (written.is_err() || id.size == size);
        let id = known(&path)?.filter(ours).ok_or_else(|| {
            let name = name.display();
            std::io::Error::other(format!(
                "{name}, made here, was changed meanwhile, and is left there"
            ))
        })?;
        let made = Made {
            name: name.to_owned(),
            id: Some(id),
        };
        if let Err(e) = written {
            self.unmake(&made);
            return Err(e);
        }
        Ok(made)
    }

    fn unmake(&self, made: &Made) {
        if self.is_ours(made) {
            let _ = self.remove(&made.name);
        }
    }

    fn rename(&self, from: &std::ffi::OsStr, to: &std::ffi::OsStr) -> std::io::Result<()> {
        fs::rename(self.folder.join(from), self.folder.join(to))
    }

    fn remove(&self, name: &std::ffi::OsStr) -> std::io::Result<()> {
        fs::remove_file(self.folder.join(name))
    }

    fn close_made(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::git;
    use crate::git::tests::{repo, throw_away};
    use crate::{commit, stage, status_entries, unstage};

    thread_local! {
        static BEFORE: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
        static LAST: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
        static READING: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
        static READ: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
        static MAKING: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
        #[cfg(not(unix))]
        static MADE: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
    }

    /// Runs what a test put between a Discard's look and its write.
    pub(super) fn just_before() {
        if let Some(change) = BEFORE.take() {
            change();
        }
    }

    /// Runs what a test put between opening a file's folder and the last look at the file in it.
    pub(super) fn just_before_the_last_look() {
        if let Some(change) = LAST.take() {
            change();
        }
    }

    /// Runs what a test put between opening a file and reading it.
    #[cfg(unix)]
    pub(super) fn as_it_is_read() {
        if let Some(change) = READING.take() {
            change();
        }
    }

    /// Runs what a test put once a file is written and before it's looked at by its name.
    #[cfg(not(unix))]
    pub(super) fn once_it_is_made() {
        if let Some(change) = MADE.take() {
            change();
        }
    }

    /// Runs what a test put between the last look and a file being made.
    pub(super) fn just_before_it_is_made() {
        if let Some(change) = MAKING.take() {
            change();
        }
    }

    /// Runs what a test put once a file is read and before it's looked at again.
    pub(super) fn once_it_is_read() {
        if let Some(change) = READ.take() {
            change();
        }
    }

    fn write(root: &Path, name: &str, text: &str) {
        fs::create_dir_all(root.join(name).parent().unwrap()).unwrap();
        fs::write(root.join(name), text).unwrap();
    }

    fn commit_all(root: &Path) {
        git(root, &["add", "-A", "."]).unwrap();
        git(root, &["commit", "-q", "-m", "all"]).unwrap();
    }

    fn index(root: &Path) -> String {
        git(root, &["ls-files", "-s"]).unwrap()
    }

    fn read(root: &Path, name: &str) -> Option<String> {
        fs::read_to_string(root.join(name)).ok()
    }

    fn one(name: &str) -> [PathBuf; 1] {
        [name.into()]
    }

    /// The change git status lists under `name`, as Source Control has it.
    fn entry(root: &Path, name: &str) -> Entry {
        let entries = status_entries(root);
        let found = entries.iter().find(|e| e.path == Path::new(name));
        found
            .unwrap_or_else(|| panic!("{name} in {entries:?}"))
            .clone()
    }

    /// A tracked file replaced by a folder: an action on the file alone never takes along what
    /// the folder holds, staged or not, and both chosen, as Stage All does, go together. The
    /// second case is a Discard asked of the file and answered once another client had staged
    /// the folder and written in it again (codex-review).
    #[test]
    fn a_file_that_became_a_folder_is_never_acted_on_with_what_the_folder_holds() {
        let dir = repo();
        let root = dir.path();
        write(root, "doc", "was\n");
        commit_all(root);
        fs::remove_file(root.join("doc")).unwrap();
        write(root, "doc/notes", "mine\n");
        let before = index(root);
        for alone in ["doc", "doc/notes"] {
            let why = stage(root, &one(alone)).unwrap_err();
            assert!(why.ends_with("use Stage All"), "{why}");
        }
        let why = throw_away(root, Path::new("doc"), false).unwrap_err();
        assert!(why.starts_with("doc is a folder now"), "{why}");
        assert_eq!(index(root), before);
        assert_eq!(read(root, "doc/notes").as_deref(), Some("mine\n"));
        let both = ["doc".into(), "doc/notes".into()];
        stage(root, &both).unwrap();
        let staged = index(root);
        assert!(
            staged.contains("doc/notes") && !staged.contains("\tdoc\n"),
            "{staged}"
        );
        write(root, "doc/notes", "mine, again\n");
        for alone in ["doc", "doc/notes"] {
            let why = unstage(root, &one(alone)).unwrap_err();
            assert!(why.ends_with("use Unstage All"), "{why}");
        }
        assert!(throw_away(root, Path::new("doc"), false).is_err());
        assert_eq!(index(root), staged);
        assert_eq!(read(root, "doc/notes").as_deref(), Some("mine, again\n"));
        unstage(root, &both).unwrap();
        assert_eq!(index(root), before);
        assert_eq!(read(root, "doc/notes").as_deref(), Some("mine, again\n"));
        // What the folder holds goes by itself, and then the file comes back.
        throw_away(root, Path::new("doc/notes"), true).unwrap();
        fs::remove_dir(root.join("doc")).unwrap();
        throw_away(root, Path::new("doc"), false).unwrap();
        assert_eq!(read(root, "doc").as_deref(), Some("was\n"));
    }

    /// The other way round: git would write the folder's file again over the new one.
    #[test]
    fn a_folder_that_became_a_file_is_never_written_over() {
        let dir = repo();
        let root = dir.path();
        write(root, "doc/notes", "was\n");
        write(root, "doc/more", "was\n");
        commit_all(root);
        fs::remove_dir_all(root.join("doc")).unwrap();
        write(root, "doc", "mine\n");
        let before = index(root);
        for alone in ["doc", "doc/notes"] {
            assert!(stage(root, &one(alone)).is_err(), "{alone}");
        }
        let why = throw_away(root, Path::new("doc/notes"), false).unwrap_err();
        assert!(why.starts_with("doc isn't a folder now"), "{why}");
        assert_eq!(index(root), before);
        assert_eq!(read(root, "doc").as_deref(), Some("mine\n"));
        let all = ["doc".into(), "doc/more".into(), "doc/notes".into()];
        stage(root, &all).unwrap();
        for alone in ["doc", "doc/notes"] {
            assert!(unstage(root, &one(alone)).is_err(), "{alone}");
        }
        unstage(root, &all).unwrap();
        assert_eq!(index(root), before);
        assert_eq!(read(root, "doc").as_deref(), Some("mine\n"));
    }

    /// A repository where a tracked file was is never staged as that file nor written over; a
    /// submodule git knows of is staged as before.
    #[test]
    fn a_repository_where_a_file_was_is_left_alone_and_a_submodule_is_staged() {
        let dir = repo();
        let root = dir.path();
        write(root, "doc", "was\n");
        commit_all(root);
        fs::remove_file(root.join("doc")).unwrap();
        let own = root.join("doc");
        fs::create_dir(&own).unwrap();
        git(&own, &["init", "-q"]).unwrap();
        git(&own, &["config", "user.email", "t@example.com"]).unwrap();
        git(&own, &["config", "user.name", "Tester"]).unwrap();
        write(&own, "inside", "mine\n");
        commit_all(&own);
        let before = index(root);
        assert!(stage(root, &one("doc")).is_err());
        assert!(throw_away(root, Path::new("doc"), false).is_err());
        assert_eq!(index(root), before);
        assert_eq!(read(root, "doc/inside").as_deref(), Some("mine\n"));
        // As a submodule: its new commit is what's staged, and Discard touches no file in it.
        git(root, &["rm", "-q", "--cached", "doc"]).unwrap();
        stage(root, &one("doc")).unwrap();
        assert!(index(root).contains("160000"));
        git(root, &["commit", "-q", "-m", "submodule"]).unwrap();
        write(&own, "inside", "more\n");
        commit_all(&own);
        let head = git(&own, &["rev-parse", "HEAD"]).unwrap();
        assert!(throw_away(root, Path::new("doc"), false).is_err());
        stage(root, &one("doc")).unwrap();
        assert!(index(root).contains(head.trim()));
        assert_eq!(read(root, "doc/inside").as_deref(), Some("more\n"));
    }

    /// Discard does what was asked about or nothing: anything different since, in the file or
    /// in what's staged of it, and it's left as it is.
    #[test]
    fn a_discard_of_what_changed_since_the_question_does_nothing() {
        let changes: [&dyn Fn(&Path); 4] = [
            &|root| write(root, "f.txt", "now, and more\n"),
            &|root| fs::remove_file(root.join("f.txt")).unwrap(),
            &|root| stage(root, &one("f.txt")).unwrap(),
            &|root| {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let mode = fs::Permissions::from_mode(0o755);
                    fs::set_permissions(root.join("f.txt"), mode).unwrap();
                }
                #[cfg(not(unix))]
                write(root, "f.txt", "other\n");
            },
        ];
        for tracked in [true, false] {
            for change in changes {
                let dir = repo();
                let root = dir.path();
                if tracked {
                    write(root, "f.txt", "was\n");
                    commit_all(root);
                }
                write(root, "f.txt", "now\n");
                let asked = ask_discard(root, &entry(root, "f.txt")).unwrap();
                change(root);
                let (text, staged) = (read(root, "f.txt"), index(root));
                let why = discard(root, &asked).unwrap_err().why;
                assert_eq!(why, "f.txt changed since you were asked: look again");
                assert_eq!((read(root, "f.txt"), index(root)), (text, staged));
            }
        }
    }

    /// A rename, by its new name and its old one, as git finds it on disk and as `git mv`
    /// leaves it, with names git would read as something else.
    const RENAMES: [(&str, &str); 4] = [
        ("old.txt", "new.txt"),
        ("a", "sub/page[1].txt"),
        ("my notes.txt", "x -> y.txt"),
        ("doc", "doc/notes"),
    ];

    fn renamed(old: &str, new: &str, staged: bool) -> Option<tempfile::TempDir> {
        let dir = repo();
        let root = dir.path();
        write(root, old, "a line to know it by\nand another\n");
        commit_all(root);
        fs::rename(root.join(old), root.join("aside")).unwrap();
        fs::create_dir_all(root.join(new).parent().unwrap()).unwrap();
        // Windows has no such name.
        fs::rename(root.join("aside"), root.join(new)).ok()?;
        if staged {
            git(root, &["add", "-A", "."]).unwrap();
        } else {
            git_on(root, &["add", "-N", "--"], &[literal(Path::new(new))]).unwrap();
        }
        Some(dir)
    }

    /// Staged, taken back and committed, a rename is one thing: the old name goes as the new one
    /// comes. By the new name alone it was committed as a copy, or left the old one's removal
    /// staged for the next commit (codex-review).
    #[test]
    fn a_rename_is_staged_taken_back_and_committed_with_both_its_names() {
        for (old, new) in RENAMES {
            for by_mv in [false, true] {
                // Marked as new alone, doc/notes takes doc out of the index: that's no rename.
                let under = Path::new(new).starts_with(old);
                if under && !by_mv {
                    continue;
                }
                let Some(dir) = renamed(old, new, by_mv) else {
                    continue;
                };
                let root = dir.path();
                let was = git(root, &["ls-tree", "-r", "HEAD"]).unwrap();
                let found = entry(root, new);
                assert_eq!(found.renamed_from(by_mv), Some(Path::new(old)));
                if !by_mv {
                    stage(root, &found.files(false)).unwrap();
                }
                let found = entry(root, new);
                assert_eq!((found.index, found.worktree), ('R', ' '), "{old}");
                unstage(root, &found.files(true)).unwrap();
                let tree = git(root, &["write-tree"]).unwrap();
                let tree = git(root, &["ls-tree", "-r", tree.trim()]).unwrap();
                assert_eq!(tree, was, "nothing of it is left staged");
                if under {
                    stage(root, &found.files(true)).unwrap();
                } else {
                    git_on(root, &["add", "-N", "--"], &[literal(Path::new(new))]).unwrap();
                    stage(root, &entry(root, new).files(false)).unwrap();
                }
                commit(root, "Renamed").unwrap();
                let args = ["show", "--format=", "--name-status", "-z", "-M", "HEAD"];
                let said = git(root, &args).unwrap();
                assert_eq!(said, format!("R100\0{old}\0{new}\0"));
                assert!(status_entries(root).is_empty());
            }
        }
    }

    /// Of a copy, what it was copied from isn't touched.
    #[test]
    fn a_copy_is_staged_and_taken_back_without_what_it_was_copied_from() {
        let dir = repo();
        let root = dir.path();
        git(root, &["config", "status.renames", "copies"]).unwrap();
        let text = "a line to know it by\nand another\n";
        write(root, "a", text);
        commit_all(root);
        write(root, "a", &format!("{text}more\n"));
        write(root, "b", text);
        git(root, &["add", "-A"]).unwrap();
        let found = entry(root, "b");
        assert_eq!(
            (found.index, found.old.as_deref()),
            ('C', Some(Path::new("a")))
        );
        assert_eq!(found.files(true), one("b"));
        unstage(root, &found.files(true)).unwrap();
        let entries = status_entries(root);
        let said: Vec<_> = entries.iter().map(|e| (e.index, e.worktree)).collect();
        assert_eq!(said, [('M', ' '), ('?', '?')]);
    }

    /// Discard of a rename git was only told of is refused and touches nothing: two files and the
    /// index can't be changed as one. Staged and unstaged, as it says, each goes by itself.
    #[test]
    fn a_rename_isnt_discarded_and_it_says_how_to() {
        for (old, new) in &RENAMES[..3] {
            let Some(dir) = renamed(old, new, false) else {
                continue;
            };
            let root = dir.path();
            let (text, before) = (read(root, new), index(root));
            let renamed = entry(root, new);
            let why = ask_discard(root, &renamed).unwrap_err();
            assert_eq!(
                why,
                "Stage and unstage this rename, then discard each file by itself"
            );
            assert_eq!((read(root, old), read(root, new)), (None, text.clone()));
            assert_eq!(index(root), before);
            stage(root, &renamed.files(false)).unwrap();
            unstage(root, &entry(root, new).files(true)).unwrap();
            throw_away(root, Path::new(new), true).unwrap();
            throw_away(root, Path::new(old), false).unwrap();
            assert_eq!((read(root, old), read(root, new)), (text, None));
            assert!(status_entries(root).is_empty());
        }
    }

    /// A new file git was only told of goes as one it wasn't: git would leave it, emptied.
    #[test]
    fn a_new_file_meant_to_be_added_is_discarded_whole() {
        let dir = repo();
        let root = dir.path();
        write(root, "new.txt", "x\n");
        git(root, &["add", "-N", "new.txt"]).unwrap();
        let asked = ask_discard(root, &entry(root, "new.txt")).unwrap();
        assert!(asked.deletes(), "the question says so");
        discard(root, &asked).unwrap();
        assert_eq!(read(root, "new.txt"), None);
        assert!(status_entries(root).is_empty());
    }

    /// A folder that became a link since: what it leads to is never written or taken away.
    #[cfg(unix)]
    #[test]
    fn discarding_never_goes_through_a_link_where_a_folder_was() {
        for tracked in [true, false] {
            let dir = repo();
            let root = dir.path();
            let outside = tempfile::tempdir().unwrap();
            write(outside.path(), "f", "outside\n");
            write(root, "sub/f", "was\n");
            if tracked {
                commit_all(root);
                write(root, "sub/f", "now\n");
            }
            let asked = ask_discard(root, &entry(root, "sub/f")).unwrap();
            fs::remove_dir_all(root.join("sub")).unwrap();
            std::os::unix::fs::symlink(outside.path(), root.join("sub")).unwrap();
            assert!(discard(root, &asked).is_err());
            assert!(root.join("sub").is_symlink());
            assert_eq!(read(outside.path(), "f").as_deref(), Some("outside\n"));
        }
    }

    /// What comes in a Discard's way after its last look stays whole, and the Discard fails
    /// instead: another file, or a link, in the file's place, a folder there, or a file or a link
    /// where its folder is. What a link leads to stays too, be it just the file that was asked
    /// about, or none, where one would be made.
    #[test]
    fn what_comes_in_the_way_of_a_discard_after_its_last_look_stays() {
        let mut ways = vec![("own", false), ("folder", false), ("file", false)];
        if cfg!(unix) {
            ways.extend([("link", false), ("link", true)]);
            ways.extend([("own link", false), ("own link", true)]);
        }
        for (kind, alike) in ways {
            // Changed, gone from the disk, and new.
            for (tracked, there) in [(true, true), (true, false), (false, true)] {
                let dir = repo();
                let root = dir.path().to_path_buf();
                write(&root, "sub/f", "was\n");
                if tracked {
                    commit_all(&root);
                    write(&root, "sub/f", "now\n");
                    if !there {
                        fs::remove_file(root.join("sub/f")).unwrap();
                    }
                }
                let outside = tempfile::tempdir().unwrap();
                let held = if alike {
                    read(&root, "sub/f")
                } else {
                    Some("outside\n".to_string())
                };
                if let Some(text) = &held {
                    write(outside.path(), "f", text);
                }
                let asked = ask_discard(&root, &entry(&root, "sub/f")).unwrap();
                let (at, to) = (root.clone(), outside.path().to_path_buf());
                BEFORE.set(Some(Box::new(move || {
                    let _ = fs::remove_dir_all(at.join("sub"));
                    match kind {
                        "own" => write(&at, "sub/f", "mine\n"),
                        "folder" => write(&at, "sub/f/n", "mine\n"),
                        "file" => write(&at, "sub", "mine\n"),
                        _ => {
                            #[cfg(unix)]
                            if kind == "link" {
                                std::os::unix::fs::symlink(&to, at.join("sub")).unwrap();
                            } else {
                                fs::create_dir(at.join("sub")).unwrap();
                                std::os::unix::fs::symlink(to.join("f"), at.join("sub/f")).unwrap();
                            }
                            #[cfg(not(unix))]
                            let _ = &to;
                        }
                    }
                })));
                let said = format!("{kind} {alike} {tracked} {there}");
                assert!(discard(&root, &asked).is_err(), "{said}");
                let mine = Some("mine\n");
                match kind {
                    "own" => assert_eq!(read(&root, "sub/f").as_deref(), mine, "{said}"),
                    "folder" => assert_eq!(read(&root, "sub/f/n").as_deref(), mine, "{said}"),
                    "file" => assert_eq!(read(&root, "sub").as_deref(), mine, "{said}"),
                    "link" => assert!(root.join("sub").is_symlink(), "{said}"),
                    _ => assert!(root.join("sub/f").is_symlink(), "{said}"),
                }
                assert_eq!(read(outside.path(), "f"), held, "{said}");
            }
        }
    }

    /// A file listed as new, staged from outside and written in again: a Discard pressed on the
    /// old row asks nothing, and one asked about before that does nothing, in every column.
    #[test]
    fn a_discard_from_an_old_list_is_refused() {
        for told in [false, true] {
            let dir = repo();
            let root = dir.path();
            write(root, "f.txt", "one\n");
            if told {
                git(root, &["add", "-N", "f.txt"]).unwrap();
            }
            let listed = entry(root, "f.txt");
            stage(root, &one("f.txt")).unwrap();
            write(root, "f.txt", "two\n");
            let staged = index(root);
            let why = ask_discard(root, &listed).unwrap_err();
            assert_eq!(why, "f.txt changed since it was listed: look again");
            assert_eq!(read(root, "f.txt").as_deref(), Some("two\n"));
            assert_eq!(index(root), staged);
        }
        // A rename no longer one: its old name is back, as another file.
        let dir = renamed("old.txt", "new.txt", false).unwrap();
        let root = dir.path();
        let listed = entry(root, "new.txt");
        write(root, "old.txt", "another\n");
        assert!(ask_discard(root, &listed).is_err());
        assert!(read(root, "new.txt").is_some());
    }

    /// Another git at work holds the index: a file written again as staged needs none of it. One
    /// only meant to be added is deleted, as asked, and it says git still lists its name; so it
    /// does where another git staged it as it went, and what's staged stays (codex-review).
    #[test]
    fn a_discard_whose_index_step_fails_says_what_is_left_of_it() {
        let dir = repo();
        let root = dir.path();
        write(root, "f.txt", "was\n");
        commit_all(root);
        write(root, "f.txt", "now\n");
        write(root, "new.txt", "new\n");
        git(root, &["add", "-N", "new.txt"]).unwrap();
        let asked = |name: &str| ask_discard(root, &entry(root, name)).unwrap();
        let (tracked, new) = (asked("f.txt"), asked("new.txt"));
        let before = index(root);
        fs::write(root.join(".git/index.lock"), "").unwrap();
        discard(root, &tracked).unwrap();
        assert_eq!(read(root, "f.txt").as_deref(), Some("was\n"));
        let said = discard(root, &new).unwrap_err().to_string();
        let still = "new.txt is deleted, but its name wasn't taken out of git's index: ";
        assert_eq!(said, format!("{still}git is busy here: try again"));
        assert_eq!((read(root, "new.txt"), index(root)), (None, before));
        // Staged by another meanwhile, in a folder under the repository's top too.
        for sub in ["", "deep \u{f6}"] {
            for text in ["new\n", "other\n"] {
                let dir = repo();
                let root = dir.path().join(sub);
                write(&root, "b [1]", "new\n");
                let name = [literal(Path::new("b [1]"))];
                git_on(&root, &["add", "-N", "--"], &name).unwrap();
                let asked = ask_discard(&root, &entry(&root, "b [1]")).unwrap();
                let at = root.clone();
                BEFORE.set(Some(Box::new(move || {
                    write(&at, "b [1]", text);
                    git_on(&at, &["add", "--"], &name).unwrap();
                    write(&at, "b [1]", "new\n");
                })));
                let said = discard(&root, &asked).unwrap_err().to_string();
                let still = "b [1] is deleted, but its name wasn't taken out of git's index: ";
                assert_eq!(
                    said,
                    format!("{still}b [1] was staged meanwhile: look again")
                );
                let staged = crate::git::at("", Path::new("b [1]"));
                let staged = git_on(&root, &["show"], &[staged]).unwrap();
                assert_eq!(staged, text.as_bytes());
            }
        }
    }

    /// Another git took the name out as its file was discarded: there's nothing left to say.
    #[test]
    fn a_discard_whose_name_was_taken_out_already_is_done() {
        let dir = repo();
        let root = dir.path().to_path_buf();
        write(&root, "b", "new\n");
        let before = index(&root);
        git(&root, &["add", "-N", "b"]).unwrap();
        let asked = ask_discard(&root, &entry(&root, "b")).unwrap();
        let at = root.clone();
        LAST.set(Some(Box::new(move || {
            git(&at, &["rm", "-q", "--cached", "b"]).unwrap();
        })));
        discard(&root, &asked).unwrap();
        assert_eq!((read(&root, "b"), index(&root)), (None, before));
    }

    /// A new file only meant to be added that's a folder with new work in it by the last look, or
    /// gone: nothing of the folder is taken away, or added to the index, ignored files or others.
    #[test]
    fn a_discard_never_adds_what_took_the_files_place() {
        for folder in [true, false] {
            let dir = repo();
            let root = dir.path();
            write(root, ".gitignore", "*.log\n");
            write(root, "b", "new\n");
            git(root, &["add", "-N", "b"]).unwrap();
            let (asked, before) = (ask_discard(root, &entry(root, "b")).unwrap(), index(root));
            let at = root.to_path_buf();
            LAST.set(Some(Box::new(move || {
                fs::remove_file(at.join("b")).unwrap();
                if folder {
                    write(&at, "b/work", "mine\n");
                    write(&at, "b/own.log", "mine\n");
                }
            })));
            let said = discard(root, &asked).unwrap_err().to_string();
            assert_eq!(said, "Discarded nothing: b: it changed meanwhile");
            assert_eq!(index(root), before);
            assert_eq!(read(root, "b/work").is_some(), folder);
            assert_eq!(read(root, "b/own.log").is_some(), folder);
        }
    }

    /// Where git can't give what's staged, for a filter that fails, the file stays.
    #[cfg(unix)]
    #[test]
    fn a_discard_git_has_no_text_for_leaves_the_file() {
        let dir = repo();
        let root = dir.path();
        write(root, "sub/f.bin", "was\n");
        commit_all(root);
        write(root, "sub/f.bin", "now\n");
        write(root, ".gitattributes", "*.bin filter=gone\n");
        git(root, &["config", "filter.gone.clean", "cat"]).unwrap();
        git(root, &["config", "filter.gone.smudge", "false"]).unwrap();
        git(root, &["config", "filter.gone.required", "true"]).unwrap();
        let asked = ask_discard(root, &entry(root, "sub/f.bin")).unwrap();
        let why = discard(root, &asked).unwrap_err().why;
        assert_eq!(why, "Git can't give sub/f.bin as it's staged");
        assert_eq!(read(root, "sub/f.bin").as_deref(), Some("now\n"));
        // As a checkout writes it: through the filter, and with its line endings.
        git(root, &["config", "filter.gone.smudge", "tr a-z A-Z"]).unwrap();
        discard(root, &asked).unwrap();
        assert_eq!(read(root, "sub/f.bin").as_deref(), Some("WAS\n"));
        write(root, ".gitattributes", "*.bin text eol=crlf\n");
        write(root, "sub/f.bin", "again\n");
        throw_away(root, Path::new("sub/f.bin"), false).unwrap();
        assert_eq!(read(root, "sub/f.bin").as_deref(), Some("was\r\n"));
    }

    /// A link that leads to `file/` and one that leads to `file` are two: changed from one to the
    /// other as the question stood, it stays.
    #[cfg(unix)]
    #[test]
    fn a_link_changed_by_a_slash_alone_since_the_question_stays() {
        use std::os::unix::fs::symlink;
        let dir = repo();
        let root = dir.path();
        symlink("file/", root.join("link")).unwrap();
        let asked = ask_discard(root, &entry(root, "link")).unwrap();
        fs::remove_file(root.join("link")).unwrap();
        symlink("file", root.join("link")).unwrap();
        assert!(discard(root, &asked).is_err());
        let to = fs::read_link(root.join("link")).unwrap();
        assert_eq!(to.as_os_str(), "file");
        // Tracked, it comes back to the byte.
        fs::remove_file(root.join("link")).unwrap();
        symlink("file/", root.join("link")).unwrap();
        commit_all(root);
        fs::remove_file(root.join("link")).unwrap();
        symlink("file", root.join("link")).unwrap();
        throw_away(root, Path::new("link"), false).unwrap();
        let to = fs::read_link(root.join("link")).unwrap();
        assert_eq!(to.as_os_str(), "file/");
    }

    /// The files Cellix wrote beside another and never gave its name.
    fn scratch_in(folder: &Path) -> Vec<PathBuf> {
        let names = fs::read_dir(folder).unwrap().map(|f| f.unwrap().path());
        let ours = |path: &PathBuf| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            name.starts_with(".cellix-")
        };
        names.filter(ours).collect()
    }

    /// A file written in as its own text was on its way stays, and what was written beside it is
    /// taken away again; another's file under that name isn't.
    #[test]
    fn a_file_written_in_as_its_discard_runs_stays() {
        for taken in [false, true] {
            let dir = repo();
            let root = dir.path().to_path_buf();
            write(&root, "kept", "was\n");
            commit_all(&root);
            write(&root, "kept", "now\n");
            let asked = ask_discard(&root, &entry(&root, "kept")).unwrap();
            let at = root.clone();
            LAST.set(Some(Box::new(move || {
                write(&at, "kept", "late\n");
                if taken {
                    let [ours] = &scratch_in(&at)[..] else {
                        panic!("one file beside it");
                    };
                    fs::remove_file(ours).unwrap();
                    fs::write(ours, "another's\n").unwrap();
                }
            })));
            assert!(discard(&root, &asked).is_err());
            assert_eq!(read(&root, "kept").as_deref(), Some("late\n"));
            assert_eq!(scratch_in(&root).len(), usize::from(taken));
        }
    }

    /// A file saved while it's read for the last look, over the old one or in it, was read as it
    /// was before: the save stays, whether an undo or Discard was at it (codex-review).
    #[test]
    fn a_file_saved_as_it_is_compared_stays() {
        for way in ["write", "remove", "discard"] {
            for (opened, over) in [(true, true), (false, true), (false, false)] {
                if opened && !cfg!(unix) {
                    continue;
                }
                let dir = repo();
                let root = dir.path().to_path_buf();
                write(&root, "keep", "x\n");
                if way != "remove" {
                    write(&root, "f", "was\n");
                }
                commit_all(&root);
                let first = crate::checkpoint(&root, "First").unwrap();
                write(&root, "f", "now\n");
                let asked =
                    (way == "discard").then(|| ask_discard(&root, &entry(&root, "f")).unwrap());
                let at = root.clone();
                let save: Box<dyn FnOnce()> = Box::new(move || {
                    if over {
                        write(&at, "new", "saved\n");
                        fs::rename(at.join("new"), at.join("f")).unwrap();
                    } else {
                        write(&at, "f", "saved\n");
                    }
                });
                if opened {
                    READING.set(Some(save));
                } else {
                    READ.set(Some(save));
                }
                let said = match &asked {
                    Some(asked) => discard(&root, asked).unwrap_err().to_string(),
                    None => crate::restore(&root, &first.commit).unwrap_err(),
                };
                assert!(said.ends_with("it changed meanwhile"), "{way}: {said}");
                assert_eq!(read(&root, "f").as_deref(), Some("saved\n"), "{way}");
                assert!(scratch_in(&root).is_empty(), "{way}");
            }
        }
    }

    /// Another's file put in the place of one just made, before that's first looked at by its name,
    /// isn't taken for it: it's neither put in a document's place nor taken away (codex-review).
    #[cfg(not(unix))]
    #[test]
    fn a_file_put_in_place_of_one_just_made_stays() {
        for there in [true, false] {
            let dir = repo();
            let root = dir.path().to_path_buf();
            write(&root, "keep", "x\n");
            write(&root, "f", "was");
            commit_all(&root);
            if there {
                write(&root, "f", "now\n");
            } else {
                fs::remove_file(root.join("f")).unwrap();
            }
            let asked = ask_discard(&root, &entry(&root, "f")).unwrap();
            let at = root.clone();
            MADE.set(Some(Box::new(move || {
                let made = if there {
                    scratch_in(&at).pop().unwrap()
                } else {
                    at.join("f")
                };
                // As long as what was written, with no line end git could change: only its number
                // tells it apart.
                write(&at, "new", "new");
                fs::rename(at.join("new"), made).unwrap();
            })));
            let said = discard(&root, &asked).unwrap_err().to_string();
            assert!(
                said.ends_with("changed meanwhile, and is left there"),
                "{said}"
            );
            if there {
                assert_eq!(read(&root, "f").as_deref(), Some("now\n"));
                let left = scratch_in(&root).pop().unwrap();
                assert_eq!(fs::read_to_string(left).unwrap(), "new");
            } else {
                assert_eq!(read(&root, "f").as_deref(), Some("new"));
            }
        }
    }

    /// A file that comes where none was after even the last look isn't written over.
    #[test]
    fn a_file_that_comes_after_the_last_look_stays() {
        let dir = repo();
        let root = dir.path().to_path_buf();
        write(&root, "f", "was\n");
        commit_all(&root);
        fs::remove_file(root.join("f")).unwrap();
        let asked = ask_discard(&root, &entry(&root, "f")).unwrap();
        let at = root.clone();
        MAKING.set(Some(Box::new(move || write(&at, "f", "new\n"))));
        discard(&root, &asked).unwrap_err();
        assert_eq!(read(&root, "f").as_deref(), Some("new\n"));
    }

    /// Folders made for a file that then isn't made are taken away again, and one another moved
    /// meanwhile stays where it is.
    #[cfg(unix)]
    #[test]
    fn folders_made_for_a_file_that_isnt_go_again() {
        let dir = repo();
        let root = dir.path().to_path_buf();
        write(&root, "a/b/f", "was\n");
        commit_all(&root);
        fs::remove_dir_all(root.join("a")).unwrap();
        let asked = ask_discard(&root, &entry(&root, "a/b/f")).unwrap();
        let at = root.clone();
        LAST.set(Some(Box::new(move || {
            fs::rename(at.join("a/b"), at.join("moved")).unwrap();
        })));
        let said = discard(&root, &asked).unwrap_err().to_string();
        assert!(said.ends_with("its folder was moved"), "{said}");
        assert!(!root.join("a").exists() && root.join("moved").is_dir());
    }

    /// Another's file or link under the name of what was written beside a file, or text written
    /// in that, is never put in the file's place, nor taken away (codex-review).
    #[test]
    fn what_took_the_scratch_files_place_is_never_put_in() {
        for (link, way) in [(false, "taken"), (false, "written"), (true, "taken")] {
            if link && !cfg!(unix) {
                continue;
            }
            let dir = repo();
            let root = dir.path().to_path_buf();
            write(&root, "f", "was\n");
            #[cfg(unix)]
            if link {
                fs::remove_file(root.join("f")).unwrap();
                std::os::unix::fs::symlink("there", root.join("f")).unwrap();
            }
            commit_all(&root);
            fs::remove_file(root.join("f")).unwrap();
            write(&root, "f", "now\n");
            let asked = ask_discard(&root, &entry(&root, "f")).unwrap();
            let at = root.clone();
            LAST.set(Some(Box::new(move || {
                let [ours] = &scratch_in(&at)[..] else {
                    panic!("one file beside it");
                };
                if way == "taken" {
                    fs::remove_file(ours).unwrap();
                }
                fs::write(ours, "another's\n").unwrap();
            })));
            let said = discard(&root, &asked).unwrap_err().to_string();
            assert!(
                said.ends_with("was changed meanwhile, and is left there"),
                "{said}"
            );
            assert_eq!(read(&root, "f").as_deref(), Some("now\n"));
            let [left] = &scratch_in(&root)[..] else {
                panic!("it's left there");
            };
            assert_eq!(fs::read_to_string(left).unwrap(), "another's\n");
        }
    }

    /// The file's folder moved away between opening it and the last look, with a copy of the file
    /// put where it was: neither the one moved, written in since or not, nor the copy is changed,
    /// by an undo or by Discard (codex-review).
    #[cfg(unix)]
    #[test]
    fn a_folder_moved_as_its_file_is_changed_keeps_the_file() {
        for way in ["write", "remove", "make", "discard"] {
            for text in ["now\n", "later\n"] {
                let dir = repo();
                let root = dir.path().to_path_buf();
                write(&root, "s/keep", "x\n");
                if way != "remove" {
                    write(&root, "s/f", "was\n");
                }
                commit_all(&root);
                let first = crate::checkpoint(&root, "First").unwrap();
                write(&root, "s/f", "now\n");
                if way == "make" {
                    fs::remove_file(root.join("s/f")).unwrap();
                }
                let asked = (way == "discard").then(|| {
                    let entry = entry(&root, "s/f");
                    ask_discard(&root, &entry).unwrap()
                });
                let at = root.clone();
                LAST.set(Some(Box::new(move || {
                    fs::rename(at.join("s"), at.join("saved")).unwrap();
                    fs::create_dir(at.join("s")).unwrap();
                    if way != "make" {
                        write(&at, "s/f", "now\n");
                        write(&at, "saved/f", text);
                    }
                })));
                let said = match &asked {
                    Some(asked) => discard(&root, asked).unwrap_err().to_string(),
                    None => crate::restore(&root, &first.commit).unwrap_err(),
                };
                let why = if text == "now\n" || way == "make" {
                    "its folder was moved"
                } else {
                    "it changed meanwhile"
                };
                assert!(said.ends_with(why), "{way} {text}: {said}");
                let there = |text: &str| (way != "make").then(|| text.to_string());
                assert_eq!(read(&root, "saved/f"), there(text), "{way}");
                assert_eq!(read(&root, "s/f"), there("now\n"), "{way}");
                assert!(scratch_in(&root.join("saved")).is_empty(), "{way}");
            }
        }
    }

    /// Discard gives back what a checkout would, a script that can be run and a link too.
    #[cfg(unix)]
    #[test]
    fn a_discard_gives_back_a_script_and_a_link_as_they_were() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = repo();
        let root = dir.path();
        write(root, "run.sh", "was\n");
        fs::set_permissions(root.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
        symlink("run.sh", root.join("link")).unwrap();
        commit_all(root);
        for gone in [false, true] {
            for name in ["run.sh", "link"] {
                fs::remove_file(root.join(name)).unwrap();
            }
            if !gone {
                symlink("elsewhere", root.join("run.sh")).unwrap();
                write(root, "link", "a file now\n");
            }
            throw_away(root, Path::new("run.sh"), false).unwrap();
            throw_away(root, Path::new("link"), false).unwrap();
            assert_eq!(
                fs::read_link(root.join("link")).unwrap(),
                Path::new("run.sh")
            );
            let found = fs::symlink_metadata(root.join("run.sh")).unwrap();
            assert!(found.is_file() && found.permissions().mode() & 0o100 != 0);
            assert!(status_entries(root).is_empty());
        }
    }

    /// A tracked file that's a link to another document now: undoing puts the file in the
    /// link's place, and the document it led to is never written (codex-review).
    #[cfg(unix)]
    #[test]
    fn undoing_never_writes_through_a_link_where_a_file_was() {
        use std::os::unix::fs::symlink;
        let outside = tempfile::tempdir().unwrap();
        for whole in [true, false] {
            for same_text in [true, false] {
                let dir = repo();
                let root = dir.path();
                let own = outside.path().join("own.txt");
                fs::write(&own, if same_text { "now\n" } else { "own\n" }).unwrap();
                let text = fs::read_to_string(&own).unwrap();
                write(root, "a.txt", "was\n");
                let first = crate::checkpoint(root, "First").unwrap();
                write(root, "a.txt", "now\n");
                let second = crate::checkpoint(root, "Second").unwrap();
                fs::remove_file(root.join("a.txt")).unwrap();
                symlink(&own, root.join("a.txt")).unwrap();
                if whole {
                    crate::restore(root, &first.commit).unwrap();
                    assert!(!root.join("a.txt").is_symlink());
                    assert_eq!(read(root, "a.txt").as_deref(), Some("was\n"));
                } else {
                    // The link came after the turn: it's later work, and stays.
                    let undone = crate::undo_turn(root, &first.commit, Some(&second.commit));
                    let left = undone.unwrap().left;
                    assert_eq!(left[0].path, Path::new("a.txt"));
                    assert_eq!(left[0].why, "it's a link now");
                    assert!(root.join("a.txt").is_symlink());
                    // Made by the turn itself, it goes with it.
                    let undone = crate::undo_turn(root, &second.commit, None).unwrap();
                    assert_eq!((undone.files, undone.left.len()), (1, 0));
                    assert_eq!(read(root, "a.txt").as_deref(), Some("now\n"));
                    assert!(!root.join("a.txt").is_symlink());
                }
                assert_eq!(fs::read_to_string(&own).unwrap(), text);
            }
        }
    }

    /// Undoing keeps a file's own mode, gives a script made again its own, and leaves a file
    /// that mustn't be written.
    #[cfg(unix)]
    #[test]
    fn undoing_keeps_modes_and_leaves_a_file_that_is_read_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = repo();
        let root = dir.path();
        let set = |name: &str, mode| {
            fs::set_permissions(root.join(name), fs::Permissions::from_mode(mode)).unwrap();
        };
        let mode = |name: &str| fs::metadata(root.join(name)).unwrap().permissions().mode() & 0o777;
        write(root, "own.txt", "was\n");
        set("own.txt", 0o600);
        write(root, "run.sh", "was\n");
        set("run.sh", 0o755);
        let first = crate::checkpoint(root, "First").unwrap();
        write(root, "own.txt", "now\n");
        fs::remove_file(root.join("run.sh")).unwrap();
        let undone = crate::undo_turn(root, &first.commit, None).unwrap();
        assert_eq!(undone.files, 2);
        assert_eq!(mode("own.txt"), 0o600);
        assert!(mode("run.sh") & 0o100 != 0);
        write(root, "own.txt", "now\n");
        set("own.txt", 0o400);
        assert!(crate::restore(root, &first.commit).is_err());
        let undone = crate::undo_turn(root, &first.commit, None).unwrap();
        let left: Vec<_> = undone.left.iter().map(|l| (&*l.path, &*l.why)).collect();
        assert_eq!(left, [(Path::new("own.txt"), "it's read-only")]);
        assert_eq!(read(root, "own.txt").as_deref(), Some("now\n"));
    }

    /// What stands where an undo would write or remove, and the point to redo doesn't hold as it
    /// stands, for being large, ignored or kept by git in another form, is never written over:
    /// going back to a point does nothing, and undoing one turn leaves that file (codex-review).
    #[test]
    fn undoing_never_takes_what_the_point_to_redo_doesnt_hold() {
        for kind in ["large", "ignored", "mixed endings", "filtered"] {
            let dir = repo();
            let root = dir.path();
            write(root, "a.txt", "was\n");
            write(root, "f", "small\n");
            let first = crate::checkpoint(root, "First").unwrap();
            write(root, "a.txt", "now\n");
            fs::remove_file(root.join("f")).unwrap();
            let second = crate::checkpoint(root, "Second").unwrap();
            let why = match kind {
                "large" => {
                    let file = fs::File::create(root.join("f")).unwrap();
                    file.set_len(crate::history::LARGEST_UNTRACKED + 1).unwrap();
                    "it isn't in the point to redo, being too large or ignored"
                }
                "ignored" => {
                    write(root, "f", "mine\n");
                    write(root, ".git/info/exclude", "f\n");
                    "it isn't in the point to redo, being too large or ignored"
                }
                "mixed endings" => {
                    // Each as git writes it out has one kind: these two wouldn't come back.
                    write(root, ".git/info/attributes", "f text eol=crlf\n");
                    write(root, "f", "mine\r\nand mine\n");
                    "the point to redo doesn't hold it as it stands"
                }
                _ => {
                    write(root, ".git/info/attributes", "f filter=secrets\n");
                    git(
                        root,
                        &["config", "filter.secrets.clean", "sed s/key/hidden/"],
                    )
                    .unwrap();
                    write(root, "f", "key\n");
                    "git filters it (secrets), so the point to redo doesn't hold the file itself"
                }
            };
            let before = on_disk(&root.join("f")).unwrap();
            let refused = crate::restore(root, &first.commit).unwrap_err();
            // Put aside, a file git filters would be no better: what's kept of it isn't it either.
            let way = if kind == "filtered" {
                ""
            } else {
                ": put it aside, then undo again"
            };
            assert_eq!(refused, format!("f: {why}{way}"));
            assert_eq!(read(root, "a.txt").as_deref(), Some("now\n"), "{kind}");
            let undone = crate::undo_turn(root, &first.commit, Some(&second.commit)).unwrap();
            assert_eq!(undone.files, 1, "{kind}");
            let left: Vec<_> = undone.left.iter().map(|l| (&*l.path, &*l.why)).collect();
            assert_eq!(left, [(Path::new("f"), why)], "{kind}");
            assert_eq!(on_disk(&root.join("f")).unwrap(), before, "{kind}");
            // One that already is as it was needs nothing, whatever the point holds.
            if kind == "ignored" {
                write(root, "f", "small\n");
                write(root, "a.txt", "now\n");
                assert_eq!(crate::restore(root, &first.commit), Ok(1));
            }
        }
    }

    /// A file git keeps in another form than it writes out, by its line endings or its encoding,
    /// is compared, merged and put back in the form it's written out in.
    #[test]
    fn undoing_puts_a_file_back_with_the_line_endings_and_encoding_it_had() {
        let wide =
            |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
        let crlf = |text: &str| text.replace('\n', "\r\n").into_bytes();
        type Form<'a> = &'a dyn Fn(&str) -> Vec<u8>;
        let forms: [(&str, &str, Form); 4] = [
            ("*.txt text eol=crlf\n", "false", &crlf),
            ("", "true", &crlf),
            ("*.txt working-tree-encoding=UTF-16LE\n", "false", &wide),
            ("", "input", &|text: &str| text.as_bytes().to_vec()),
        ];
        for (attributes, autocrlf, form) in forms {
            for sub in ["", "deep"] {
                for whole in [true, false] {
                    let dir = repo();
                    let root = dir.path().join(sub);
                    fs::create_dir_all(&root).unwrap();
                    write(dir.path(), ".git/info/attributes", attributes);
                    git(&root, &["config", "core.autocrlf", autocrlf]).unwrap();
                    let put =
                        |name: &str, text: &str| fs::write(root.join(name), form(text)).unwrap();
                    let is = |name: &str, text: &str| {
                        let found = fs::read(root.join(name)).unwrap();
                        assert_eq!(found, form(text), "{attributes} {autocrlf} {sub} {name}");
                    };
                    put("a.txt", "one\n2\n3\n4\n5\n");
                    put("gone.txt", "was\n");
                    let first = crate::checkpoint(&root, "First").unwrap();
                    put("a.txt", "ONE\n2\n3\n4\n5\n");
                    put("new.txt", "made\n");
                    fs::remove_file(root.join("gone.txt")).unwrap();
                    let second = crate::checkpoint(&root, "Second").unwrap();
                    put("a.txt", "ONE\n2\n3\n4\nFIVE\n");
                    if whole {
                        assert_eq!(crate::restore(&root, &first.commit), Ok(3));
                        is("a.txt", "one\n2\n3\n4\n5\n");
                    } else {
                        let undone = crate::undo_turn(&root, &first.commit, Some(&second.commit));
                        let undone = undone.unwrap();
                        // Git merges no text in two bytes a letter: that file is left, and named.
                        let left = usize::from(attributes.contains("UTF-16"));
                        assert_eq!((undone.files, undone.left.len()), (3 - left, left));
                        let first = if left == 1 { "ONE" } else { "one" };
                        is("a.txt", &format!("{first}\n2\n3\n4\nFIVE\n"));
                    }
                    is("gone.txt", "was\n");
                    assert!(!root.join("new.txt").exists());
                }
            }
        }
    }

    /// A point's files are in git's form, and `.gitattributes` says how they stood. Where one on
    /// the way to a file to put back isn't the same then, in the point to redo and on disk,
    /// nothing is put back: the old text came back with the new line endings, and what a filter
    /// had left of a document in the document's place (codex-review).
    #[test]
    fn undoing_across_a_change_of_how_git_writes_files_does_nothing() {
        const LF: &str = "*.txt text eol=lf\n";
        const CRLF: &str = "*.txt text eol=crlf\n";
        const FILTER: &str = "*.txt filter=secrets\n";
        for sub in ["", "deep"] {
            // The rule then and now, the text then and now, and whether git ignores the rules.
            for (then, now, was, is, ignored) in [
                (LF, CRLF, "old\n", "new\r\n", false),
                (FILTER, "", "a key\n", "a document\n", false),
                (LF, LF, "old\n", "new\n", true),
            ] {
                let dir = repo();
                let (top, root) = (dir.path(), dir.path().join(sub));
                fs::create_dir_all(&root).unwrap();
                git(
                    top,
                    &["config", "filter.secrets.clean", "sed s/key/hidden/"],
                )
                .unwrap();
                if ignored {
                    write(top, ".git/info/exclude", ".gitattributes\n");
                }
                write(top, ".gitattributes", then);
                write(&root, "f.txt", was);
                write(&root, "other", "was\n");
                let first = crate::checkpoint(&root, "First").unwrap();
                write(top, ".gitattributes", now);
                write(&root, "f.txt", is);
                write(&root, "other", "now\n");
                let second = crate::checkpoint(&root, "Second").unwrap();
                let why = ".gitattributes isn't what it was then, and it says how git writes \
                           files; use git";
                let stays = |said: Result<(), String>, text: &str| {
                    assert_eq!(said, Err(why.to_string()), "{sub} {then} {now}");
                    assert_eq!(read(&root, "f.txt").as_deref(), Some(text));
                    assert_eq!(read(&root, "other").as_deref(), Some("now\n"));
                };
                stays(crate::restore(&root, &first.commit).map(|_| ()), is);
                stays(crate::undo_turn(&root, &first.commit, None).map(|_| ()), is);
                let of = crate::undo_turn(&root, &first.commit, Some(&second.commit));
                stays(of.map(|_| ()), is);
                if !ignored {
                    // Taken back by hand, the later point is the one with other rules.
                    write(top, ".gitattributes", then);
                    write(&root, "f.txt", was);
                    stays(crate::restore(&root, &second.commit).map(|_| ()), was);
                }
            }
        }
        // Rules for another folder's files alone are nothing to these.
        let dir = repo();
        let root = dir.path().join("here");
        write(&root, "f.txt", "old\n");
        write(dir.path(), "there/.gitattributes", LF);
        let first = crate::checkpoint(&root, "First").unwrap();
        write(&root, "f.txt", "new\n");
        write(dir.path(), "there/.gitattributes", CRLF);
        assert_eq!(crate::restore(&root, &first.commit), Ok(1));
        assert_eq!(read(&root, "f.txt").as_deref(), Some("old\n"));
    }

    /// Whether a file can be run is part of what a turn changed, as git records it: a turn's own
    /// change of it is undone, the file's other permissions stay, and one made since is later
    /// work, which isn't undone or deleted. Where git doesn't record it, it's left as it is.
    #[cfg(unix)]
    #[test]
    fn undoing_a_turn_undoes_its_own_change_of_whether_a_file_runs() {
        use std::os::unix::fs::PermissionsExt;
        let of = |root: &Path, name: &str| {
            fs::metadata(root.join(name)).unwrap().permissions().mode() & 0o777
        };
        let set = |root: &Path, name: &str, mode| {
            fs::set_permissions(root.join(name), fs::Permissions::from_mode(mode)).unwrap();
        };
        for whole in [true, false] {
            let dir = repo();
            let root = dir.path();
            write(root, "on.sh", "text\n");
            set(root, "on.sh", 0o640);
            write(root, "off.sh", "text\n");
            set(root, "off.sh", 0o750);
            let first = crate::checkpoint(root, "First").unwrap();
            set(root, "on.sh", 0o750);
            set(root, "off.sh", 0o640);
            if whole {
                assert_eq!(crate::restore(root, &first.commit), Ok(2));
            } else {
                let undone = crate::undo_turn(root, &first.commit, None).unwrap();
                assert_eq!((undone.files, undone.left.len()), (2, 0));
            }
            assert_eq!((of(root, "on.sh"), of(root, "off.sh")), (0o640, 0o750));
        }
        // Made by the turn, and since then said to run by the person; changed by it, the same.
        let dir = repo();
        let root = dir.path();
        write(root, "old.sh", "was\n");
        let first = crate::checkpoint(root, "First").unwrap();
        write(root, "old.sh", "now\n");
        write(root, "new.sh", "made\n");
        let second = crate::checkpoint(root, "Second").unwrap();
        set(root, "old.sh", 0o755);
        set(root, "new.sh", 0o755);
        let undone = crate::undo_turn(root, &first.commit, Some(&second.commit)).unwrap();
        assert_eq!(undone.files, 0);
        let why = "whether it can be run was changed since";
        let left: Vec<_> = undone.left.iter().map(|l| (&*l.path, &*l.why)).collect();
        assert_eq!(
            left,
            [(Path::new("new.sh"), why), (Path::new("old.sh"), why)]
        );
        assert_eq!((of(root, "old.sh"), of(root, "new.sh")), (0o755, 0o755));
        assert_eq!(read(root, "old.sh").as_deref(), Some("now\n"));
        // Not recorded, it's neither compared nor changed.
        git(root, &["config", "core.filemode", "false"]).unwrap();
        let undone = crate::undo_turn(root, &first.commit, Some(&second.commit)).unwrap();
        assert_eq!((undone.files, undone.left.len()), (2, 0));
        assert_eq!(read(root, "old.sh").as_deref(), Some("was\n"));
        assert_eq!(of(root, "old.sh"), 0o755);
        assert_eq!(read(root, "new.sh"), None);
    }

    /// Going back to a checkpoint writes nothing where one of its files is a folder now, and
    /// undoing one turn leaves that file and says so.
    #[test]
    fn undoing_never_writes_where_a_file_became_a_folder() {
        let dir = repo();
        let root = dir.path();
        write(root, "a.txt", "was\n");
        write(root, "doc", "was\n");
        let first = crate::checkpoint(root, "First").unwrap();
        write(root, "a.txt", "now\n");
        write(root, "doc", "now\n");
        let second = crate::checkpoint(root, "Second").unwrap();
        fs::remove_file(root.join("doc")).unwrap();
        write(root, "doc/notes", "mine\n");
        let why = crate::restore(root, &first.commit).unwrap_err();
        assert!(why.starts_with("doc is a folder now"), "{why}");
        assert_eq!(read(root, "a.txt").as_deref(), Some("now\n"));
        let undone = crate::undo_turn(root, &first.commit, Some(&second.commit)).unwrap();
        let left: Vec<_> = undone.left.iter().map(|l| (&*l.path, &*l.why)).collect();
        assert_eq!(left, [(Path::new("doc"), "a folder is in its place now")]);
        assert_eq!(read(root, "a.txt").as_deref(), Some("was\n"));
        assert_eq!(read(root, "doc/notes").as_deref(), Some("mine\n"));
    }
}
