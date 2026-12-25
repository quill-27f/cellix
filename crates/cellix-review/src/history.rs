//! Checkpoints of the working tree, so review can ask what changed in an agent's turn and
//! a turn can be undone. They live in private refs and never touch the branch or the index.

use std::collections::{BTreeSet, HashMap};
use std::ffi::OsString;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};

use crate::git::{
    Change, Stop, UNNAMEABLE, at, attributes, command, fields, git, git_bytes, git_on, git_within,
    literal, parse_name_status, parse_numstat, path_of, path_said, said_and_warned, said_by,
    stopped, text_of,
};
use crate::look::{Held, New, OnDisk, from_top, held, on_disk, replace, standing, take_away};
pub use cellix_wire::review::Turn;

mod fill;
pub use fill::fill_cache;

const PLACES: &str = "refs/cellix/places/";
/// Where versions before 0.41.2 keep theirs, for all worktrees and folders together. Never
/// written or undone from: only whether there are any is asked.
const OLD: &str = "refs/cellix/turns/";
/// Untracked files bigger than this stay out of checkpoints. Hashing a project's data dumps on
/// every prompt made the prompt hook outlast the time an agent gives it, and each checkpoint
/// copied them into `.git`.
pub const LARGEST_UNTRACKED: u64 = 10 * 1024 * 1024;
/// A pass's own index untouched for this long, with its process gone, was left by it.
const LEFT: Duration = Duration::from_secs(10 * 60);
/// What the index kept for the next checkpoint is called, and a pass's own before its numbers.
const SHARED: &str = "cellix-index2";
const OWN: &str = "cellix-index-";
/// How long a checkpoint waits for another one to finish with the shared index.
const LOCK_WAIT: Duration = Duration::from_millis(1500);
/// How many numbers a checkpoint tries, when others take them first.
const TRIES: u64 = 16;

/// Runs git with a private index, so a snapshot can't disturb what's staged, giving it `input`.
fn git_with_index_fed(root: &Path, index: &Path, args: &[&str], input: &[u8]) -> Option<Vec<u8>> {
    let mut command = command(root);
    command.args(args).env("GIT_INDEX_FILE", index);
    said_by(command, None, (!input.is_empty()).then(|| input.to_vec()))
}

fn git_with_names(root: &Path, index: &Path, args: &[&str], names: &[OsString]) -> Option<Vec<u8>> {
    let mut command = command(root);
    command.args(args).args(names).env("GIT_INDEX_FILE", index);
    said_by(command, None, None)
}

fn git_with_index(root: &Path, index: &Path, args: &[&str]) -> Option<Vec<u8>> {
    git_with_index_fed(root, index, args, &[])
}

/// How much earlier than its start a pass dates the index: a file system's clock can be behind
/// the system's, and some count by two seconds.
const CLOCK_SLACK: Duration = Duration::from_secs(2);

/// An index of a pass's own, beside the shared one. Every git of the pass works on it, and it
/// takes the shared one's place once it's dated, so whatever ends the pass in between, the shared
/// one is never dated too late.
///
/// Git goes by whole seconds, and looks into a file again only where it was changed in the second
/// the index is dated at or after. It dates the index as it's done, so a file it read, that was
/// changed again within that second to words as long, passed for the one it had read once the
/// rest took over a second. The checkpoint after then had the old words, and an undo would have
/// written those (#404).
struct Own {
    /// A name nobody has had, and whether anything is there.
    at: PathBuf,
    made: bool,
    /// What it's dated at: before anything it holds was looked at.
    looked: SystemTime,
    began: SystemTime,
    /// Whether every file in it was looked at since `looked`, and whether it could be dated.
    whole: bool,
    dated: bool,
    /// Where the files read for it are, till it's settled which of them are kept.
    store: Option<Store>,
    /// Whether it may name words that are only there.
    unsettled: bool,
    /// The words it named before anything was read for it, each by git's name for them.
    had: Option<BTreeSet<String>>,
}

/// What `ls-files -s -z` says of each file: git's name for its words, or none for a repository of
/// its own, and the file's name. None where that can't be read.
fn entries(said: &[u8]) -> impl Iterator<Item = Option<(Option<&str>, &[u8])>> {
    fields(said).into_iter().map(|entry| {
        // The mode, the words' name, the stage and, after a tab, the file's name.
        let tab = entry.iter().position(|byte| *byte == b'\t')?;
        let mut parts = std::str::from_utf8(&entry[..tab]).ok()?.split(' ');
        let (mode, id) = (parts.next()?, parts.next()?);
        Some(((mode != "160000").then_some(id), &entry[tab + 1..]))
    })
}

/// Which of these words the project's `.git` hasn't. None where git doesn't answer for each.
fn missing<'a>(root: &Path, ids: &[&'a str]) -> Option<BTreeSet<&'a str>> {
    if ids.is_empty() {
        return Some(BTreeSet::new());
    }
    let mut git = command(root);
    git.args(["cat-file", "--batch-check=%(objectname) %(objecttype)"])
        // A clone that has only a part fetches what it's asked for.
        .env("GIT_NO_LAZY_FETCH", "1");
    let said = text_of(said_by(
        git,
        None,
        Some((ids.join("\n") + "\n").into_bytes()),
    )?);
    let mut answers = said.lines();
    let mut missing = BTreeSet::new();
    for id in ids {
        match answers.next()?.strip_prefix(id)? {
            " blob" => {}
            " missing" => {
                missing.insert(*id);
            }
            _ => return None,
        }
    }
    answers.next().is_none().then_some(missing)
}

/// A name nobody has had, by which what a killed process left is found.
fn own_name(prefix: &str) -> String {
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let moment = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    format!(
        "{prefix}{}-{count}-{}",
        std::process::id(),
        moment.as_nanos()
    )
}

impl Own {
    fn new(dir: &Path) -> Own {
        let now = SystemTime::now();
        Own {
            at: dir.join(own_name(OWN)),
            made: false,
            looked: never(),
            began: now - CLOCK_SLACK,
            whole: false,
            dated: true,
            store: None,
            unsettled: false,
            had: None,
        }
    }

    /// Begins with what `seed` holds, looked at when it's dated: by that, or, not to be `trusted`,
    /// never. One git dated itself can hold a file as it was, as above, and nothing in it says so.
    /// The date and the words are of the one file opened: another could take its place in between.
    fn copy(&mut self, mut seed: fs::File, trusted: bool) -> std::io::Result<()> {
        if trusted {
            self.looked = seed.metadata()?.modified()?;
        }
        let mut copy = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&self.at)?;
        self.made = true;
        std::io::copy(&mut seed, &mut copy)?;
        copy.set_modified(self.looked)
    }

    /// Runs a git that may write it.
    fn write(&mut self, root: &Path, args: &[&str], input: &[u8]) -> Option<Vec<u8>> {
        self.made = true;
        let said = git_with_index_fed(root, &self.at, args, input);
        // Also where it failed: it may have written it by then.
        self.date();
        said
    }

    /// Has `git` read files into it. A file can be ignored, and given private words, while it
    /// reads another, and it asks for the rules only as it begins. So what it reads is kept
    /// apart till `settle` (#406).
    fn read(&mut self, root: &Path, mut git: Command, names: Vec<u8>) -> Option<()> {
        if self.had.is_none() {
            self.had = Some(self.words(root)?);
        }
        let store = match self.store.take() {
            Some(store) => store,
            None => Store::new(root)?,
        };
        store.is_where(&mut git)?;
        git.env("GIT_INDEX_FILE", &self.at);
        let before = self.written();
        self.made = true;
        let said = said_by(git, None, (!names.is_empty()).then_some(names));
        // Git writes an index beside the old one, which then takes its place. While that's still
        // the one there, it names what it did. Any other may name words that aren't in the
        // project's `.git`, whatever the store has: it can have lost them (codex-review).
        self.unsettled |= before.is_none() || self.written() != before;
        self.store = Some(store);
        self.date();
        said.map(drop)
    }

    /// The words of all the files in it.
    fn words(&self, root: &Path) -> Option<BTreeSet<String>> {
        let said = git_with_index(root, &self.at, &["ls-files", "-s", "-z", ":/"])?;
        let mut words = BTreeSet::new();
        for entry in entries(&said) {
            words.extend(entry?.0.map(str::to_string));
        }
        Some(words)
    }

    /// Which file it is, where the system says.
    fn written(&self) -> Option<u64> {
        let found = fs::metadata(&self.at).ok()?;
        #[cfg(unix)]
        let which = Some(std::os::unix::fs::MetadataExt::ino(&found));
        #[cfg(not(unix))]
        let which = (!found.is_file()).then_some(0);
        which
    }

    /// Asks again what's tracked, ignored and too large, now that the files are read, takes out
    /// what no longer belongs, and puts the words of what stays in the project's `.git`. Says
    /// what it took out. None where it can't be told, and then nothing of it is kept.
    ///
    /// Also where nothing new was read: what's in it from before can be ignored by now.
    fn settle(&mut self, root: &Path) -> Option<Vec<Vec<u8>>> {
        let tracked = git_bytes(root, &EVERY_FILE)?;
        let out = leave_out(root, self, &fields(&tracked).into_iter().collect())?;
        let store = self.store.take();
        if self.unsettled {
            let words = self.words(root)?;
            if let Some(store) = store.filter(|store| !store.is_empty()) {
                store.keep(root, &words)?;
            }
            // Each is looked for where all find it: by an index that names words which aren't
            // there, no later pass would read them again.
            let had = self.had.take().unwrap_or_default();
            let new: Vec<&str> = words.difference(&had).map(String::as_str).collect();
            if !missing(root, &new)?.is_empty() {
                return None;
            }
            self.had = Some(words);
        }
        self.unsettled = false;
        Some(out)
    }

    fn date(&mut self) {
        let done = match fs::OpenOptions::new().write(true).open(&self.at) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            file => file.and_then(|file| file.set_modified(self.looked)),
        };
        self.dated &= done.is_ok();
    }

    /// Every file in it here has been looked at in this pass.
    fn looked_at(&mut self) {
        self.looked = self.began;
        self.whole = true;
        self.date();
    }

    /// Takes the shared one's place in one step.
    fn publish(&self, shared: &Path) {
        if self.whole && self.dated && !self.unsettled {
            let _ = fs::rename(&self.at, shared);
        }
    }
}

impl Drop for Own {
    fn drop(&mut self) {
        if self.made {
            let _ = fs::remove_file(&self.at);
            // Left by a git that was killed.
            let _ = fs::remove_file(with(&self.at, ".lock"));
        }
    }
}

/// A folder of objects of its own, for what git reads till it's known whether that's kept. It's
/// among the project's own, so on the same disk, by a name git clears away too when it tidies.
struct Store {
    at: PathBuf,
    objects: PathBuf,
}

const STORE: &str = "tmp_objdir-cellix-";

impl Store {
    fn new(root: &Path) -> Option<Store> {
        let args = [
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "objects",
        ];
        let objects = path_said(root, &args)?;
        clear_stores(&objects, LEFT);
        let at = objects.join(own_name(STORE));
        let mut folder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
        folder.create(&at).ok()?;
        Some(Store { at, objects })
    }

    /// Has `git` write there, and find there and among the project's own.
    fn is_where(&self, git: &mut Command) -> Option<()> {
        // In quotes, as a name can have what parts one from the next.
        let mut others = vec![b'"'];
        for byte in self.objects.as_os_str().as_encoded_bytes() {
            if matches!(byte, b'"' | b'\\') {
                others.push(b'\\');
            }
            others.push(*byte);
        }
        others.push(b'"');
        let mut others = path_of(&others)?.into_os_string();
        if let Some(more) = std::env::var_os(OTHERS).filter(|more| !more.is_empty()) {
            others.push(if cfg!(windows) { ";" } else { ":" });
            others.push(more);
        }
        git.env("GIT_OBJECT_DIRECTORY", &self.at)
            .env(OTHERS, others);
        Some(())
    }

    fn is_empty(&self) -> bool {
        fs::read_dir(&self.at).is_ok_and(|mut found| found.next().is_none())
    }

    /// Puts those named in `kept`, and no other, among the project's own.
    fn keep(&self, root: &Path, kept: &BTreeSet<String>) -> Option<()> {
        for folder in fs::read_dir(&self.at).ok()? {
            let folder = folder.ok()?;
            let Some(first) = folder.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if first.len() != 2 {
                continue;
            }
            for object in fs::read_dir(folder.path()).ok()? {
                let object = object.ok()?;
                let Some(rest) = object.file_name().to_str().map(str::to_string) else {
                    continue;
                };
                if !kept.contains(&format!("{first}{rest}")) {
                    continue;
                }
                let to = self.objects.join(&first);
                if fs::create_dir(&to).is_ok() {
                    // As git made this one, by the project's settings for who may write.
                    let made = folder.metadata().ok()?.permissions();
                    fs::set_permissions(&to, made).ok()?;
                }
                // The same words by another checkpoint are as good.
                let to = to.join(rest);
                if !to.exists() {
                    fs::rename(object.path(), to).ok()?;
                }
            }
        }
        self.keep_packed(root, kept)
    }

    /// Git puts large files in a pack, several in one, so those that are kept are packed anew.
    fn keep_packed(&self, root: &Path, kept: &BTreeSet<String>) -> Option<()> {
        let packs = match fs::read_dir(self.at.join("pack")) {
            Ok(packs) => packs,
            Err(e) if e.kind() == ErrorKind::NotFound => return Some(()),
            Err(_) => return None,
        };
        let mut wanted = Vec::new();
        for file in packs {
            let file = file.ok()?.path();
            if file.extension().is_none_or(|end| end != "idx") {
                continue;
            }
            let mut asked = command(root);
            asked.arg("show-index");
            let said = text_of(said_by(asked, None, Some(fs::read(file).ok()?))?);
            for line in said.lines() {
                let id = line.split(' ').nth(1)?;
                if kept.contains(id) {
                    wanted.extend(id.as_bytes());
                    wanted.push(b'\n');
                }
            }
        }
        if wanted.is_empty() {
            return Some(());
        }
        let to = self.objects.join("pack");
        fs::create_dir_all(&to).ok()?;
        let mut git = command(root);
        // What the project has already isn't packed again.
        git.args(["pack-objects", "-q", "--local"]);
        git.arg(to.join("pack"));
        self.is_where(&mut git)?;
        said_by(git, None, Some(wanted)).map(drop)
    }
}

const OTHERS: &str = "GIT_ALTERNATE_OBJECT_DIRECTORIES";

impl Drop for Store {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.at);
    }
}

/// Before any file was changed, so git looks into each. Not 0, which it takes for no date.
fn never() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1)
}

fn with(path: &Path, end: &str) -> PathBuf {
    let mut path = path.as_os_str().to_owned();
    path.push(end);
    path.into()
}

/// This folder's name from the repository's top, as git gives it: with a `/` at its end, or empty.
fn prefix(root: &Path) -> Option<Vec<u8>> {
    let mut from_top = git_bytes(root, &["rev-parse", "--show-prefix"])?;
    from_top.pop_if(|end| *end == b'\n');
    Some(from_top)
}

/// The index kept for the next checkpoint of `root`, in the repository's own folder `dir`. By a
/// new name since 0.41.6: what versions before it kept is dated as git dates it. Each folder a
/// checkpoint is taken in has one, since a pass looks only at the files under its own.
fn shared_index(root: &Path, dir: &Path) -> Option<PathBuf> {
    let from_top = prefix(root)?;
    if from_top.is_empty() {
        return Some(dir.join(SHARED));
    }
    let folder: String = (Sha256::digest(&from_top).iter().take(8))
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Some(dir.join(format!("{SHARED}-{folder}")))
}

/// Held by the pass that may replace a shared index. The system lets go of it when whoever has it
/// closes the file or ends, so it's never left behind, and never another's to take away.
struct IndexLock {
    file: fs::File,
}

/// Said, not left to the file's closing: a program started at that moment can have it open too,
/// till it begins, and would hold the lock on.
impl Drop for IndexLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

impl IndexLock {
    fn take(shared: &Path) -> Result<IndexLock, fs::TryLockError> {
        let file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(with(shared, ".held"))
            .map_err(fs::TryLockError::Error)?;
        file.try_lock()?;
        Ok(IndexLock { file })
    }

    /// Takes it once whoever has it is done, as when two agents prompt at once, waiting a little.
    /// None also where the system can't say.
    fn wait(shared: &Path) -> Option<IndexLock> {
        // Not by the day's time, which can be set back meanwhile.
        let began = std::time::Instant::now();
        loop {
            match IndexLock::take(shared) {
                Ok(lock) => return Some(lock),
                Err(fs::TryLockError::WouldBlock) if began.elapsed() < LOCK_WAIT && !stopped() => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(_) => return None,
            }
        }
    }
}

/// Removes from the git folder `dir` the indexes of passes whose process was killed, and what git
/// left beside them: files that `own_name` named and nobody else would have, not touched for
/// `least`, of a process that isn't there.
fn clear_left(dir: &Path, least: Duration) {
    #[cfg(unix)]
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let index = (name.to_str()).map(|name| name.strip_suffix(".lock").unwrap_or(name));
        if index.is_some_and(|name| is_left(&entry, name, OWN, least))
            && entry.file_type().is_ok_and(|kind| kind.is_file())
        {
            let _ = fs::remove_file(entry.path());
        }
    }
    #[cfg(not(unix))]
    let _ = (dir, least);
}

/// The same for their stores, folders among the project's `objects`.
fn clear_stores(objects: &Path, least: Duration) {
    #[cfg(unix)]
    for entry in fs::read_dir(objects).into_iter().flatten().flatten() {
        let name = entry.file_name();
        if (name.to_str()).is_some_and(|name| is_left(&entry, name, STORE, least))
            && entry.file_type().is_ok_and(|kind| kind.is_dir())
        {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    #[cfg(not(unix))]
    let _ = (objects, least);
}

/// Whether `entry`, by a name that `own_name` made after `prefix`, was left by a process that's
/// gone.
#[cfg(unix)]
fn is_left(entry: &fs::DirEntry, name: &str, prefix: &str, least: Duration) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Some(process) = process_of(name, prefix) else {
        return false;
    };
    // An index's own date is set back, so by when it was last touched at all.
    let old = entry.metadata().is_ok_and(|left| {
        let touched = Duration::from_secs(u64::try_from(left.ctime()).unwrap_or(u64::MAX));
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        now.is_ok_and(|now| now.saturating_sub(touched) >= least)
    });
    // SAFETY: signal 0 only asks whether there's such a process.
    old && unsafe { libc::kill(process, 0) } != 0
        && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}

/// The process that `own_name` made this name for.
#[cfg(unix)]
fn process_of(name: &str, prefix: &str) -> Option<i32> {
    let mut parts = name.strip_prefix(prefix)?.split('-');
    let (process, count, moment) = (parts.next()?, parts.next()?, parts.next()?);
    let process: i32 = process.parse().ok().filter(|process| *process > 0)?;
    let (count, moment): (u64, u128) = (count.parse().ok()?, moment.parse().ok()?);
    // Written out again, so nothing that only reads as one is taken for it.
    (name == format!("{prefix}{process}-{count}-{moment}") && moment > 1_000_000_000_000_000_000)
        .then_some(process)
}

/// The tree object for the working directory as it stands, ignored files and untracked files
/// over `LARGEST_UNTRACKED` aside.
pub(crate) fn snapshot_tree(root: &Path) -> Option<String> {
    snapshot(root).map(|(tree, _)| tree)
}

/// The same, and what it leaves out.
fn snapshot(root: &Path) -> Option<(String, LeftOut)> {
    let dir = path_said(root, &["rev-parse", "--absolute-git-dir"])?;
    // Kept from one checkpoint to the next, so git knows each file's size and time and hashes
    // only what changed. Rebuilt from scratch, every file was read again on every prompt.
    let shared = shared_index(root, &dir)?;
    clear_left(&dir, LEFT);
    // Without it this one is taken all the same, so a checkpoint is only ever lost to git itself.
    let lock = IndexLock::wait(&shared);
    // Nobody waits for it any more: nothing is copied or tried again.
    if stopped() {
        return None;
    }
    let mut own = Own::new(&dir);
    if let Ok(seed) = fs::File::open(&shared)
        && own.copy(seed, true).is_err()
    {
        own = Own::new(&dir);
    }
    let tree = snapshot_with(root, &dir, &mut own).or_else(|| {
        if stopped() {
            return None;
        }
        // The shared one may be one git can't read: afresh, which mends it.
        own = Own::new(&dir);
        snapshot_with(root, &dir, &mut own)
    });
    // Also where there's no tree: what was read by then needn't be read again. While another
    // has the shared one, that's left alone.
    if lock.is_some() {
        own.publish(&shared);
    }
    tree
}

fn snapshot_with(root: &Path, dir: &Path, own: &mut Own) -> Option<(String, LeftOut)> {
    if !own.made {
        // The repository's own index already knows the tracked files, so the first checkpoint
        // writes only what has changed since they were staged. It reads them all, once.
        let seeded = match fs::File::open(dir.join("index")) {
            Ok(seed) => {
                own.copy(seed, false).ok()?;
                true
            }
            Err(_) => false,
        };
        if !seeded && git(root, &["rev-parse", "--verify", "-q", "HEAD"]).is_some() {
            own.write(root, &["read-tree", "HEAD"], &[])?;
        }
    }
    let tracked = git_bytes(root, &EVERY_FILE)?;
    let tracked: BTreeSet<&[u8]> = fields(&tracked).into_iter().collect();
    leave_out(root, own, &tracked)?;
    let index = own.at.clone();
    let from_top = prefix(root)?;
    // What's already in it, tracked or added by an earlier checkpoint, as it stands now.
    // Git refuses to when it's nothing yet, as in a new repository or a folder of new files.
    if !git_with_index(root, &index, &["ls-files", "-z", "."])?.is_empty() {
        let mut git = command(root);
        git.args(["add", "-u", "."]);
        own.read(root, git, Vec::new())?;
    }
    own.looked_at();
    // So it can be kept, should there be no time for the rest.
    if own.unsettled {
        own.settle(root)?;
    }
    let list = |args: &[&str]| by_rules(root, Some(&index), &from_top, args);
    let (untracked, mut closed) = list(&["-o"])?;
    let take = |names: &mut Vec<u8>, name: &[u8]| {
        names.extend(literal(Path::new("")).as_encoded_bytes());
        names.extend(name);
        names.push(0);
    };
    let mut small = Vec::new();
    let mut large = Vec::new();
    let mut unseen = Vec::new();
    for name in fields(&untracked) {
        let size = path_of(name).and_then(|path| fs::symlink_metadata(root.join(path)).ok());
        match size.map(|m| m.len()) {
            Some(size) if size <= LARGEST_UNTRACKED => take(&mut small, name),
            // Tracked, it's only not in this index yet, and is put in below.
            Some(_) if tracked.contains(name) => {}
            Some(_) => large.push(name),
            None => unseen.push(name),
        }
    }
    // One left out unsaid would read as made by the turn once it can be seen, and undoing the
    // turn would take it away. Gone in the meantime, it's rightly left out.
    if !unseen.is_empty() {
        let (again, _) = list(&["-o"])?;
        let again = fields(&again);
        if unseen.iter().any(|name| again.contains(name)) {
            return None;
        }
    }
    let by_name = |force: Option<&str>| {
        let mut git = command(root);
        git.arg("add").args(force);
        git.args(["--pathspec-from-file=-", "--pathspec-file-nul"]);
        git
    };
    if !small.is_empty() {
        own.read(root, by_name(None), small)?;
    }
    // What was left out by its size or an ignore rule, and has been staged since.
    let has = git_with_index(root, &index, &EVERY_FILE)?;
    let has: BTreeSet<&[u8]> = fields(&has).into_iter().collect();
    let mut staged = Vec::new();
    for name in tracked.difference(&has) {
        let stands = path_of(name).is_some_and(|path| {
            standing(root, &path).is_ok() && fs::symlink_metadata(root.join(path)).is_ok()
        });
        if stands {
            take(&mut staged, name);
        }
    }
    // How git writes files is said above this folder too, and a pass looks at nothing else up
    // there. Only of what the project tracks: the rest up there isn't this folder's to keep.
    let above = rules_above(root)?;
    let tracked_above = || {
        if above.is_empty() {
            return Some(Vec::new());
        }
        git_on(root, &["ls-files", "-z", "--"], &above)
    };
    let were = tracked_above()?;
    if !above.is_empty() {
        let has = git_with_names(root, &index, &["ls-files", "-z", "--"], &above)?;
        for name in fields(&were) {
            if path_of(name).is_some_and(|path| root.join(path).is_file()) {
                take(&mut staged, name);
            }
        }
        // Those that are still there are put in again.
        drop_from(root, own, &has)?;
    }
    if !staged.is_empty() {
        // Forced, since what's tracked can be ignored: nothing untracked is among them.
        own.read(root, by_name(Some("-f")), staged)?;
    }
    // Those up there are looked at by nothing else, so with one taken out of git meanwhile it
    // can't be told what this has.
    if tracked_above()? != were {
        return None;
    }
    // Whatever was read: all of it is asked about again, right before it's written down.
    let dropped = own.settle(root)?;
    // It writes the index too, with the trees it made.
    let Some(tree) = own.write(root, &["write-tree"], &[]) else {
        // Unless there was no time for it, that's git missing words, which may be ones it named
        // from before: it isn't kept to be gone on from.
        own.unsettled |= !stopped();
        return None;
    };
    // Asked last: one that comes meanwhile is said to be left out, never the other way round.
    let (ignored, closed_now) = list(&["-o", "-i", "--directory"])?;
    closed.extend(closed_now);
    closed.extend(large.into_iter().map(<[u8]>::to_vec));
    closed.extend(dropped);
    let left_out = LeftOut::of(fields(&ignored).into_iter(), closed);
    Some((text_of(tree).trim().to_string(), left_out))
}

/// Holds a worktree's own id, in its own git dir.
const ID_FILE: &str = "cellix-worktree";
/// The top of a worktree among its folders of checkpoints: no hash is spelled so.
const TOP: &str = "top";
/// Holds the checkpoints of a place that can't be told from another. No id is as short, so
/// nothing lists them; they're there so git keeps them for what else uses them.
const NOWHERE: &str = "nowhere";

/// The folder of refs that holds the checkpoints taken in this worktree and this folder of it.
/// All worktrees of a repository share its refs, and a checkpoint's words are what an agent was
/// asked, which can hold anything: where it's kept is all that tells whose it is (codex-review
/// on #275). The worktree is named by an id made up for it, which goes with it: git gives a
/// removed worktree's name, and its folder, to the next one of that name.
struct Here {
    /// Ends in "/". None where the worktree's id can't be read or made, or its git dir doesn't
    /// prove it's this one's: nothing is undone here then.
    refs: Option<String>,
}

/// A workspace's folder by its bytes from the worktree's top, as part of a ref's name: a hash,
/// since a folder's name can hold what a ref's can't, or differ from another's only in case.
fn scope(prefix: &[u8]) -> String {
    if prefix.is_empty() {
        return TOP.into();
    }
    let hash = Sha256::digest(prefix);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl Here {
    fn new(root: &Path) -> Option<Self> {
        let args = [
            "rev-parse",
            "--path-format=absolute",
            "--git-dir",
            "--git-common-dir",
            "--show-toplevel",
            "--show-prefix",
        ];
        let said = git_bytes(root, &args)?;
        // A line each, the last one empty at the top. A path with a line break in it can't be
        // told from two, and then nothing here is.
        let lines: Vec<&[u8]> = said.strip_suffix(b"\n")?.split(|b| *b == b'\n').collect();
        let [own, common, top, prefix] = lines[..] else {
            return None;
        };
        let own = fs::canonicalize(path_of(own)?).ok()?;
        let first = own == fs::canonicalize(path_of(common)?).ok()?;
        let top = path_of(top)?;
        // Git can name another folder as the top than the one this is in: a submodule's, from a
        // copy of its folder.
        let ours = is_one(root, &top.join(path_of(prefix)?)) && owns(&own, first, &top);
        let id = ours.then(|| worktree_id(&own)).flatten();
        Some(Self {
            refs: id.map(|id| format!("{PLACES}{id}/{}/", scope(prefix))),
        })
    }
}

/// Whether two paths are one file or folder on disk, whatever they're called.
fn is_one(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    let id = |path: &Path| {
        use std::os::unix::fs::MetadataExt;
        fs::metadata(path).map(|at| (at.dev(), at.ino()))
    };
    #[cfg(not(unix))]
    let id = |path: &Path| fs::canonicalize(path);
    matches!((id(a), id(b)), (Ok(a), Ok(b)) if a == b)
}

/// Whether the git dir `own` proves that `top` is its worktree and no other folder is. Copies of
/// a folder whose `.git` only names a git dir all have that one, and its id with it (codex-review
/// on #275), so `git init --separate-git-dir` alone proves nothing.
fn owns(own: &Path, first: bool, top: &Path) -> bool {
    let link = top.join(".git");
    let Ok(kind) = fs::symlink_metadata(&link).map(|at| at.file_type()) else {
        return false;
    };
    if kind.is_dir() {
        return is_one(&link, own);
    }
    if !kind.is_file() {
        return false;
    }
    let line = |said: String| Some(said.strip_suffix('\n')?.to_string());
    let named = if first {
        // A submodule's git dir says where its worktree is.
        let config = own.join("config");
        config.to_str().and_then(|config| {
            let args = ["config", "--file", config, "--get", "core.worktree"];
            git(own, &args).and_then(line).map(|top| own.join(top))
        })
    } else {
        // A linked worktree's names the `.git` in it.
        let named = fs::read_to_string(own.join("gitdir")).ok().and_then(line);
        named.and_then(|link| own.join(link).parent().map(Path::to_path_buf))
    };
    named.is_some_and(|named| is_one(&named, top))
}

/// The id of the worktree whose git dir is `own`, made up if it has none yet. Two checkpoints at
/// once end up with one id: the second finds the first's file there.
fn worktree_id(own: &Path) -> Option<String> {
    let file = own.join(ID_FILE);
    let read = || {
        let id = fs::read_to_string(&file).ok()?;
        let id = id.trim();
        (id.len() >= 16 && (id.bytes()).all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
            .then(|| id.to_string())
    };
    if !file.exists() {
        let mut made = (tempfile::Builder::new().prefix("cellix").rand_bytes(24))
            .tempfile_in(own)
            .ok()?;
        // Loose refs are files, and a Mac takes two names that differ in case for one.
        let id = made.path().file_name()?.to_str()?.to_ascii_lowercase();
        made.write_all(id.as_bytes()).ok()?;
        let _ = made.persist_noclobber(&file);
    }
    read()
}

/// The checkpoints right in a folder of refs, which ends in "/", oldest first.
fn turns_in(root: &Path, refs: &str) -> Vec<Turn> {
    let format = "--format=%(refname)%00%(objectname)%00%(contents:subject)";
    let Some(output) = git(root, &["for-each-ref", "--sort=refname", format, refs]) else {
        return Vec::new();
    };
    output
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(3, '\0');
            Some(Turn {
                number: fields.next()?.strip_prefix(refs)?.parse().ok()?,
                commit: fields.next()?.to_string(),
                label: fields.next()?.to_string(),
            })
        })
        .collect()
}

/// Every checkpoint taken here, oldest first: in this worktree and this folder of it, never one
/// of another worktree of the repository.
pub fn turns(root: &Path) -> Vec<Turn> {
    let refs = Here::new(root).and_then(|here| here.refs);
    refs.map_or_else(Vec::new, |refs| turns_in(root, &refs))
}

/// Why `turns` gives none, where there's more to say than that none was saved.
pub fn why_no_turns(root: &Path) -> Option<&'static str> {
    if Here::new(root)?.refs.is_none() {
        return Some(NO_ID);
    }
    let old = git(root, &["for-each-ref", "--count=1", OLD])?;
    (!old.is_empty()).then_some(UNTOLD)
}

/// Refuses any commit but one a checkpoint taken here is now: another worktree's files, put
/// back, would take away the ones only this one has.
fn taken_here(root: &Path, commits: &[&str]) -> Result<(), String> {
    let refs = Here::new(root).and_then(|here| here.refs).ok_or(NO_ID)?;
    let turns = turns_in(root, &refs);
    let here = |commit: &&str| turns.iter().any(|turn| turn.commit == **commit);
    commits
        .iter()
        .all(here)
        .then_some(())
        .ok_or(NOT_HERE.into())
}

/// What's said where all checkpoints are from before 0.41.2. One of those can't show which
/// worktree or folder it was taken in, and one taken in a folder knows nothing of the untracked
/// files beside it: undone at the top, it took them away (codex-review on #275). So none is
/// undone, anywhere.
const UNTOLD: &str = "Turns saved before 0.41.2 can't be undone safely; use git";
/// What's said of a commit that's none of this place's checkpoints.
const NOT_HERE: &str = "that turn wasn't saved in this worktree and folder";
/// What's said where this worktree has no id to know its checkpoints by.
const NO_ID: &str =
    "Cellix can't tell which saved turns are this worktree's, so it undoes none; use git";

/// What came of a checkpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Saved {
    Yes(Turn),
    /// Its commit is made, of the tree as it was asked for, and git was ended as it named it:
    /// whether it did isn't known. An undo asks again, and goes by nothing else.
    Unsure(Turn),
    No,
}

/// Records the tree. Nothing is added when it hasn't changed since the last checkpoint here.
pub fn checkpoint(root: &Path, label: &str) -> Option<Turn> {
    match checkpoint_told(root, label, |_| ()) {
        Saved::Yes(turn) => Some(turn),
        Saved::Unsure(_) | Saved::No => None,
    }
}

/// The same, telling `naming` the checkpoint each time git is about to name it. One given up
/// after that, unheard, may be there; one given up before it isn't.
pub fn checkpoint_told(root: &Path, label: &str, naming: impl FnMut(&Turn)) -> Saved {
    taken(root, label, naming).unwrap_or(Saved::No)
}

fn taken(root: &Path, label: &str, mut naming: impl FnMut(&Turn)) -> Option<Saved> {
    let (tree, left_out) = snapshot(root)?;
    let refs = Here::new(root).and_then(|here| here.refs);
    let last = (refs.as_deref()).and_then(|refs| turns_in(root, refs).pop());
    if let Some(turn) = last
        .as_ref()
        .filter(|turn| holds(root, turn, &tree, &left_out))
    {
        return Some(Saved::Yes(turn.clone()));
    }
    let refs = refs.unwrap_or_else(|| format!("{PLACES}{NOWHERE}/"));
    let latest = last.or_else(|| turns_in(root, &refs).pop());
    let commit = commit_of(root, &tree, &left_out, label)?;
    let first = latest.map_or(1, |t| t.number + 1);
    let mut turn = Turn {
        commit,
        number: first,
        label: titled(label).to_string(),
    };
    for number in first..first + TRIES {
        turn.number = number;
        naming(&turn);
        match named(root, &refs, &turn) {
            Some(true) => return Some(Saved::Yes(turn)),
            // Another's: the next number, unless nobody waits for it any more.
            Some(false) if !stopped() => {}
            Some(false) => return None,
            None => return Some(Saved::Unsure(turn)),
        }
    }
    None
}

/// Whether a checkpoint is of this very tree, and leaves out the same: one that doesn't say so of
/// a file that's come since would have it taken for the next turn's own.
fn holds(root: &Path, turn: &Turn, tree: &str, left_out: &LeftOut) -> bool {
    let spec = format!("{}^{{tree}}", turn.commit);
    git(root, &["rev-parse", &spec]).is_some_and(|t| t.trim() == tree)
        && LeftOut::at(root, &turn.commit) == *left_out
}

/// What a point is called: git skips empty lines to a commit's title, so with nothing there it had
/// none, or took what comes after.
fn titled(label: &str) -> &str {
    match label.trim() {
        "" => "Prompt",
        label => label,
    }
}

fn commit_of(root: &Path, tree: &str, left_out: &LeftOut, label: &str) -> Option<String> {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let by = format!("Cellix <cellix@localhost> {} +0000", now.ok()?.as_secs());
    let (label, left_out) = (titled(label), left_out.written());
    let point = format!("tree {tree}\nauthor {by}\ncommitter {by}{left_out}\n\n{label}\n");
    // `git commit-tree` writes no header of another's.
    let mut command = command(root);
    command.args(["hash-object", "-t", "commit", "-w", "--stdin"]);
    let said = said_by(command, None, Some(point.into_bytes()))?;
    Some(text_of(said).trim().to_string())
}

/// The tree as it is now, for a question about it: no checkpoint until `keep` makes it one, so a
/// question that's cancelled leaves none, and git clears it away in time.
pub fn pin(root: &Path, label: &str) -> Option<String> {
    let (tree, left_out) = snapshot(root)?;
    let last = turns(root).pop();
    let last = last.filter(|turn| holds(root, turn, &tree, &left_out));
    last.map_or_else(
        || commit_of(root, &tree, &left_out, label),
        |turn| Some(turn.commit),
    )
}

/// Makes what `pin` gave a checkpoint here, unless it's one, as the end of the turn that began at
/// `start`. That has to be one here already: no commit is made one for being named beside a turn
/// that can't be undone (codex-review).
pub fn keep(root: &Path, start: &str, commit: &str) -> Result<(), String> {
    taken_here(root, &[start])?;
    let refs = Here::new(root).and_then(|here| here.refs).ok_or(NO_ID)?;
    let turns = turns_in(root, &refs);
    if turns.iter().any(|turn| turn.commit == commit) {
        return Ok(());
    }
    let next = turns.last().map_or(1, |turn| turn.number + 1);
    let kept = claim(root, &refs, commit, next).map(|_| ());
    kept.ok_or_else(|| "Could not save the current state".into())
}

/// Gives `commit` the first checkpoint number from `first` that no other in `refs` has.
fn claim(root: &Path, refs: &str, commit: &str, first: u64) -> Option<u64> {
    (first..first + TRIES).find(|number| {
        let turn = Turn {
            commit: commit.to_string(),
            number: *number,
            label: String::new(),
        };
        named(root, refs, &turn) == Some(true)
    })
}

/// Every file an index has under the folder asked in, named from there.
const EVERY_FILE: [&str; 3] = ["ls-files", "-z", "."];

/// Takes out of a pass's index what an earlier checkpoint took in and a new one wouldn't: files
/// that aren't tracked and are ignored now, or too large. Git takes what's in an index for
/// tracked, so once there, a private file's new words went into every checkpoint after it was
/// ignored (#399). Done before anything is read, and again after (`Own::settle`). Says which.
fn leave_out(root: &Path, own: &mut Own, tracked: &BTreeSet<&[u8]>) -> Option<Vec<Vec<u8>>> {
    let has = git_with_index(root, &own.at, &EVERY_FILE)?;
    let taken_in: BTreeSet<&[u8]> = (fields(&has).into_iter())
        .filter(|name| !tracked.contains(name))
        .collect();
    if taken_in.is_empty() {
        return Some(Vec::new());
    }
    // With a rule it can't read, nothing here is looked at any further.
    let (ignored, _) = by_rules(root, Some(&own.at), &prefix(root)?, &["-c", "-i"])?;
    let ignored: BTreeSet<&[u8]> = fields(&ignored).into_iter().collect();
    let (mut out, mut names) = (Vec::new(), Vec::new());
    for name in taken_in {
        let large = || path_of(name).is_some_and(|path| is_large(&root.join(path)));
        if ignored.contains(name) || large() {
            out.extend(name);
            out.push(0);
            names.push(name.to_vec());
        }
    }
    drop_from(root, own, &out)?;
    Some(names)
}

/// The files above this folder that say how git writes files in it, as git takes their names.
fn rules_above(root: &Path) -> Option<Vec<OsString>> {
    let folders = from_top(root, Path::new(""))?.components().count();
    let above = (1..=folders).map(|count| {
        let name = format!("{}.gitattributes", "../".repeat(count));
        literal(Path::new(&name))
    });
    Some(above.collect())
}

/// The files git lists by the project's ignore rules, as `args` ask for them, by `index` or the
/// project's own, and what it passed over.
fn by_rules(
    root: &Path,
    index: Option<&Path>,
    from_top: &[u8],
    args: &[&str],
) -> Option<(Vec<u8>, Vec<Vec<u8>>)> {
    let mut command = command(root);
    command.args(["ls-files", "-z", "--exclude-standard"]);
    command.args(args).arg(".");
    if let Some(index) = index {
        command.env("GIT_INDEX_FILE", index);
    }
    let (said, warned) = said_and_warned(command)?;
    Some((said, unread(&warned, from_top)?))
}

/// The folders git couldn't open, by what it warned of, in a folder that's at `from_top` in the
/// repository: each with a `/` at its end, named from there. None where it says anything else, or
/// what isn't whole on its line. A rule it can't read is a warning too, wherever that's from, and
/// then it lists what the rule keeps out as any new file (codex-review on #399).
fn unread(warned: &[u8], from_top: &[u8]) -> Option<Vec<Vec<u8>>> {
    if warned.is_empty() {
        return Some(Vec::new());
    }
    let lines = warned.strip_suffix(b"\n")?.split(|byte| *byte == b'\n');
    lines
        .map(|line| {
            let name = line.strip_prefix(b"warning: could not open directory '")?;
            // The name ends where why it couldn't begins, which has no quote.
            let end = name.windows(3).rposition(|end| end == b"': ")?;
            // Git names it from the top.
            let name = name[..end].strip_prefix(from_top)?;
            name.ends_with(b"/").then(|| name.to_vec())
        })
        .collect()
}

/// What a point leaves out: files that were there, untracked, and ignored or too large. It's
/// written down with the point, by name only, as nothing says so later: the rules can be ignored
/// themselves, or be read another way (codex-review and claude-1 on #399). An undo never takes
/// such a file for one that wasn't there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum LeftOut {
    /// By their names from the point's folder as git gives them, a folder of which all was left
    /// out as one, with a `/` at its end.
    Said(BTreeSet<Vec<u8>>),
    /// A point from before 0.41.7, or with too many to write down.
    #[default]
    Unsaid,
}

impl LeftOut {
    /// A header of the point's commit, where no label can put one. What reads only the label, as
    /// older versions do, isn't told of it.
    const HEAD: &str = "\ncellix-left-out 1 ";
    /// The most that's written with a point.
    const MOST: usize = 512 * 1024;

    /// Of what git lists, and of what's known besides: files too large, and folders git couldn't
    /// open, whatever is in them.
    fn of<'a>(listed: impl Iterator<Item = &'a [u8]>, besides: Vec<Vec<u8>>) -> LeftOut {
        let listed: BTreeSet<&[u8]> = listed.collect();
        // Git also names the folders on the way to one it left out. Those stand right before what
        // they hold, and aren't left out themselves. That's so of its own list only: a folder it
        // names alone is left out whole, whatever else is known of a file in it.
        let mut after = listed.iter().skip(1);
        let own = listed.iter().filter(|name| {
            let next = after.next();
            !(name.ends_with(b"/") && next.is_some_and(|next| next.starts_with(name)))
        });
        let said = LeftOut::Said(own.map(|name| name.to_vec()).chain(besides).collect());
        if said.written().len() > LeftOut::MOST {
            return LeftOut::Unsaid;
        }
        said
    }

    /// As it stands after a point's other headers: how many, then each on a line of its own after
    /// a space, where a byte that's no plain letter or sign is `%` and its number.
    fn written(&self) -> String {
        use std::fmt::Write;
        let LeftOut::Said(names) = self else {
            return String::new();
        };
        let mut text = format!("{}{}", LeftOut::HEAD, names.len());
        for name in names {
            text.push_str("\n ");
            for byte in name {
                if (byte.is_ascii_graphic() || *byte == b' ') && *byte != b'%' {
                    text.push(char::from(*byte));
                } else {
                    let _ = write!(text, "%{byte:02x}");
                }
            }
        }
        text
    }

    /// What a point says. One that can't be read to its end says nothing.
    fn at(root: &Path, commit: &str) -> LeftOut {
        let said = git(root, &["cat-file", "commit", commit]).unwrap_or_default();
        LeftOut::read(&said).unwrap_or_default()
    }

    fn read(said: &str) -> Option<LeftOut> {
        // The headers are what stands before the first empty line, and it's there or they're cut.
        let headers = said.split_once("\n\n")?.0;
        let (_, own) = headers.split_once(LeftOut::HEAD)?;
        let mut lines = own.split('\n');
        let count = lines.next()?;
        let mut left_out = BTreeSet::new();
        for line in lines.map_while(|line| line.strip_prefix(' ')) {
            let mut name = Vec::new();
            let mut bytes = line.bytes();
            while let Some(byte) = bytes.next() {
                if byte == b'%' {
                    let digits = [bytes.next()?, bytes.next()?];
                    let digits = std::str::from_utf8(&digits).ok()?;
                    name.push(u8::from_str_radix(digits, 16).ok()?);
                } else {
                    name.push(byte);
                }
            }
            if name.is_empty() || !left_out.insert(name) {
                return None;
            }
        }
        (count.parse() == Ok(left_out.len())).then_some(LeftOut::Said(left_out))
    }

    /// Whether it says that `path` was left out, itself or with a folder it's in.
    fn says(&self, path: &Path) -> bool {
        let LeftOut::Said(names) = self else {
            return false;
        };
        let name = path.as_os_str().as_encoded_bytes().to_vec();
        // Git's names have `/` between folders on every system.
        #[cfg(windows)]
        let name: Vec<u8> = (name.into_iter())
            .map(|byte| if byte == b'\\' { b'/' } else { byte })
            .collect();
        let mut above = (name.iter().enumerate()).filter(|(_, byte)| **byte == b'/');
        names.contains(&name) || above.any(|(end, _)| names.contains(&name[..=end]))
    }

    /// Why a file the point hasn't may have been there all the same, if it may.
    fn doubt(&self, path: &Path) -> Result<(), String> {
        if *self == LeftOut::Unsaid {
            return Err("the point doesn't say whether it was there".into());
        }
        if self.says(path) {
            return Err("it was there, ignored or too large for the point".into());
        }
        Ok(())
    }
}

/// Takes files, each ended by a 0, out of a pass's index. One it hasn't is none the less gone.
fn drop_from(root: &Path, own: &mut Own, out: &[u8]) -> Option<()> {
    if !out.is_empty() {
        let args = ["update-index", "-z", "--force-remove", "--stdin"];
        own.write(root, &args, out)?;
    }
    Some(())
}

fn is_large(file: &Path) -> bool {
    fs::symlink_metadata(file).is_ok_and(|file| file.len() > LARGEST_UNTRACKED)
}

/// How long the look at whether a checkpoint was named may take.
const NAMED_MOST: Duration = Duration::from_secs(1);

/// Names a checkpoint by its number, where no other in `refs` has it: a ref is made only where
/// none is yet, so two checkpoints taken at once, as two agents prompting together, each get a
/// number, and neither replaces the other. Whether it's named now, or None where git can't say.
///
/// A git that failed or was ended may have named it all the same: a repository's own hook can
/// fail or hang once the ref is there (codex-review on #397). So then it's looked at.
fn named(root: &Path, refs: &str, turn: &Turn) -> Option<bool> {
    let name = format!("{refs}{:010}", turn.number);
    if git(root, &["update-ref", &name, &turn.commit, ""]).is_some() {
        return Some(true);
    }
    // Asked for a name, git gives those under it too, so each is looked at whole.
    let args = ["for-each-ref", "--format=%(refname) %(objectname)", &name];
    let said = Stop::aside(|| git_within(root, &args, &[], Some(NAMED_MOST)))?;
    let wanted = format!("{name} {}", turn.commit);
    Some(text_of(said).lines().any(|line| line == wanted))
}

/// Files that differ between a checkpoint and the tree now, without those that are only left out
/// now, being ignored or too large.
pub fn changed_since(root: &Path, commit: &str) -> Vec<Change> {
    let Some((tree, left_out)) = snapshot(root) else {
        return Vec::new();
    };
    let mut changes = differing(root, commit, &tree).unwrap_or_default();
    changes.retain(|change| !(change.status == 'D' && left_out.says(&change.path)));
    changes
}

/// Files that differ between a commit of the project's own and the tree now: one it has that
/// isn't tracked any more is deleted, as git says it.
pub fn changed_from(root: &Path, commit: &str) -> Vec<Change> {
    let tree = snapshot_tree(root);
    let changes = tree.and_then(|tree| differing(root, commit, &tree));
    changes.unwrap_or_default()
}

/// Files that differ between two checkpoints, as one turn changed them, without those the later
/// one says it only left out.
pub fn changed_between(root: &Path, from: &str, to: &str) -> Vec<Change> {
    let mut changes = differing(root, from, to).unwrap_or_default();
    if changes.iter().any(|change| change.status == 'D') {
        let left_out = LeftOut::at(root, to);
        changes.retain(|change| !(change.status == 'D' && left_out.says(&change.path)));
    }
    changes
}

/// The same, or None where git can't say: that's never the same as nothing differing.
pub fn differing(root: &Path, from: &str, to: &str) -> Option<Vec<Change>> {
    let args = [
        "diff-tree",
        "-r",
        // Named from this folder, and only what's in it, where it's under the repository's top.
        "--relative",
        "--no-renames",
        "--name-status",
        "-z",
        from,
        to,
    ];
    git_bytes(root, &args).map(|out| parse_name_status(&out))
}

/// Lines added and removed by file between two checkpoints.
pub fn numstat_between(root: &Path, from: &str, to: &str) -> HashMap<PathBuf, (usize, usize)> {
    let text = git(root, &["diff", "--numstat", from, to]).unwrap_or_default();
    parse_numstat(&text)
}

/// A file as it was at a commit, or empty if it didn't exist.
pub fn text_at(root: &Path, commit: &str, path: &Path) -> String {
    git_on(root, &["show"], &[at(commit, path)]).map_or_else(String::new, text_of)
}

/// Puts the tree back as it was at a checkpoint, after checkpointing it as it is now, so
/// the undo can itself be undone. Returns how many files changed, or why none did: a line for
/// each file in the way.
pub fn restore(root: &Path, commit: &str) -> Result<usize, String> {
    taken_here(root, &[commit])?;
    let undo = Undo::new(root, "Before undoing a turn")?;
    let changes = differing(root, commit, &undo.redo.commit).ok_or(NO_DIFF)?;
    undo.same_rules(&[commit], &changes)?;
    let saved = saved(root, commit)?;
    let left_out = LeftOut::at(root, commit);
    // All of them are looked at, and what goes back is read, before any is written: with one
    // refused, none is.
    let look = |change: &Change| {
        let name = change.path.display();
        if !change.carried {
            return Err(format!("{name}: {UNNAMEABLE}"));
        }
        let way = "put it aside, then undo again";
        standing(root, &change.path).map_err(|why| format!("{why}: {way}"))?;
        let said = |why: String| format!("{name}: {why}");
        let was = undo.side(&saved, change, 'A').map_err(said)?;
        let (seen, now) = undo.here(&change.path).map_err(said)?;
        if now == was {
            return Ok(None);
        }
        undo.may_go(&change.path, &seen, now.as_ref())
            .map_err(|why| format!("{name}: {why}: {way}"))?;
        if was.is_none() {
            let sure = left_out.doubt(&change.path);
            sure.map_err(|why| format!("{name}: {why}: {way}"))?;
        }
        Ok(Some((seen, was)))
    };
    let (mut ready, mut refused) = (Vec::new(), Vec::new());
    for change in &changes {
        match look(change) {
            Ok(Some((seen, was))) => ready.push((change, seen, was)),
            Ok(None) => {}
            Err(why) => refused.push(why),
        }
    }
    if !refused.is_empty() {
        return Err(refused.join("\n"));
    }
    for (done, (change, seen, was)) in ready.iter().enumerate() {
        undo.put_back(&change.path, seen, was).map_err(|e| {
            let before = match done {
                0 => String::new(),
                1 => "; 1 file was put back before it".into(),
                n => format!("; {n} files were put back before it"),
            };
            format!("{}: {e}{before}", change.path.display())
        })?;
    }
    Ok(ready.len())
}

/// What's said where git can't compare two points.
const NO_DIFF: &str = "Git can't say what changed, so nothing was";

/// A file an undo left as it is, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Left {
    pub path: PathBuf,
    pub why: String,
}

/// What undoing one turn did: how many files it put back, and those it left as they are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TurnUndone {
    pub files: usize,
    pub left: Vec<Left>,
}

/// A file in a checkpoint or on disk, a link by what it leads to. Whether it can be run is part
/// of it where git records that, and is never so where it doesn't.
#[derive(PartialEq, Eq)]
enum Side {
    File(Vec<u8>, bool),
    Link(Vec<u8>),
}

/// What a checkpoint holds, each with its mode.
fn saved(root: &Path, commit: &str) -> Result<Held, String> {
    held(root, &["ls-tree", "-r", "-z", commit])
}

/// An undo under way: the point it can be taken back to, and what that point holds.
struct Undo<'a> {
    root: &'a Path,
    redo: Turn,
    holds: Held,
    /// This folder from the repository's top.
    top: PathBuf,
    /// Whether git records if a file can be run here.
    runs: bool,
}

impl<'a> Undo<'a> {
    fn new(root: &'a Path, label: &str) -> Result<Self, String> {
        let redo = checkpoint(root, label).ok_or("Could not save the current state")?;
        let recorded = git(root, &["config", "--type=bool", "--get", "core.filemode"]);
        Ok(Self {
            root,
            holds: saved(root, &redo.commit)?,
            redo,
            top: from_top(root, Path::new("")).ok_or("Git can't say where this folder is")?,
            runs: cfg!(unix) && recorded.is_none_or(|said| said.trim() != "false"),
        })
    }

    /// Refuses where a `.gitattributes` on the way to a file in `changes` isn't the same in each
    /// of `points`, in the point to redo and on disk. A point holds a file in git's form, and
    /// only the rules of its time say how it stood: by others its line endings come out wrong, or
    /// what a filter left of a document takes its place (codex-review). It's asked once, before
    /// anything is written, so no undo goes by rules it changed itself.
    fn same_rules(&self, points: &[&str], changes: &[Change]) -> Result<(), String> {
        let files: BTreeSet<PathBuf> = (changes.iter())
            .flat_map(|change| {
                let file = self.top.join(&change.path);
                let above: Vec<_> = file.ancestors().skip(1).map(Path::to_path_buf).collect();
                above
            })
            .map(|folder| folder.join(".gitattributes"))
            .collect();
        let whole = |commit: &str| {
            let args = ["ls-tree", "-r", "-z", "--full-tree", commit];
            held(self.root, &args)
        };
        let redo = whole(&self.redo.commit)?;
        let points = (points.iter())
            .map(|commit| whole(commit))
            .collect::<Result<Vec<_>, _>>()?;
        let top = path_said(self.root, &["rev-parse", "--show-toplevel"])
            .ok_or("Git can't say where this folder is")?;
        for file in files {
            let kept = redo.get(&file);
            let same = points.iter().all(|point| point.get(&file) == kept)
                && self.stands_as(&top, &file, kept.map(String::as_str));
            if !same {
                return Err(format!(
                    "{} isn't what it was then, and it says how git writes files; use git",
                    file.display()
                ));
            }
        }
        Ok(())
    }

    /// Whether a file on disk, named from the top, is what a point has under `meta`.
    fn stands_as(&self, top: &Path, file: &Path, meta: Option<&str>) -> bool {
        let found = match fs::symlink_metadata(top.join(file)) {
            Err(e) => {
                let gone = matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory);
                return gone && meta.is_none();
            }
            Ok(found) => found,
        };
        let Some(meta) = meta.filter(|_| found.is_file()) else {
            return false;
        };
        let now = git_on(top, &["hash-object", "--"], &[file.into()]).map(text_of);
        now.is_some_and(|now| meta.split(' ').nth(2) == Some(now.trim()))
    }

    /// A file as `saved` has it, or None where `change` says it wasn't there, as `gone` stands
    /// for: 'A' in the earlier of the two it's between, 'D' in the later. Git failing to give one
    /// is never taken for there being none, which would have the person's file removed.
    fn side(&self, saved: &Held, change: &Change, gone: char) -> Result<Option<Side>, String> {
        match saved.get(&change.path) {
            Some(meta) => self.held_as(&change.path, meta).map(Some),
            None if change.status == gone => Ok(None),
            None => Err("git can't say what it was".into()),
        }
    }

    /// What a checkpoint holds of a file under `meta`, its mode and object: as a checkout would
    /// write it out, with its line endings and encoding. One a filter changes is refused: what's
    /// kept of it isn't the file, and no filter is run here.
    fn held_as(&self, path: &Path, meta: &str) -> Result<Side, String> {
        let mut meta = meta.split(' ');
        let (mode, blob) = (meta.next(), meta.nth(1).unwrap_or_default());
        const NO_TEXT: &str = "git can't give its text as it was";
        match mode {
            Some(mode @ ("100644" | "100755")) => {
                match attributes(self.root, path, false) {
                    Some([None, ..]) => {}
                    Some([Some(name), ..]) => {
                        return Err(format!(
                            "git filters it ({name}), so the point to redo doesn't hold the file itself"
                        ));
                    }
                    None => return Err("git can't say whether it filters it".into()),
                }
                // Attributes go by the name from the top.
                let mut named = OsString::from("--path=");
                named.push(self.top.join(path));
                let args = ["cat-file", "--filters"];
                let text = git_on(self.root, &args, &[named, blob.into()]).ok_or(NO_TEXT)?;
                Ok(Side::File(text, self.runs && mode == "100755"))
            }
            Some("120000") => {
                let to = git_bytes(self.root, &["cat-file", "blob", blob]);
                Ok(Side::Link(to.ok_or(NO_TEXT)?))
            }
            _ => Err("it was no file".into()),
        }
    }

    /// What stands at `path` now, as seen and by what it holds. A link is itself, never the file
    /// it leads to.
    fn here(&self, path: &Path) -> Result<(OnDisk, Option<Side>), String> {
        let file = self.root.join(path);
        if standing(self.root, path).is_err() {
            let folder = fs::symlink_metadata(&file).is_ok_and(|at| at.is_dir());
            return Err(if folder {
                "a folder is in its place now".into()
            } else {
                "a folder above it isn't one now".into()
            });
        }
        let unread = |e: std::io::Error| format!("it can't be read: {e}");
        let seen = on_disk(&file).map_err(unread)?;
        let side = match &seen {
            OnDisk::Nothing => None,
            OnDisk::Link(to) => Some(Side::Link(to.as_encoded_bytes().to_vec())),
            OnDisk::File { mode, text } => {
                let bytes = fs::read(&file).map_err(unread)?;
                if Sha256::digest(&bytes)[..] != text[..] {
                    return Err("it's being written now".into());
                }
                Some(Side::File(bytes, self.runs && mode & 0o100 != 0))
            }
        };
        Ok((seen, side))
    }

    /// Whether what stands at `path` can be written over or taken away: only where the point to
    /// redo holds just that, or it would be gone for good. A point leaves out what's large or
    /// ignored, and git can keep a file in another form than it stands in (codex-review).
    fn may_go(&self, path: &Path, seen: &OnDisk, now: Option<&Side>) -> Result<(), String> {
        let Some(now) = now else {
            return Ok(());
        };
        let held = (self.holds.get(path))
            .ok_or("it isn't in the point to redo, being too large or ignored")?;
        if self.held_as(path, held)? != *now {
            return Err("the point to redo doesn't hold it as it stands".into());
        }
        let read_only = matches!(seen, OnDisk::File { .. })
            && fs::symlink_metadata(self.root.join(path))
                .map_err(|e| format!("it can't be read: {e}"))?
                .permissions()
                .readonly();
        if read_only {
            return Err("it's read-only".into());
        }
        Ok(())
    }

    /// Puts a file back in place of what was seen there, or takes that away, by its own name and
    /// never through a link. Of the mode of a file that's there, only whether it can be run
    /// changes, and only where git records that.
    fn put_back(&self, path: &Path, seen: &OnDisk, was: &Option<Side>) -> Result<(), String> {
        let put = match was {
            None => take_away(self.root, path, seen),
            Some(Side::File(text, runs)) => {
                let mode = match seen {
                    OnDisk::File { mode, .. } if cfg!(unix) => Some(self.mode(*mode, *runs)),
                    _ => None,
                };
                let new = New::File(text.clone(), *runs, mode);
                replace(self.root, path, &new, seen)
            }
            Some(Side::Link(to)) => {
                let to = path_of(to).ok_or(UNNAMEABLE)?;
                replace(self.root, path, &New::Link(to), seen)
            }
        };
        put.map_err(|e| format!("it couldn't be written: {e}"))
    }

    /// The mode a file has, made to run or not. Whoever may read it may run it, as git does.
    fn mode(&self, mode: u32, runs: bool) -> u32 {
        let mode = mode & 0o7777;
        match (self.runs, runs, mode & 0o100 != 0) {
            (true, true, false) => mode | ((mode & 0o444) >> 2),
            (true, false, true) => mode & !0o111,
            _ => mode,
        }
    }

    /// What to put back of one file a turn changed, from `then` to what it `was`, over what's
    /// there `now`: all of it where nothing touched the file since, and else the turn's change
    /// taken out of it, where the two don't overlap.
    fn without(
        &self,
        now: &Option<Side>,
        then: &Option<Side>,
        was: Option<Side>,
    ) -> Result<Option<Side>, String> {
        if now == then {
            return Ok(was);
        }
        match (now, then, &was) {
            // A later change of whether it runs, alone or with others, would be lost.
            (Some(Side::File(_, now)), Some(Side::File(_, then)), _) if now != then => {
                Err("whether it can be run was changed since".into())
            }
            (Some(Side::File(now, _)), Some(Side::File(then, _)), Some(Side::File(was, runs))) => {
                Ok(Some(Side::File(merged(now, then, was)?, *runs)))
            }
            (Some(Side::Link(_)), Some(Side::File(..)), _) => Err("it's a link now".into()),
            (None, _, _) => Err("it was deleted since".into()),
            _ => Err("it was changed since".into()),
        }
    }
}

/// `ours` with what `base` to `theirs` did put on it, as git's three-way file merge does, or why
/// it can't be.
fn merged(ours: &[u8], base: &[u8], theirs: &[u8]) -> Result<Vec<u8>, String> {
    let failed = || "it was changed since, and git can't take the turn's change out".to_string();
    let dir = scratch().ok_or_else(failed)?;
    let files = [("ours", ours), ("base", base), ("theirs", theirs)];
    for (name, bytes) in files {
        fs::write(dir.path().join(name), bytes).map_err(|_| failed())?;
    }
    let output = Command::new("git")
        .current_dir(dir.path())
        .args(["merge-file", "-p", "--quiet", "ours", "base", "theirs"])
        .output()
        .map_err(|_| failed())?;
    match output.status.code() {
        Some(0) => Ok(output.stdout),
        // How many conflicts there were; above that, git failed, as on a file that's no text.
        Some(1..=127) => Err("later work changed the same lines".into()),
        _ => Err(failed()),
    }
}

/// A folder of its own under the system's temporary one, for a merge's three files, which are
/// the person's: made new, at a name nobody could have taken first, closed to everyone else, and
/// gone when dropped. `tempfile` alone leaves a folder as open as the umask does. One named for the process, as it was, in the shared temporary folder on
/// Linux, could be one another account made first, or a link, and the files went into it
/// (0.40.1).
fn scratch() -> Option<tempfile::TempDir> {
    let mut made = tempfile::Builder::new();
    made.prefix("cellix-undo-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        made.permissions(fs::Permissions::from_mode(0o700));
    }
    made.tempdir().ok()
}

/// Takes back what one turn wrote, and nothing else: each file it changed between its
/// checkpoint `before` and `after`, the next one (the tree now for the latest turn), goes back
/// as it was before the turn. What came after, in other files or other lines of the same file,
/// stays: a file changed since has the turn's change taken out of it, as a reverse patch, and
/// one whose later changes touch the same lines is left as it is and named. The tree is
/// checkpointed first, so the undo can itself be undone.
pub fn undo_turn(root: &Path, before: &str, after: Option<&str>) -> Result<TurnUndone, String> {
    let handed: Vec<&str> = [Some(before), after].into_iter().flatten().collect();
    taken_here(root, &handed)?;
    let undo = Undo::new(root, "Before undoing a turn")?;
    let after = after.unwrap_or(&undo.redo.commit);
    let mut undone = TurnUndone::default();
    let (saved_before, saved_after) = (saved(root, before)?, saved(root, after)?);
    let changes = differing(root, before, after).ok_or(NO_DIFF)?;
    undo.same_rules(&[before, after], &changes)?;
    let (left_before, left_after) = (LeftOut::at(root, before), LeftOut::at(root, after));
    // What each goes back to is made out before any is written.
    let ready: Vec<_> = (changes.iter())
        .map(|change| {
            if !change.carried {
                return Err(UNNAMEABLE.to_string());
            }
            let was = undo.side(&saved_before, change, 'A')?;
            let then = undo.side(&saved_after, change, 'D')?;
            let (seen, now) = undo.here(&change.path)?;
            // Gone back already, by the person or another undo: there's nothing to do.
            if now == was {
                return Ok(None);
            }
            undo.may_go(&change.path, &seen, now.as_ref())?;
            if was.is_none() {
                left_before.doubt(&change.path)?;
            }
            if then.is_none() {
                if left_after.says(&change.path) {
                    return Err("the turn didn't delete it: it was ignored or too large".into());
                }
                left_after.doubt(&change.path)?;
            }
            Ok(Some((seen, undo.without(&now, &then, was)?)))
        })
        .collect();
    for (change, ready) in changes.into_iter().zip(ready) {
        let put = ready.and_then(|ready| match ready {
            Some((seen, wanted)) => undo.put_back(&change.path, &seen, &wanted).map(|()| 1),
            None => Ok(0),
        });
        match put {
            Ok(files) => undone.files += files,
            Err(why) => undone.left.push(Left {
                path: change.path,
                why,
            }),
        }
    }
    Ok(undone)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::repo;

    /// A repository's own hook that hangs once git has named the checkpoint: given up then, the
    /// checkpoint is there, and is said to be, as it's of the tree before the prompt. A hook
    /// that only fails there doesn't have a second one made (codex-review on #397).
    #[cfg(unix)]
    #[test]
    fn a_checkpoint_named_before_its_git_was_ended_is_found() {
        use std::os::unix::fs::PermissionsExt;
        let dir = repo();
        let root = dir.path().canonicalize().unwrap();
        let hung = root.join(".git/hung");
        let hook = root.join(".git/hooks/reference-transaction");
        fs::create_dir_all(hook.parent().unwrap()).unwrap();
        let write = |then: &str| {
            let script =
                format!("#!/bin/sh\ncat > /dev/null\n[ \"$1\" = committed ] || exit 0\n{then}\n");
            fs::write(&hook, script).unwrap();
            fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        };
        write(&format!("echo > '{}'; sleep 60", hung.display()));
        fs::write(root.join("new.txt"), "new\n").unwrap();
        let stop = Stop::default();
        let (told, naming) = std::sync::mpsc::channel();
        let work = {
            let (stop, root) = (stop.clone(), root.clone());
            std::thread::spawn(move || {
                stop.over(|| {
                    checkpoint_told(&root, "Hung", |turn| told.send(turn.clone()).unwrap())
                })
            })
        };
        let began = std::time::Instant::now();
        while !hung.exists() {
            assert!(began.elapsed() < Duration::from_secs(30), "never hung");
            std::thread::sleep(Duration::from_millis(10));
        }
        stop.stop();
        let Saved::Yes(turn) = work.join().unwrap() else {
            panic!("it's there, and wasn't found");
        };
        let named = naming.try_iter().collect::<Vec<_>>();
        assert_eq!(named, std::slice::from_ref(&turn));
        assert_eq!(turns(&root), [turn]);
        write("exit 1");
        fs::write(root.join("new.txt"), "newer\n").unwrap();
        assert!(checkpoint(&root, "Failed after").is_some());
        assert_eq!(turns(&root).len(), 2);
    }

    /// Waits for a second to begin, so there's most of one to change a file twice in.
    fn a_second_begins() {
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let into = Duration::from_nanos(u64::from(now.unwrap().subsec_nanos()));
        std::thread::sleep(Duration::from_millis(1020) - into.min(Duration::from_secs(1)));
    }

    fn second_changed(file: &Path) -> u64 {
        let changed = fs::metadata(file).unwrap().modified().unwrap();
        let since = changed.duration_since(SystemTime::UNIX_EPOCH);
        since.unwrap().as_secs()
    }

    /// Has a checkpoint that takes over a second read a file that's changed again in the second
    /// it was read, to words as long. The next checkpoint has it as it is: git took it as read,
    /// and an undo would have written the words before (#404). With `ended`, the long one is
    /// ended once it has read the file and before it's done. A machine that's too slow for both
    /// changes to be in one second tries again.
    #[cfg(unix)]
    fn changed_in_the_second_it_was_read(ended: bool) {
        for _ in 0..10 {
            let dir = repo();
            let root = dir.path().canonicalize().unwrap();
            let own = root.join(".git");
            let file = root.join("a.txt");
            fs::write(&file, "000\n").unwrap();
            fs::write(root.join("z.txt"), "before\n").unwrap();
            assert!(checkpoint(&root, "Both known").is_some());
            // The other one, which git comes to after it, takes over a second. A new one, which
            // it comes to last, never ends by itself within the test's time.
            let slow = "echo \"$GIT_INDEX_FILE\" > .git/slow; sleep 1.3; cat";
            git(&root, &["config", "filter.slow.clean", slow]).unwrap();
            let hangs = "echo > .git/hung; sleep 60; cat";
            git(&root, &["config", "filter.hangs.clean", hangs]).unwrap();
            fs::create_dir_all(own.join("info")).unwrap();
            let rules = "z.txt filter=slow\nnew.txt filter=hangs\n";
            fs::write(own.join("info/attributes"), rules).unwrap();
            if ended {
                fs::write(root.join("new.txt"), "new\n").unwrap();
            }
            fs::write(root.join("z.txt"), "after\n").unwrap();
            a_second_begins();
            fs::write(&file, "111\n").unwrap();
            let read_in = second_changed(&file);
            let stop = Stop::default();
            let work = {
                let (root, stop) = (root.clone(), stop.clone());
                std::thread::spawn(move || stop.over(|| checkpoint(&root, "Long")))
            };
            let began = std::time::Instant::now();
            let comes = |name: &str| {
                while !own.join(name).exists() {
                    assert!(began.elapsed() < Duration::from_secs(30), "no {name}");
                    std::thread::sleep(Duration::from_millis(5));
                }
            };
            comes("slow");
            fs::write(&file, "222\n").unwrap();
            if ended {
                comes("hung");
                stop.stop();
            }
            let long = work.join().unwrap();
            assert_eq!(long.is_none(), ended);
            // Killed at any moment, it can't have left the shared one dated too late.
            let used = fs::read_to_string(own.join("slow")).unwrap();
            assert!(used.contains("cellix-index-"), "on the shared one: {used}");
            // What it had read by then, by the index it left.
            let index = own.join(SHARED);
            let had = git_with_index(&root, &index, &["show", ":a.txt"]);
            if second_changed(&file) != read_in || had.as_deref() != Some(b"111\n") {
                continue;
            }
            fs::remove_file(own.join("info/attributes")).unwrap();
            let next = checkpoint(&root, "The next").expect("a checkpoint");
            let has = git(&root, &["show", &format!("{}:a.txt", next.commit)]);
            assert_eq!(has.as_deref(), Some("222\n"));
            return;
        }
        panic!("never both changes in one second");
    }

    #[cfg(unix)]
    #[test]
    fn a_file_changed_in_the_second_it_was_read_is_in_the_next_checkpoint() {
        changed_in_the_second_it_was_read(false);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_changed_as_an_ended_checkpoint_read_it_is_in_the_next() {
        changed_in_the_second_it_was_read(true);
    }

    /// The first checkpoint begins with the project's own index, and with its date: a file
    /// changed in the second it was staged is in it as it is, not as staged (#404).
    #[test]
    fn a_file_changed_in_the_second_it_was_staged_is_in_the_first_checkpoint() {
        for _ in 0..10 {
            let dir = repo();
            let root = dir.path();
            let file = root.join("a.txt");
            a_second_begins();
            fs::write(&file, "111\n").unwrap();
            git(root, &["add", "a.txt"]).unwrap();
            let staged_in = second_changed(&root.join(".git/index"));
            fs::write(&file, "222\n").unwrap();
            if second_changed(&file) != staged_in {
                continue;
            }
            std::thread::sleep(Duration::from_millis(1100));
            let first = checkpoint(root, "The first").expect("a checkpoint");
            let had = git(root, &["show", &format!("{}:a.txt", first.commit)]);
            assert_eq!(had.as_deref(), Some("222\n"));
            return;
        }
        panic!("never staged and changed in one second");
    }

    /// An index from before, dated by git as it was done, can hold a file as it was with nothing
    /// to show for it: the project's own after a long add, or an older version's. The first
    /// checkpoint looks into each file, so it has it as it stands, and so has the next (#404).
    #[test]
    fn an_index_dated_too_late_is_looked_through() {
        let dir = repo();
        let root = dir.path();
        let own = root.join(".git");
        // Whether a file was changed is told by its size and time alone, so it can be shown here.
        git(root, &["config", "core.trustctime", "false"]).unwrap();
        let file = root.join("a.txt");
        fs::write(&file, "111\n").unwrap();
        let changed = fs::metadata(&file).unwrap().modified().unwrap();
        git(root, &["add", "a.txt"]).unwrap();
        fs::write(&file, "222\n").unwrap();
        let at = |path: &Path, moment: SystemTime| {
            let file = fs::OpenOptions::new().write(true).open(path).unwrap();
            file.set_modified(moment).unwrap();
        };
        at(&file, changed);
        let late = changed + Duration::from_secs(5);
        at(&own.join("index"), late);
        fs::copy(own.join("index"), own.join("cellix-index")).unwrap();
        at(&own.join("cellix-index"), late);
        let missed = git(root, &["diff", "--name-only", "a.txt"]).unwrap();
        assert_eq!(missed, "", "git sees it, so this shows nothing");
        for label in ["The first", "The next"] {
            let turn = checkpoint(root, label).unwrap();
            assert_eq!(text_at(root, &turn.commit, Path::new("a.txt")), "222\n");
        }
        // Looked through once: what's kept says so.
        let kept = fs::metadata(own.join(SHARED)).unwrap().modified().unwrap();
        assert!(kept > never() + Duration::from_secs(60));
    }

    /// A copy is dated as what was copied, though another takes its place on the way.
    #[test]
    fn a_copied_index_has_its_own_date() {
        let dir = tempfile::tempdir().unwrap();
        let shared = dir.path().join(SHARED);
        let write = |path: &Path, words: &str, seconds: u64| {
            fs::write(path, words).unwrap();
            let file = fs::OpenOptions::new().write(true).open(path).unwrap();
            file.set_modified(never() + Duration::from_secs(seconds))
                .unwrap();
        };
        write(&shared, "newer", 2000);
        let seed = fs::File::open(&shared).unwrap();
        let other = dir.path().join("other");
        write(&other, "older", 1000);
        // Windows can refuse this while the other is open; then there's nothing to mix up.
        let _ = fs::rename(&other, &shared);
        let mut own = Own::new(dir.path());
        own.copy(seed, true).unwrap();
        assert_eq!(fs::read_to_string(&own.at).unwrap(), "newer");
        let dated = fs::metadata(&own.at).unwrap().modified().unwrap();
        assert_eq!(dated, never() + Duration::from_secs(2000));
        let at = own.at.clone();
        drop(own);
        assert!(!at.exists());
    }

    /// Only what a pass named for itself is cleared away, and only once its process is gone.
    #[cfg(unix)]
    #[test]
    fn only_what_a_killed_pass_left_is_cleared_away() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        let mut ended = Command::new("true").spawn().unwrap();
        let gone = ended.id();
        ended.wait().unwrap();
        let moment = "1798200000000000000";
        let left = [
            format!("{OWN}{gone}-0-{moment}"),
            format!("{OWN}{gone}-1-{moment}.lock"),
        ];
        let kept = [
            format!("{OWN}{}-0-{moment}", std::process::id()),
            format!("{OWN}{gone}"),
            format!("{OWN}{gone}-backup"),
            format!("{OWN}{gone}-0-{moment}-backup"),
            format!("{OWN}{gone}-0-{moment}.lock.old"),
            format!("{OWN}{gone}-00-{moment}"),
            format!("{OWN}{gone}-0-12"),
            format!("{OWN}0-0-{moment}"),
            SHARED.to_string(),
            "cellix-index".to_string(),
        ];
        for name in left.iter().chain(&kept) {
            fs::write(at(name), "").unwrap();
        }
        let link = at(&format!("{OWN}{gone}-2-{moment}"));
        std::os::unix::fs::symlink(at("cellix-index"), &link).unwrap();
        clear_left(dir.path(), Duration::from_secs(600));
        assert!(left.iter().all(|name| at(name).exists()), "too soon");
        clear_left(dir.path(), Duration::ZERO);
        for name in &left {
            assert!(!at(name).exists(), "{name} is left");
        }
        for name in &kept {
            assert!(at(name).exists(), "{name} is gone");
        }
        assert!(link.symlink_metadata().is_ok(), "the link is gone");
    }

    /// Only what a killed pass leaves goes, each where it leaves it: an index is a file beside the
    /// project's own, a store a folder among its objects. What has such a name elsewhere, or is
    /// something else, stays with all that's in it (codex-review on #406).
    #[cfg(unix)]
    #[test]
    fn what_only_looks_like_a_killed_passs_stays() {
        let dir = tempfile::tempdir().unwrap();
        let mut ended = Command::new("true").spawn().unwrap();
        let gone = ended.id();
        ended.wait().unwrap();
        let name = |prefix: &str, count: u32, end: &str| {
            format!("{prefix}{gone}-{count}-1798200000000000000{end}")
        };
        let place = |place: &str| {
            let at = dir.path().join(place);
            fs::create_dir(&at).unwrap();
            at
        };
        let (git_dir, objects) = (place("git"), place("objects"));
        let folder = |at: &Path, name: String| {
            fs::create_dir_all(at.join(&name).join("ab")).unwrap();
            fs::write(at.join(&name).join("ab/words"), "words").unwrap();
            at.join(name)
        };
        let file = |at: &Path, name: String| {
            fs::write(at.join(&name), "words").unwrap();
            at.join(name)
        };
        let left = [
            file(&git_dir, name(OWN, 0, "")),
            file(&git_dir, name(OWN, 1, ".lock")),
            folder(&objects, name(STORE, 0, "")),
        ];
        let mine = format!("{STORE}{}-0-1798200000000000000", std::process::id());
        let link = objects.join(name(STORE, 9, ""));
        let elsewhere = folder(dir.path(), "elsewhere".into());
        std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
        let kept = [
            folder(&git_dir, name(OWN, 2, "")).join("ab/words"),
            folder(&git_dir, name(OWN, 3, ".lock")).join("ab/words"),
            folder(&git_dir, name(STORE, 1, "")).join("ab/words"),
            file(&git_dir, name(STORE, 2, "")),
            file(&git_dir, name(STORE, 3, ".lock")),
            file(&objects, name(STORE, 3, "")),
            file(&objects, name(STORE, 4, ".lock")),
            folder(&objects, name(STORE, 5, ".lock")).join("ab/words"),
            folder(&objects, name(STORE, 6, "-old")).join("ab/words"),
            folder(&objects, mine).join("ab/words"),
            file(&objects, name(OWN, 4, "")),
            file(&objects, name(OWN, 5, ".lock")),
            folder(&objects, name(OWN, 6, "")).join("ab/words"),
            elsewhere.join("ab/words"),
            link,
        ];
        let clear = |least: Duration| {
            clear_left(&git_dir, least);
            clear_stores(&objects, least);
        };
        clear(Duration::from_secs(600));
        assert!(left.iter().all(|left| left.exists()), "too soon");
        clear(Duration::ZERO);
        for left in &left {
            assert!(!left.exists(), "{} is left", left.display());
        }
        for kept in &kept {
            assert!(kept.exists(), "{} is gone", kept.display());
        }
    }

    /// A checkpoint given up ends its git and the filter that hung it, leaves no lock for the
    /// next to wait on and makes no checkpoint, and the one after it is taken as ever (#397).
    #[cfg(unix)]
    #[test]
    fn a_checkpoint_given_up_ends_its_git_and_leaves_nothing() {
        let dir = repo();
        let root = dir.path().canonicalize().unwrap();
        let own = root.join(".git");
        // Says its number once it runs, then waits for a file, a minute at most.
        let filter = "echo $$ > .git/hung; n=0; \
            while [ ! -f .git/go ] && [ $n -lt 1200 ]; do sleep 0.05; n=$((n+1)); done; cat";
        git(&root, &["config", "filter.slow.clean", filter]).unwrap();
        fs::create_dir_all(own.join("info")).unwrap();
        fs::write(own.join("info/attributes"), "* filter=slow\n").unwrap();
        fs::write(root.join("new.txt"), "new\n").unwrap();
        let stop = crate::Stop::default();
        let work = {
            let (stop, root) = (stop.clone(), root.clone());
            std::thread::spawn(move || stop.over(|| checkpoint(&root, "Given up")))
        };
        let began = std::time::Instant::now();
        let hung = loop {
            let said = fs::read_to_string(own.join("hung")).unwrap_or_default();
            if said.ends_with('\n') {
                break said.trim().to_string();
            }
            assert!(began.elapsed() < Duration::from_secs(30), "never hung");
            std::thread::sleep(Duration::from_millis(10));
        };
        let held = || IndexLock::take(&own.join(SHARED)).is_err();
        assert!(held(), "it held its lock");
        let asked = std::time::Instant::now();
        stop.stop();
        assert_eq!(work.join().unwrap(), None);
        assert!(asked.elapsed() < Duration::from_secs(10), "waited for it");
        // Ended a moment ago, it may still be waiting to be reaped by whoever has it now.
        let runs = || {
            let said = Command::new("ps")
                .args(["-o", "stat=", "-p", &hung])
                .output();
            let said = text_of(said.unwrap().stdout);
            !said.trim().is_empty() && !said.trim().starts_with('Z')
        };
        while runs() {
            assert!(asked.elapsed() < Duration::from_secs(20), "it runs on");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!held(), "its lock is left");
        assert!(turns(&root).is_empty());
        fs::write(own.join("go"), "").unwrap();
        assert!(checkpoint(&root, "The next").is_some());
        assert_eq!(turns(&root).len(), 1);
    }

    /// A file small enough for a checkpoint, then ignored and changed, as a private one is once
    /// it's noticed. Gives the project with a checkpoint from before and one from after.
    fn ignored_since() -> (tempfile::TempDir, PathBuf, Turn, Turn) {
        let dir = repo();
        let root = dir.path().canonicalize().unwrap();
        fs::write(root.join("keys.env"), "old words\n").unwrap();
        let before = checkpoint(&root, "Before").unwrap();
        fs::write(root.join(".gitignore"), "keys.env\n").unwrap();
        fs::write(root.join("keys.env"), "new and private\n").unwrap();
        fs::write(root.join("page.txt"), "the agent's\n").unwrap();
        let after = checkpoint(&root, "After").unwrap();
        (dir, root, before, after)
    }

    /// What's ignored now is in no checkpoint taken now, though one before it had it: a
    /// checkpoint's index kept it, and git went on taking in what it held.
    #[test]
    fn a_file_ignored_since_the_last_checkpoint_isnt_in_the_next() {
        let (_dir, root, _, after) = ignored_since();
        let has = git(&root, &["ls-tree", "-r", "--name-only", &after.commit]).unwrap();
        assert!(has.contains("page.txt"), "{has}");
        assert!(
            !has.contains("keys.env"),
            "the ignored file is in it: {has}"
        );
        // Nor are its words in `.git` at all.
        let blob = git(&root, &["hash-object", "keys.env"]).unwrap();
        assert_eq!(git(&root, &["cat-file", "-e", blob.trim()]), None);
    }

    /// And undoing the turn it was ignored in leaves its words as they are now.
    #[test]
    fn an_undo_leaves_a_file_ignored_since_as_it_is() {
        let (_dir, root, before, after) = ignored_since();
        let done = undo_turn(&root, &before.commit, Some(&after.commit));
        assert!(
            !root.join("page.txt").exists(),
            "nothing was undone: {done:?}"
        );
        let words = fs::read_to_string(root.join("keys.env")).unwrap();
        assert_eq!(words, "new and private\n", "{done:?}");
    }

    fn has(root: &Path, turn: &Turn, name: &str) -> bool {
        let args = ["ls-tree", "-r", "--name-only", &turn.commit];
        let files = git(root, &args).unwrap();
        files.lines().any(|file| file == name)
    }

    /// Nor is one said to be deleted, by the turn it was ignored in or since.
    #[test]
    fn a_file_ignored_since_isnt_said_to_be_deleted() {
        let (_dir, root, before, after) = ignored_since();
        for changes in [
            changed_since(&root, &before.commit),
            changed_between(&root, &before.commit, &after.commit),
        ] {
            let mut said: Vec<_> = changes.iter().map(|c| (c.status, &*c.path)).collect();
            said.sort();
            let made = [".gitignore", "page.txt"].map(|name| ('A', Path::new(name)));
            assert_eq!(said, made);
        }
    }

    /// One that's grown too large goes the same way, and an undo leaves it.
    #[test]
    fn a_file_grown_too_large_since_isnt_in_the_next_checkpoint() {
        let dir = repo();
        let root = dir.path();
        write(root, "data.csv", "small\n");
        let before = checkpoint(root, "Before").unwrap();
        assert!(has(root, &before, "data.csv"));
        let grown = vec![b'x'; LARGEST_UNTRACKED as usize + 1];
        fs::write(root.join("data.csv"), &grown).unwrap();
        write(root, "page.txt", "the agent's\n");
        let after = checkpoint(root, "After").unwrap();
        assert!(has(root, &after, "page.txt") && !has(root, &after, "data.csv"));
        let said = changed_between(root, &before.commit, &after.commit);
        assert_eq!(said.len(), 1, "{said:?}");
        undo_turn(root, &before.commit, Some(&after.commit)).unwrap();
        assert!(!root.join("page.txt").exists());
        assert!(fs::read(root.join("data.csv")).unwrap() == grown);
    }

    /// What's tracked is in every checkpoint as it stands, ignored or large, also once it's
    /// staged after a checkpoint left it out.
    #[test]
    fn a_tracked_file_is_in_checkpoints_though_its_ignored_or_large() {
        let dir = repo();
        let root = dir.path();
        write(root, "kept.env", "one\n");
        write(root, ".gitignore", "*.env\n");
        fs::write(
            root.join("dump.bin"),
            vec![b'x'; LARGEST_UNTRACKED as usize + 1],
        )
        .unwrap();
        let first = checkpoint(root, "Left out").unwrap();
        assert!(!has(root, &first, "kept.env") && !has(root, &first, "dump.bin"));
        git(root, &["add", "-f", "kept.env", "dump.bin"]).unwrap();
        write(root, "kept.env", "two\n");
        let staged = checkpoint(root, "Staged").unwrap();
        assert!(has(root, &staged, "dump.bin"));
        assert_eq!(
            text_at(root, &staged.commit, Path::new("kept.env")),
            "two\n"
        );
        write(root, "kept.env", "three\n");
        let next = checkpoint(root, "Changed").unwrap();
        assert_eq!(
            text_at(root, &next.commit, Path::new("kept.env")),
            "three\n"
        );
    }

    /// A turn that ignores a file doesn't delete it: gone since by the person's own hand, undoing
    /// the turn doesn't write it back.
    #[test]
    fn an_undo_doesnt_bring_back_a_file_ignored_and_then_deleted() {
        let (_dir, root, before, after) = ignored_since();
        fs::remove_file(root.join("keys.env")).unwrap();
        let done = undo_turn(&root, &before.commit, Some(&after.commit)).unwrap();
        assert!(!root.join("page.txt").exists() && !root.join("keys.env").exists());
        assert_eq!(done.left.len(), 1, "{done:?}");
        // Nor do the two points say so now that it's gone.
        let said = changed_between(&root, &before.commit, &after.commit);
        assert!(said.iter().all(|change| change.status != 'D'), "{said:?}");
        assert!(done.left[0].why.contains("didn't delete it"), "{done:?}");
    }

    /// A project under the repository's top: of what's above it, its checkpoints hold no words the
    /// project doesn't track, and of the tracked rules on how files are written, those of now.
    #[test]
    fn a_folders_checkpoints_hold_only_tracked_rules_from_above() {
        let dir = repo();
        let sub = dir.path().join("a").join("sub");
        fs::create_dir_all(&sub).unwrap();
        write(dir.path(), ".gitattributes", "*.bin binary\n");
        git(dir.path(), &["add", ".gitattributes"]).unwrap();
        write(dir.path(), ".gitignore", ".gitignore\nkeys.env\n");
        write(&dir.path().join("a"), ".gitattributes", "*.own text\n");
        write(&sub, "keys.env", "the person's\n");
        write(&sub, "page.txt", "one\n");
        checkpoint(&sub, "Before").unwrap();
        write(dir.path(), ".gitattributes", "*.other binary\n");
        let before = checkpoint(&sub, "Rules changed").unwrap();
        fs::remove_file(dir.path().join(".gitignore")).unwrap();
        write(&sub, "page.txt", "two\n");
        let after = checkpoint(&sub, "After").unwrap();
        assert!(has(&sub, &after, "keys.env"));
        for turn in [&before, &after] {
            let files = ["ls-tree", "-r", "--full-tree", "--name-only", &turn.commit];
            let files = git(&sub, &files).unwrap();
            assert!(files.lines().all(|file| file != ".gitignore"), "{files}");
            assert!(
                files.lines().all(|file| file != "a/.gitattributes"),
                "{files}"
            );
            let rules = git(&sub, &["show", &format!("{}:.gitattributes", turn.commit)]);
            assert_eq!(rules.as_deref(), Some("*.other binary\n"));
        }
        for words in [".gitignore\nkeys.env\n", "*.own text\n"] {
            let file = dir.path().join("asked");
            fs::write(&file, words).unwrap();
            let blob = git(dir.path(), &["hash-object", "asked"]).unwrap();
            fs::remove_file(&file).unwrap();
            assert_eq!(git(&sub, &["cat-file", "-e", blob.trim()]), None, "{words}");
        }
        fs::remove_file(dir.path().join("a").join(".gitattributes")).unwrap();
        let done = undo_turn(&sub, &before.commit, Some(&after.commit)).unwrap();
        assert_eq!(done.left.len(), 1, "{done:?}");
        assert!(sub.join("keys.env").exists());
        assert_eq!(fs::read_to_string(sub.join("page.txt")).unwrap(), "one\n");
    }

    /// What was left out at a point stays so whatever happens to it after: staged since, or the
    /// rules gone that nothing kept, as they ignored themselves (codex-review on #399).
    #[test]
    fn no_undo_takes_a_file_away_that_a_point_left_out() {
        let large = vec![b'x'; LARGEST_UNTRACKED as usize + 1];
        for case in ["staged", "rules gone", "large"] {
            let dir = repo();
            let root = dir.path();
            fs::write(root.join("mine.txt"), "mine\n").unwrap();
            match case {
                "large" => fs::write(root.join("mine.txt"), &large).unwrap(),
                _ => write(root, ".gitignore", ".gitignore\nmine.txt\n"),
            }
            let before = checkpoint(root, "Before").unwrap();
            assert!(!has(root, &before, "mine.txt"), "{case}");
            match case {
                "staged" => drop(git(root, &["add", "-f", "mine.txt"]).unwrap()),
                "large" => fs::write(root.join("mine.txt"), "mine\n").unwrap(),
                _ => fs::remove_file(root.join(".gitignore")).unwrap(),
            }
            write(root, "page.txt", "the agent's\n");
            let after = checkpoint(root, "After").unwrap();
            assert!(has(root, &after, "mine.txt"), "{case}");
            let why = restore(root, &before.commit).unwrap_err();
            assert!(why.starts_with("mine.txt: it was there"), "{case}: {why}");
            assert!(root.join("page.txt").exists(), "{case}: some was undone");
            let done = undo_turn(root, &before.commit, Some(&after.commit)).unwrap();
            let left: Vec<_> = done.left.iter().map(|left| &*left.path).collect();
            assert_eq!(left, [Path::new("mine.txt")], "{case}");
            assert!(!root.join("page.txt").exists(), "{case}");
            let words = fs::read_to_string(root.join("mine.txt")).unwrap();
            assert_eq!(words, "mine\n", "{case}");
        }
    }

    /// A point that doesn't say what it left out, as one from before, proves of no file that it
    /// wasn't there. One it holds is undone as ever.
    #[test]
    fn a_point_that_doesnt_say_what_it_left_out_takes_no_file_away() {
        let dir = repo();
        let root = dir.path();
        let tree = snapshot_tree(root).unwrap();
        let refs = Here::new(root).unwrap().refs.unwrap();
        let old = commit_of(root, &tree, &LeftOut::Unsaid, "Old").unwrap();
        assert_eq!(claim(root, &refs, &old, 1), Some(1));
        write(root, "made.txt", "by whom?\n");
        write(root, "kept.txt", "changed\n");
        let why = restore(root, &old).unwrap_err();
        assert!(why.starts_with("made.txt: the point doesn't say"), "{why}");
        let done = undo_turn(root, &old, None).unwrap();
        assert_eq!((done.files, done.left.len()), (1, 1), "{done:?}");
        assert!(root.join("made.txt").exists());
        let kept = git(root, &["show", &format!("{old}:kept.txt")]).unwrap();
        assert_eq!(fs::read_to_string(root.join("kept.txt")).unwrap(), kept);
    }

    /// Nor does a turn that ends at such a point: what's gone from it may only have been left out,
    /// and deleted by the person after, so it isn't written back (codex-review on #399).
    #[test]
    fn a_turn_that_ends_at_a_point_that_doesnt_say_brings_no_file_back() {
        for label in ["Old".to_string(), format!("Old\n{}0\n", LeftOut::HEAD)] {
            let dir = repo();
            let root = dir.path();
            write(root, "keys.env", "old words\n");
            let before = checkpoint(root, "Before").unwrap();
            write(root, ".gitignore", "keys.env\n");
            write(root, "kept.txt", "by the turn\n");
            let tree = snapshot_tree(root).unwrap();
            let refs = Here::new(root).unwrap().refs.unwrap();
            let after = commit_of(root, &tree, &LeftOut::Unsaid, &label).unwrap();
            assert_eq!(claim(root, &refs, &after, 2), Some(2));
            fs::remove_file(root.join("keys.env")).unwrap();
            let done = undo_turn(root, &before.commit, Some(&after)).unwrap();
            assert!(!root.join("keys.env").exists(), "{done:?}");
            let left = done
                .left
                .iter()
                .find(|left| left.path == Path::new("keys.env"));
            assert!(left.unwrap().why.contains("doesn't say"), "{done:?}");
            let was = text_at(root, &before.commit, Path::new("kept.txt"));
            assert_eq!(fs::read_to_string(root.join("kept.txt")).unwrap(), was);
        }
    }

    /// A folder git can't open is passed over with a warning only. It's left out by name, so once
    /// it's open no undo takes its files for the turn's (codex-review on #399).
    #[cfg(unix)]
    #[test]
    fn no_undo_takes_what_was_in_a_folder_git_couldnt_open() {
        use std::os::unix::fs::PermissionsExt;
        let dir = repo();
        let root = dir.path();
        let sub = root.join("sub");
        fs::create_dir(&sub).unwrap();
        write(&sub, "f.txt", "the person's\n");
        let open = |mode| fs::set_permissions(&sub, fs::Permissions::from_mode(mode)).unwrap();
        open(0o111);
        if fs::read_dir(&sub).is_ok() {
            // Root opens everything.
            return;
        }
        let before = checkpoint(root, "Before").unwrap();
        open(0o755);
        write(root, "page.txt", "the agent's\n");
        let after = checkpoint(root, "After").unwrap();
        assert!(has(root, &after, "sub/f.txt"));
        let why = restore(root, &before.commit).unwrap_err();
        assert!(why.starts_with("sub/f.txt: it was there"), "{why}");
        let done = undo_turn(root, &before.commit, Some(&after.commit)).unwrap();
        assert_eq!((done.files, done.left.len()), (1, 1), "{done:?}");
        assert!(sub.join("f.txt").exists() && !root.join("page.txt").exists());
    }

    /// With rules git can't read, what they keep out would be in a checkpoint: there's none, and
    /// none of it is in `.git`. Wherever the rules are, and also of a file an earlier checkpoint
    /// had, which has private words since (codex-review on #399).
    #[cfg(unix)]
    #[test]
    fn no_checkpoint_is_made_by_rules_git_cant_read() {
        use std::os::unix::fs::PermissionsExt;
        for (rules, had) in [
            (".gitignore", false),
            ("odd\nname/.gitignore", false),
            (".git/info/exclude", false),
            (".git/mine", false),
            ("odd\nname/.gitignore", true),
            (".git/info/exclude", true),
            (".git/mine", true),
        ] {
            let said = format!("{rules:?}, had {had}");
            let dir = repo();
            let root = dir.path();
            let mine = root.join(".git/mine");
            git(
                root,
                &["config", "core.excludesFile", mine.to_str().unwrap()],
            )
            .unwrap();
            fs::create_dir_all(root.join(".git/info")).unwrap();
            fs::create_dir(root.join("odd\nname")).unwrap();
            // The rules in the folder aren't listed themselves.
            write(root, ".gitignore", "/odd*/.gitignore\n");
            let private = root.join("odd\nname/keys.env");
            if had {
                fs::write(&private, "nothing yet\n").unwrap();
                let turn = checkpoint(root, "Had").unwrap();
                let words = text_at(root, &turn.commit, Path::new("odd\nname/keys.env"));
                assert_eq!(words, "nothing yet\n", "{said}");
            }
            fs::write(&private, "private\n").unwrap();
            let rules = root.join(rules);
            fs::write(&rules, "keys.env\n").unwrap();
            fs::set_permissions(&rules, fs::Permissions::from_mode(0o000)).unwrap();
            if fs::read(&rules).is_ok() {
                // Root reads everything.
                return;
            }
            write(root, "page.txt", "the agent's\n");
            assert_eq!(checkpoint(root, "Unread"), None, "{said}");
            let hash = ["hash-object", "--no-filters", "--", "odd\nname/keys.env"];
            let blob = git(root, &hash).unwrap();
            assert_eq!(git(root, &["cat-file", "-e", blob.trim()]), None, "{said}");
            // Read again, there's one without it.
            fs::set_permissions(&rules, fs::Permissions::from_mode(0o644)).unwrap();
            let turn = checkpoint(root, "Read").expect("a checkpoint");
            let left_out = LeftOut::at(root, &turn.commit);
            assert!(left_out.says(Path::new("odd\nname/keys.env")), "{said}");
        }
    }

    /// The same by what git says, whatever account the tests run as.
    #[test]
    fn what_git_warns_of_is_read_as_left_out() {
        let folders = |names: &[&str]| {
            let names = names.iter().map(|name| name.as_bytes().to_vec());
            Some(names.collect::<Vec<_>>())
        };
        assert_eq!(unread(b"", b"a/"), folders(&[]));
        let said = b"warning: could not open directory 'a/su'b: x/': Permission denied\n\
            warning: could not open directory 'a/part/': Permission denied\n";
        assert_eq!(unread(said, b""), folders(&["a/su'b: x/", "a/part/"]));
        assert_eq!(unread(said, b"a/"), folders(&["su'b: x/", "part/"]));
        // Anything else, or a name that isn't whole on its line, and nothing is known.
        for other in [
            "warning: something new\n",
            "warning: unable to access 'a/.gitignore': Permission denied\n",
            "warning: unable to access 'a/odd\nname/.gitignore': Permission denied\n",
            "warning: unable to access '.git/info/exclude': Permission denied\n",
            "warning: unable to access '/home/x/.config/git/ignore': Permission denied\n",
            "warning: could not open directory 'a/odd\nname/': Permission denied\n",
            "warning: could not open directory 'a/': Permission denied\n",
            "warning: could not open directory 'elsewhere/': Permission denied\n",
            "warning: could not open directory 'a/part/': Permission denied",
            "warning: could not open directory 'a/part/': Permission denied\nfatal: x\n",
            "\n",
        ] {
            assert_eq!(unread(other.as_bytes(), b"a/"), None, "{other:?}");
        }
    }

    /// A prompt that begins with an empty line has a title all the same, and no name of what was
    /// left out is ever in one: the Undo question shows it (codex-review on #399).
    #[test]
    fn a_blank_prompts_checkpoint_has_a_title_and_names_no_file() {
        let dir = repo();
        let root = dir.path();
        write(root, ".gitignore", "secret-plan.txt\n");
        write(root, "secret-plan.txt", "private\n");
        for (n, label) in ["", " \n", "\n\nThe words"].into_iter().enumerate() {
            write(root, "page.txt", &format!("{n}\n"));
            let turn = checkpoint(root, label).unwrap();
            let wanted = if n < 2 { "Prompt" } else { "The words" };
            assert_eq!(turn.label, wanted);
            assert!(LeftOut::at(root, &turn.commit).says(Path::new("secret-plan.txt")));
            let kept = turns(root);
            assert_eq!(kept.last().unwrap().label, wanted, "{kept:?}");
            let words = git(root, &["log", "-1", "--format=%B", &turn.commit]).unwrap();
            assert!(!words.contains("secret"), "{words}");
        }
    }

    /// Checkpoints `root` with a new file that's slow to read, and ignores all of `secret` while it
    /// is; `secret/mine` was ignored before. Then lifts the rule, and has a turn make a page.
    #[cfg(unix)]
    fn folder_ignored_while_read(root: &Path) -> (Turn, Turn) {
        fs::create_dir_all(root.join(".git/info")).unwrap();
        let rules = root.join(".git/info/exclude");
        fs::write(&rules, "secret/mine\n").unwrap();
        write(root, "secret/mine", "the person's\n");
        let hangs = "echo $$ > .git/hung; while [ ! -e .git/go ]; do sleep 0.05; done; cat";
        git(root, &["config", "filter.hangs.clean", hangs]).unwrap();
        fs::write(root.join(".git/info/attributes"), "a.txt filter=hangs\n").unwrap();
        write(root, "a.txt", "slow\n");
        let reading = {
            let root = root.to_path_buf();
            std::thread::spawn(move || checkpoint(&root, "Before"))
        };
        let began = std::time::Instant::now();
        while !root.join(".git/hung").exists() {
            assert!(began.elapsed() < Duration::from_secs(30), "never hung");
            std::thread::sleep(Duration::from_millis(10));
        }
        fs::write(&rules, "secret/\n").unwrap();
        fs::write(root.join(".git/go"), "").unwrap();
        let before = reading.join().unwrap().unwrap();
        fs::write(&rules, "").unwrap();
        write(root, "page.txt", "the agent's\n");
        let after = checkpoint(root, "After").unwrap();
        (before, after)
    }

    /// Neither undo takes the person's `files` for the turn's.
    #[cfg(unix)]
    fn undos_leave(root: &Path, (before, after): &(Turn, Turn), files: &[&str]) {
        let left_out = LeftOut::at(root, &before.commit);
        for file in files {
            assert!(left_out.says(Path::new(file)), "{file}: {left_out:?}");
        }
        let why = restore(root, &before.commit).unwrap_err();
        assert!(why.contains("it was there"), "{why}");
        let done = undo_turn(root, &before.commit, Some(&after.commit)).unwrap();
        assert!(!root.join("page.txt").exists(), "{done:?}");
        for file in files {
            assert!(root.join(file).exists(), "{file} is gone: {done:?}");
        }
        let named = |file: &str| done.left.iter().any(|left| left.path == Path::new(file));
        assert!(named("secret/mine"), "{done:?}");
    }

    /// A folder ignored as a whole is left out whole, also where a large file in it was listed
    /// before it was: that one's name beside the folder's had only it left out, and an undo took
    /// the others away (codex-review on #406).
    #[cfg(unix)]
    #[test]
    fn a_folder_ignored_around_a_large_file_is_left_out_whole() {
        let dir = repo();
        let root = dir.path();
        fs::create_dir(root.join("secret")).unwrap();
        let large = fs::File::create(root.join("secret/big.bin")).unwrap();
        large.set_len(LARGEST_UNTRACKED + 1).unwrap();
        let turns = folder_ignored_while_read(root);
        undos_leave(root, &turns, &["secret/mine", "secret/big.bin"]);
        // By the list alone: a folder on the way to one git left out isn't left out itself.
        let listed = [&b"on/"[..], b"on/the/way/", b"whole/"];
        let besides = vec![b"on/big".to_vec(), b"whole/big".to_vec()];
        let left_out = LeftOut::of(listed.into_iter(), besides);
        for (file, is) in [
            ("on/big", true),
            ("on/the/way/x", true),
            ("on/mine", false),
            ("whole/big", true),
            ("whole/mine", true),
        ] {
            assert_eq!(left_out.says(Path::new(file)), is, "{file}");
        }
    }

    /// Whether these words were ever read into `.git`.
    pub(super) fn is_kept(root: &Path, words: &str) -> bool {
        fs::write(root.join(".git/words"), words).unwrap();
        let args = ["hash-object", "--no-filters", ".git/words"];
        let blob = git(root, &args).unwrap();
        git(root, &["cat-file", "-e", blob.trim()]).is_some()
    }

    #[cfg(unix)]
    pub(super) fn stores(root: &Path) -> usize {
        let found = fs::read_dir(root.join(".git/objects")).unwrap().flatten();
        let own = found.filter(|e| e.file_name().to_string_lossy().starts_with(STORE));
        own.count()
    }

    /// A file ignored, and given private words, while a checkpoint reads another isn't in it, nor
    /// in `.git`: a new file, one an earlier checkpoint had, and one just taken out of git; small,
    /// and as large as what git puts in a pack; with the checkpoint made, and with git failing
    /// once it had read the words (#406, codex-review).
    #[cfg(unix)]
    #[test]
    fn a_file_ignored_while_a_checkpoint_reads_stays_out() {
        let kinds = ["new", "had", "tracked"];
        let cases = kinds.into_iter().flat_map(|kind| {
            [(false, false), (true, false), (false, true), (true, true)]
                .map(|(large, fails)| (kind, large, fails))
        });
        for (kind, large, fails) in cases {
            let said = format!("{kind}, large {large}, fails {fails}");
            let dir = repo();
            let root = dir.path();
            let words = |words: &str| match large {
                true => words.repeat(400),
                false => words.to_string(),
            };
            git(root, &["config", "core.bigFileThreshold", "1k"]).unwrap();
            for (filter, clean) in [
                (
                    "hangs",
                    "echo $$ > .git/hung; while [ ! -e .git/go ]; do sleep 0.05; done; cat",
                ),
                ("fails", "exit 1"),
            ] {
                git(root, &["config", &format!("filter.{filter}.clean"), clean]).unwrap();
            }
            git(root, &["config", "filter.fails.required", "true"]).unwrap();
            if kind != "new" {
                for file in ["a.txt", "b.txt", "z.env", "zz.txt"] {
                    write(root, file, "before\n");
                }
                checkpoint(root, "Before").unwrap();
            }
            if kind == "tracked" {
                git(root, &["add", "z.env"]).unwrap();
            }
            for file in ["a.txt", "b.txt", "z.env", "zz.txt"] {
                write(root, file, &words("ordinary words\n"));
            }
            fs::create_dir_all(root.join(".git/info")).unwrap();
            let attributes = root.join(".git/info/attributes");
            let failing = if fails { "zz.txt filter=fails\n" } else { "" };
            fs::write(&attributes, format!("a.txt filter=hangs\n{failing}")).unwrap();
            let reading = {
                let root = root.to_path_buf();
                std::thread::spawn(move || checkpoint(&root, "Reading"))
            };
            let began = std::time::Instant::now();
            while !root.join(".git/hung").exists() {
                assert!(
                    began.elapsed() < Duration::from_secs(30),
                    "never hung: {said}"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            if kind == "tracked" {
                git(root, &["rm", "-q", "-f", "--cached", "z.env"]).unwrap();
            }
            write(root, ".gitignore", "z.env\n");
            write(root, "z.env", &words("private words\n"));
            fs::write(root.join(".git/go"), "").unwrap();
            let turn = reading.join().unwrap();
            assert_eq!(turn.is_some(), !fails, "{said}");
            assert!(!is_kept(root, &words("private words\n")), "{said}");
            assert_eq!(stores(root), 0, "{said}");
            if fails {
                fs::write(&attributes, "").unwrap();
            }
            let next = checkpoint(root, "Next").unwrap();
            for turn in turn.iter().chain([&next]) {
                assert!(!has(root, turn, "z.env"), "{said}");
                assert!(
                    LeftOut::at(root, &turn.commit).says(Path::new("z.env")),
                    "{said}"
                );
                for file in ["a.txt", "b.txt", "zz.txt"] {
                    let is = text_at(root, &turn.commit, Path::new(file));
                    assert_eq!(is, words("ordinary words\n"), "{file}: {said}");
                }
            }
            assert!(!is_kept(root, &words("private words\n")), "{said}");
        }
    }

    /// The rules are asked again also where nothing new was read: with a file only taken away, and
    /// with words git had in a pack already. The file ignored right then isn't in the checkpoint,
    /// which says it left it out (#406, codex-review).
    #[cfg(unix)]
    #[test]
    fn a_file_ignored_while_nothing_new_is_read_stays_out() {
        use std::os::unix::fs::PermissionsExt;
        for packed in [false, true] {
            let dir = repo();
            let root = dir.path();
            write(root, "a.txt", "goes\n");
            write(root, "z.env", "ordinary words\n");
            let before = checkpoint(root, "Before").unwrap();
            assert!(has(root, &before, "z.env"));
            if packed {
                let words = "private words\n";
                fs::write(root.join(".git/words"), words).unwrap();
                let blob = git(root, &["hash-object", "-w", ".git/words"]).unwrap();
                let index = root.join(".git/index");
                let args = ["pack-objects", "-q", ".git/objects/pack/pack"];
                git_with_index_fed(root, &index, &args, blob.as_bytes()).unwrap();
                git(root, &["prune-packed", "-q"]).unwrap();
                write(root, "z.env", words);
            }
            // Git runs this once it has written an index: here, the one `add -u` wrote.
            let hook = root.join(".git/hooks/post-index-change");
            let ignores = "#!/bin/sh\nif [ -e .git/cut ]; then\n  rm .git/cut\n  \
                echo z.env >> .git/info/exclude\nfi\n";
            fs::create_dir_all(root.join(".git/hooks")).unwrap();
            fs::create_dir_all(root.join(".git/info")).unwrap();
            fs::write(&hook, ignores).unwrap();
            fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
            fs::remove_file(root.join("a.txt")).unwrap();
            fs::write(root.join(".git/cut"), "").unwrap();
            let turn = checkpoint(root, "Ignored").unwrap();
            assert!(!root.join(".git/cut").exists(), "the hook never ran");
            assert!(!has(root, &turn, "a.txt"), "packed {packed}");
            assert!(!has(root, &turn, "z.env"), "packed {packed}");
            let left_out = LeftOut::at(root, &turn.commit);
            assert!(left_out.says(Path::new("z.env")), "packed {packed}");
        }
    }

    /// The same around a small one that's in the checkpoint's index by then, and taken out again.
    #[cfg(unix)]
    #[test]
    fn a_folder_ignored_around_a_file_being_read_is_left_out_whole() {
        let dir = repo();
        let root = dir.path();
        fs::create_dir(root.join("secret")).unwrap();
        write(root, "secret/z.env", "ordinary words\n");
        let turns = folder_ignored_while_read(root);
        assert!(!has(root, &turns.0, "secret/z.env"));
        undos_leave(root, &turns, &["secret/mine", "secret/z.env"]);
    }

    /// Has git lose what it reads for a pass, by a pattern of names in the pass's store, right
    /// after it wrote the index, for as long as `.git/cut` is there. It's logged in `.git/was`.
    #[cfg(unix)]
    pub(super) fn loses_words(root: &Path, names: &str) {
        use std::os::unix::fs::PermissionsExt;
        let hook = root.join(".git/hooks/post-index-change");
        let loses = format!(
            "#!/bin/sh\n[ -e .git/cut ] || exit 0\n\
            case \"$GIT_OBJECT_DIRECTORY\" in *{STORE}*)\n\
            ls \"$GIT_OBJECT_DIRECTORY\"/{names} >> .git/was 2>/dev/null &&\n\
            rm -rf \"$GIT_OBJECT_DIRECTORY\"/{names};;\nesac\nexit 0\n"
        );
        fs::create_dir_all(root.join(".git/hooks")).unwrap();
        fs::write(&hook, loses).unwrap();
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(root.join(".git/cut"), "").unwrap();
    }

    /// How many files the index kept for the next checkpoint has, each of which `.git` must have
    /// the words of.
    #[cfg(unix)]
    pub(super) fn sound(root: &Path) -> usize {
        let shared = root.join(".git").join(SHARED);
        let args = ["ls-files", "-s", "-z"];
        let said = git_with_index(root, &shared, &args).unwrap_or_default();
        let mut count = 0;
        for (id, name) in entries(&said).map(Option::unwrap) {
            let there = git(root, &["cat-file", "-e", id.unwrap()]).is_some();
            assert!(there, "{} has no words", String::from_utf8_lossy(name));
            count += 1;
        }
        count
    }

    /// Words that went missing between git's reading them and their being kept, small ones or the
    /// list of a pack: no checkpoint is made of them, and no index kept that names them. The next
    /// one reads them again (#406, codex-review).
    #[cfg(unix)]
    #[test]
    fn a_checkpoint_whose_words_went_missing_isnt_made() {
        // The last leaves the store as empty as one nothing was read into.
        for (names, times) in [("??/*", 1), ("pack/*.idx", 400), ("*", 1)] {
            let dir = repo();
            let root = dir.path();
            git(root, &["config", "core.bigFileThreshold", "1k"]).unwrap();
            checkpoint(root, "Before").unwrap();
            loses_words(root, names);
            let words = |words: &str| words.repeat(times);
            write(root, "kept.txt", &words("changed\n"));
            write(root, "new.txt", &words("new\n"));
            assert_eq!(checkpoint(root, "Lost"), None, "{names}");
            let was = fs::read_to_string(root.join(".git/was")).unwrap();
            assert!(!was.is_empty(), "nothing was lost: {names}");
            sound(root);
            assert_eq!(stores(root), 0, "{names}");
            fs::remove_file(root.join(".git/cut")).unwrap();
            let turn = checkpoint(root, "Next").unwrap();
            for (file, is) in [("kept.txt", "changed\n"), ("new.txt", "new\n")] {
                assert_eq!(
                    text_at(root, &turn.commit, Path::new(file)),
                    words(is),
                    "{names}"
                );
            }
            assert!(sound(root) > 0);
        }
    }

    /// A checkpoint that runs out of time over a new file keeps what it had read of the others,
    /// with their words, so the next one has less to read.
    #[cfg(unix)]
    #[test]
    fn what_a_checkpoint_read_before_its_time_was_up_is_kept() {
        let dir = repo();
        let root = dir.path();
        let long_ago = SystemTime::now() - Duration::from_secs(3600);
        let put = |words: &str, later: u64| {
            write(root, "a.txt", words);
            let file = fs::OpenOptions::new().write(true).open(root.join("a.txt"));
            let moment = long_ago + Duration::from_secs(later);
            file.unwrap().set_modified(moment).unwrap();
        };
        put("before\n", 0);
        checkpoint(root, "Before").unwrap();
        put("changed since\n", 60);
        write(root, "new.txt", "new\n");
        for (filter, clean) in [
            ("counts", "echo read >> .git/reads; cat"),
            ("hangs", "while [ ! -e .git/go ]; do sleep 0.05; done; cat"),
        ] {
            git(root, &["config", &format!("filter.{filter}.clean"), clean]).unwrap();
        }
        fs::create_dir_all(root.join(".git/info")).unwrap();
        let attributes = "a.txt filter=counts\nnew.txt filter=hangs\n";
        fs::write(root.join(".git/info/attributes"), attributes).unwrap();
        let began = std::time::Instant::now();
        let stop = Stop::when(move || began.elapsed() >= Duration::from_secs(4));
        assert_eq!(stop.over(|| checkpoint(root, "Too long")), None);
        assert_eq!(stores(root), 0);
        fs::write(root.join(".git/go"), "").unwrap();
        let turn = checkpoint(root, "Next").unwrap();
        let reads = fs::read_to_string(root.join(".git/reads")).unwrap();
        assert_eq!(reads.lines().count(), 1, "it was read again");
        let is = text_at(root, &turn.commit, Path::new("a.txt"));
        assert_eq!(is, "changed since\n");
        assert!(has(root, &turn, "new.txt"));
    }

    /// A file that's a folder now was deleted, whatever is in the folder.
    #[test]
    fn a_file_a_folder_took_the_place_of_is_said_to_be_deleted() {
        let dir = repo();
        let root = dir.path();
        write(root, "a", "a file\n");
        write(root, ".gitignore", "*.log\n");
        let before = checkpoint(root, "Before").unwrap();
        fs::remove_file(root.join("a")).unwrap();
        fs::create_dir(root.join("a")).unwrap();
        for name in ["b", "c.log"] {
            write(&root.join("a"), name, "in it\n");
        }
        let after = checkpoint(root, "After").unwrap();
        for changes in [
            changed_since(root, &before.commit),
            changed_between(root, &before.commit, &after.commit),
        ] {
            let gone = changes.iter().find(|change| change.path == Path::new("a"));
            assert_eq!(gone.map(|change| change.status), Some('D'), "{changes:?}");
        }
    }

    #[test]
    fn what_a_point_leaves_out_is_read_as_it_was_written() {
        let names: [&[u8]; 7] = [
            b"deep/",
            b"deep/er/",
            b"deep/er/a.o",
            b"node_modules/",
            b"odd \n%name\xff",
            b"src/__pycache__/",
            b"src/",
        ];
        let closed = vec![b"closed/".to_vec()];
        let left_out = LeftOut::of(names.into_iter(), closed);
        let point = |headers: &str, label: &str| {
            format!("tree x\nauthor y\ncommitter z{headers}\n\n{label}\n")
        };
        let written = point(&left_out.written(), "A label");
        assert_eq!(LeftOut::read(&written), Some(left_out.clone()));
        for name in [
            "deep/er/a.o",
            "node_modules/x/y",
            "src/__pycache__/z",
            "closed/x",
        ] {
            assert!(left_out.says(Path::new(name)), "{name}");
        }
        for name in ["deep/er/b", "src/new.py", "node_modules", "node_modules2/x"] {
            assert!(!left_out.says(Path::new(name)), "{name}");
        }
        // Cut anywhere before its end, in a name too, it says nothing.
        let end = written.find("\n\n").unwrap() + 2;
        for cut in 0..end {
            assert_eq!(
                LeftOut::read(&written[..cut]),
                None,
                "{:?}",
                &written[..cut]
            );
        }
        // Nor with a name twice, an empty one or one too few.
        for wrong in ["2\n a\n a", "1\n ", "2\n a", "1\n a\n b", "1\n %0"] {
            let headers = format!("{}{wrong}", LeftOut::HEAD);
            assert_eq!(LeftOut::read(&point(&headers, "A label")), None, "{wrong}");
        }
        // Nor by a label that reads as one, which an older point can have too.
        for label in [
            "A label".to_string(),
            format!("A label\n{}0\n", LeftOut::HEAD),
            format!("A label{}", LeftOut::HEAD.to_owned() + "0"),
        ] {
            assert_eq!(LeftOut::read(&point("", &label)), None, "{label:?}");
        }
        // Nor with more than fits.
        let many: Vec<_> = (0..40_000).map(|n| format!("some/file/{n}.o")).collect();
        let many = LeftOut::of(many.iter().map(|name| name.as_bytes()), Vec::new());
        assert_eq!(many, LeftOut::Unsaid);
        assert_eq!(
            LeftOut::of(std::iter::empty(), Vec::new()),
            LeftOut::Said(BTreeSet::new())
        );
    }

    /// Nor does a turn that ends an ignore rule make the file: it was there, only not in the
    /// checkpoint, and undoing the turn, or all since, took it away.
    #[test]
    fn an_undo_doesnt_take_away_a_file_that_was_ignored() {
        let dir = repo();
        let root = dir.path();
        write(root, "keys.env", "the person's\n");
        write(root, ".gitignore", "keys.env\n");
        let before = checkpoint(root, "Before").unwrap();
        write(root, ".gitignore", "other\n");
        write(root, "page.txt", "the agent's\n");
        let after = checkpoint(root, "After").unwrap();
        assert!(has(root, &after, "keys.env"));
        let why = restore(root, &before.commit).unwrap_err();
        assert!(why.contains("keys.env: it was there, ignored"), "{why}");
        assert!(root.join("page.txt").exists(), "some of it was undone");
        let done = undo_turn(root, &before.commit, Some(&after.commit)).unwrap();
        assert_eq!(done.left.len(), 1, "{done:?}");
        assert!(!root.join("page.txt").exists());
        let words = fs::read_to_string(root.join("keys.env")).unwrap();
        assert_eq!(words, "the person's\n");
    }

    /// The three files an undo merges are the person's: written in a folder closed to everyone
    /// else, and never where another account could have been waiting. The folder was named for
    /// the process and a count, so a link put at that name took the files (0.40.1).
    /// Copies a folder as it is, links in it as links.
    fn copy(from: &Path, to: &Path) {
        let done = Command::new("cp").arg("-R").arg(from).arg(to).status();
        assert!(done.unwrap().success());
    }

    /// A repository and a second worktree of it, B, each in a folder of its own.
    fn two_worktrees() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let made = crate::git::tests::repo();
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        let from = made.path().to_str().unwrap();
        git(dir.path(), &["clone", "-q", from, a.to_str().unwrap()]).unwrap();
        for (name, value) in [("user.name", "T"), ("user.email", "t@example.com")] {
            git(&a, &["config", name, value]).unwrap();
        }
        git(
            &a,
            &["worktree", "add", "-q", "-b", "b", b.to_str().unwrap()],
        )
        .unwrap();
        (dir, a, b)
    }

    /// A checkpoint as Cellix made them before 0.41.2, with nothing to say where.
    fn old_point(root: &Path, number: u64, label: &str) -> String {
        let tree = snapshot_tree(root).unwrap();
        let commit = git(root, &["commit-tree", &tree, "-m", label]).unwrap();
        let commit = commit.trim().to_string();
        let name = format!("{OLD}{number:010}");
        git(root, &["update-ref", &name, &commit]).unwrap();
        commit
    }

    /// Two worktrees of one repository share its refs: each has its own turns only, whatever
    /// their labels, and one is never undone with the other's, which made its files the other's
    /// and took away those only it had (codex-review on #275).
    #[test]
    fn a_worktree_never_undoes_another_worktrees_turn() {
        let (_dir, a, b) = two_worktrees();
        // The same tree in both is still a turn of each, though in the same second git makes one
        // commit of them.
        let first = checkpoint(&a, "Same words").unwrap();
        let other = checkpoint(&b, "Same words").unwrap();
        write(&a, "only-a.txt", "mine\n");
        let second = checkpoint(&a, "Same words").unwrap();
        write(&a, "only-a.txt", "mine, changed\n");
        write(&b, "only-b.txt", "theirs\n");
        let last = checkpoint(&b, "Same words").unwrap();
        assert_eq!(turns(&a), [first, second.clone()]);
        assert_eq!(turns(&b), [other, last.clone()]);
        let refused = Err(NOT_HERE.to_string());
        assert_eq!(restore(&a, &last.commit).map(|_| ()), refused);
        for (before, after) in [(&second, &last), (&last, &second)] {
            let undone = undo_turn(&a, &before.commit, Some(&after.commit));
            assert_eq!(undone.map(|_| ()), refused);
        }
        let read = |name: &str| fs::read_to_string(a.join(name)).ok();
        assert_eq!(read("only-a.txt").as_deref(), Some("mine, changed\n"));
        restore(&a, &turns(&a).last().unwrap().commit).unwrap();
        assert_eq!(read("only-a.txt").as_deref(), Some("mine\n"));
        assert_eq!(read("only-b.txt"), None);
    }

    /// A folder of a worktree and its top have turns of their own too: a checkpoint in the
    /// folder holds whatever its index last had of the files beside it.
    #[test]
    fn a_folders_turns_and_its_tops_are_apart() {
        let dir = crate::git::tests::repo();
        let top = dir.path();
        let sub = top.join("sub");
        fs::create_dir(&sub).unwrap();
        write(&sub, "f.txt", "was\n");
        let whole = checkpoint(top, "Top").unwrap();
        let part = checkpoint(&sub, "Folder").unwrap();
        assert_ne!(whole.commit, part.commit);
        assert_eq!(turns(top), std::slice::from_ref(&whole));
        assert_eq!(turns(&sub), std::slice::from_ref(&part));
        write(top, "kept.txt", "the person's\n");
        assert!(restore(top, &part.commit).is_err());
        assert!(restore(&sub, &whole.commit).is_err());
        assert!(undo_turn(top, &whole.commit, Some(&part.commit)).is_err());
        let kept = fs::read_to_string(top.join("kept.txt")).unwrap();
        assert_eq!(kept, "the person's\n");
    }

    /// A checkpoint from before 0.41.2 can't show where it was taken, so it's never undone, nor
    /// deleted. One taken in a folder, undone at the top of a repository that never had another
    /// worktree, took away a file there that no checkpoint had seen (codex-review on #275).
    #[test]
    fn an_older_turn_is_never_undone() {
        let dir = crate::git::tests::repo();
        let top = dir.path();
        let sub = top.join("sub");
        fs::create_dir(&sub).unwrap();
        write(&sub, "f.txt", "was\n");
        write(top, "notes.txt", "there all along\n");
        let of_sub = old_point(&sub, 1, "In the folder");
        let of_top = old_point(top, 2, "At the top");
        write(&sub, "f.txt", "now\n");
        for root in [top, &sub] {
            assert!(turns(root).is_empty());
            assert_eq!(why_no_turns(root), Some(UNTOLD));
            for old in [&of_sub, &of_top] {
                let refused = Err(NOT_HERE.to_string());
                assert_eq!(restore(root, old).map(|_| ()), refused);
                assert_eq!(undo_turn(root, old, None).map(|_| ()), refused);
                assert_eq!(undo_turn(root, &of_sub, Some(old)).map(|_| ()), refused);
            }
        }
        let read = |path: PathBuf| fs::read(path).unwrap();
        assert_eq!(read(top.join("notes.txt")), b"there all along\n");
        assert_eq!(read(sub.join("f.txt")), b"now\n");
        // From the next prompt on there's a turn to undo, though the tree is the older one's. An
        // older Cellix beside this one goes on with its own, and neither sees the other's.
        let new = checkpoint(top, "New").unwrap();
        old_point(top, 3, "Later, by the older one");
        assert_eq!(turns(top), std::slice::from_ref(&new));
        write(&sub, "f.txt", "later\n");
        undo_turn(top, &new.commit, None).unwrap();
        assert_eq!(read(sub.join("f.txt")), b"now\n");
        assert_eq!(read(top.join("notes.txt")), b"there all along\n");
        let kept: Vec<u64> = turns_in(top, OLD).iter().map(|t| t.number).collect();
        assert_eq!(kept, [1, 2, 3], "none added, and none deleted");
    }

    /// Moved, a repository and a worktree keep their turns; a new worktree given a removed one's
    /// name and folder doesn't get the old one's.
    #[test]
    fn turns_move_with_their_worktree_and_go_with_it() {
        let (dir, a, b) = two_worktrees();
        let of_a = checkpoint(&a, "A").unwrap();
        let of_b = checkpoint(&b, "B").unwrap();
        let moved = dir.path().join("b, moved");
        git(
            &a,
            &[
                "worktree",
                "move",
                b.to_str().unwrap(),
                moved.to_str().unwrap(),
            ],
        )
        .unwrap();
        assert_eq!(turns(&moved), std::slice::from_ref(&of_b));
        let there = dir.path().join("a, moved");
        fs::rename(&a, &there).unwrap();
        assert_eq!(turns(&there), std::slice::from_ref(&of_a));
        git(&there, &["worktree", "repair", moved.to_str().unwrap()]).unwrap();
        assert_eq!(turns(&moved), std::slice::from_ref(&of_b));
        let path = moved.to_str().unwrap();
        git(&there, &["worktree", "remove", "--force", path]).unwrap();
        // Added where the first one was made, so git gives it that one's name again.
        git(&there, &["worktree", "add", "-q", b.to_str().unwrap(), "b"]).unwrap();
        checkpoint(&b, "Another").unwrap();
        let own = git(&b, &["rev-parse", "--git-dir"]).unwrap();
        assert!(own.trim().ends_with("worktrees/b"), "{own}");
        assert_eq!(turns(&b).len(), 1);
        assert!(restore(&b, &of_b.commit).is_err());
        assert_eq!(turns(&there), [of_a]);
    }

    /// A copied repository has the turns it was copied with, and from then on its own. A copy of
    /// a worktree's folder has the same git dir as the first, so it's given none of its turns.
    #[test]
    fn a_copied_repository_has_its_own_turns_from_then_on() {
        let (dir, a, b) = two_worktrees();
        let copied = |from: &Path, to: &str| {
            let to = dir.path().join(to);
            copy(from, &to);
            to
        };
        let first = checkpoint(&a, "A").unwrap();
        let of_b = checkpoint(&b, "B").unwrap();
        let other = copied(&a, "copy of a");
        assert_eq!(turns(&other), std::slice::from_ref(&first));
        write(&other, "kept.txt", "in the copy\n");
        let since = checkpoint(&other, "Copy").unwrap();
        assert_eq!(turns(&other), [first.clone(), since.clone()]);
        assert_eq!(turns(&a), [first]);
        assert!(restore(&a, &since.commit).is_err());
        let other = copied(&b, "copy of b");
        assert!(turns(&other).is_empty());
        assert_eq!(why_no_turns(&other), Some(NO_ID));
        assert!(restore(&other, &of_b.commit).is_err());
        assert_eq!(turns(&b), [of_b]);
    }

    /// Two folders whose `.git` names one git dir, by a file or a link, can't be told apart by it:
    /// neither has turns (codex-review on #275).
    #[cfg(unix)]
    #[test]
    fn folders_that_share_a_git_dir_have_no_turns() {
        for linked in [false, true] {
            let made = crate::git::tests::repo();
            let dir = tempfile::tempdir().unwrap();
            let (a, b) = (dir.path().join("a"), dir.path().join("b"));
            fs::create_dir(&a).unwrap();
            write(&a, "kept.txt", "a's\n");
            let own = dir.path().join("own.git");
            if linked {
                fs::rename(made.path().join(".git"), &own).unwrap();
                std::os::unix::fs::symlink(&own, a.join(".git")).unwrap();
            } else {
                let at = format!("--separate-git-dir={}", own.display());
                git(&a, &["init", "-q", &at]).unwrap();
            }
            copy(&a, &b);
            write(&b, "kept.txt", "b's\n");
            let said = |root: &Path, what: &str| git(root, &["rev-parse", what]).unwrap();
            assert_ne!(said(&a, "--show-toplevel"), said(&b, "--show-toplevel"));
            let dirs = [&a, &b].map(|root| said(root, "--absolute-git-dir"));
            assert_eq!(dirs[0], dirs[1]);
            for root in [&a, &b] {
                let turn = checkpoint(root, "Turn").unwrap();
                for root in [&a, &b] {
                    assert!(turns(root).is_empty());
                    assert_eq!(why_no_turns(root), Some(NO_ID));
                    assert!(restore(root, &turn.commit).is_err());
                    assert!(undo_turn(root, &turn.commit, None).is_err());
                }
            }
            for (root, text) in [(&a, "a's\n"), (&b, "b's\n")] {
                assert_eq!(fs::read_to_string(root.join("kept.txt")).unwrap(), text);
            }
            // As a bare repository given a folder to work in is: nothing in it names one.
            let bare = dir.path().join("bare.git");
            git(
                dir.path(),
                &["init", "-q", "--bare", bare.to_str().unwrap()],
            )
            .unwrap();
            assert!(!owns(&bare, true, &a));
        }
    }

    /// A submodule's git dir says where its worktree is, so it has turns, and a copy of its folder
    /// has none: git takes the first one's folder for its top.
    #[test]
    fn a_submodule_has_turns_and_a_copy_of_its_folder_none() {
        let (made, other) = (crate::git::tests::repo(), crate::git::tests::repo());
        let root = made.path();
        let from = other.path().to_str().unwrap();
        let allow = "protocol.file.allow=always";
        git(root, &["-c", allow, "submodule", "add", "-q", from, "mod"]).unwrap();
        let module = root.join("mod");
        assert!(module.join(".git").is_file());
        let turn = checkpoint(&module, "Module").unwrap();
        assert_eq!(turns(&module), std::slice::from_ref(&turn));
        write(
            &module, "kept.txt", "changed
",
        );
        let beside = root.join("mod2");
        copy(&module, &beside);
        assert!(turns(&beside).is_empty());
        assert_eq!(why_no_turns(&beside), Some(NO_ID));
        assert!(restore(&beside, &turn.commit).is_err());
        let read = |root: &Path| fs::read_to_string(root.join("kept.txt")).unwrap();
        assert_eq!(
            read(&module),
            "changed
"
        );
        restore(&module, &turn.commit).unwrap();
        assert_ne!(
            read(&module),
            "changed
"
        );
        assert_eq!(
            read(&beside),
            "changed
"
        );
        // The repository around it has turns of its own.
        let around = checkpoint(root, "Around").unwrap();
        assert_eq!(turns(root), [around]);
    }

    /// Many checkpoints at once in a worktree that has no id yet all end with the same one, and
    /// one that's there is never written over, even where it can't be read as an id.
    #[test]
    fn a_worktrees_id_is_made_once() {
        for _ in 0..20 {
            let dir = tempfile::tempdir().unwrap();
            let start = std::sync::Barrier::new(8);
            let ids: Vec<_> = std::thread::scope(|scope| {
                let made: Vec<_> = (0..8)
                    .map(|_| {
                        scope.spawn(|| {
                            start.wait();
                            worktree_id(dir.path()).unwrap()
                        })
                    })
                    .collect();
                made.into_iter().map(|id| id.join().unwrap()).collect()
            });
            assert!(ids.iter().all(|id| *id == ids[0]), "{ids:?}");
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(ID_FILE), "").unwrap();
        assert_eq!(worktree_id(dir.path()), None);
        assert_eq!(fs::read(dir.path().join(ID_FILE)).unwrap(), b"");
    }

    /// Where the worktree's id can't be read or made no turn is offered, not one of its own
    /// either, and one saved meanwhile is nobody's, also once the id can be read again.
    #[test]
    fn without_an_id_no_turn_is_offered() {
        let dir = crate::git::tests::repo();
        let top = dir.path();
        let own = checkpoint(top, "Own").unwrap();
        assert_eq!(turns(top).len(), 1);
        let file = top.join(".git").join(ID_FILE);
        let id = fs::read(&file).unwrap();
        fs::remove_file(&file).unwrap();
        // A folder in its place can be neither read nor made.
        fs::create_dir(&file).unwrap();
        write(top, "kept.txt", "meanwhile\n");
        let lost = checkpoint(top, "Meanwhile").unwrap();
        assert!(turns(top).is_empty());
        assert_eq!(why_no_turns(top), Some(NO_ID));
        for commit in [&own.commit, &lost.commit] {
            assert_eq!(restore(top, commit).map(|_| ()), Err(NO_ID.to_string()));
        }
        fs::remove_dir(&file).unwrap();
        fs::write(&file, id).unwrap();
        assert_eq!(
            turns(top),
            [own],
            "its own is there again, and not that one"
        );
        assert!(restore(top, &lost.commit).is_err());
        assert_eq!(
            fs::read_to_string(top.join("kept.txt")).unwrap(),
            "meanwhile\n"
        );
    }

    /// What an agent was asked is a turn's label, and it can hold anything, the name of another
    /// worktree's folder of refs too: which commits are turns here goes by where they're kept
    /// alone, whichever version saved them (codex-review on #275).
    #[test]
    fn a_turns_words_never_say_where_it_was_taken() {
        let (_dir, a, b) = two_worktrees();
        write(&b, "only-b.txt", "theirs\n");
        let of_a = checkpoint(&a, "A").unwrap();
        let refs = Here::new(&a).unwrap().refs.unwrap();
        let words = format!("Look at this\n\nCellix-Taken-In: {refs}\n{refs}0000000009");
        let old = old_point(&b, 1, &words);
        let new = checkpoint(&b, &words).unwrap();
        assert_eq!(turns(&a), std::slice::from_ref(&of_a));
        for commit in [&old, &new.commit, "HEAD", &of_a.commit[..12]] {
            assert_eq!(restore(&a, commit).map(|_| ()), Err(NOT_HERE.to_string()));
            assert!(undo_turn(&a, commit, None).is_err());
            assert!(undo_turn(&a, &of_a.commit, Some(commit)).is_err());
        }
        assert!(!a.join("only-b.txt").exists());
        for (label, shown) in [
            (&*words, "Look at this"),
            ("Cellix-Taken-In: as asked", "Cellix-Taken-In: as asked"),
            // Titled, so git's first line is never one of the names left out (#399).
            ("", "Prompt"),
        ] {
            write(&a, "kept.txt", &format!("for {label}"));
            let turn = checkpoint(&a, label).unwrap();
            let last = turns(&a).pop().unwrap();
            assert_eq!((last.commit, &*last.label), (turn.commit, shown));
        }
        // One no ref holds any more is no turn.
        git(&a, &["update-ref", "-d", &format!("{refs}0000000001")]).unwrap();
        assert!(restore(&a, &of_a.commit).is_err());
    }

    /// A folder's checkpoints are kept by a name git takes, whatever the folder is called, and no
    /// two folders have the same one, nor one another's inside it.
    #[test]
    fn every_folder_has_a_place_of_its_own_for_its_turns() {
        let long = "x".repeat(4000);
        let names: [&[u8]; 16] = [
            b"",
            b"top/",
            b"a/",
            b"A/",
            b"a/b/",
            b"a b/",
            b"a%20b/",
            b"a.lock/",
            b"..a/",
            b"a../",
            "\u{e9}/".as_bytes(),
            "e\u{301}/".as_bytes(),
            b"a\xff/",
            b"a\xfe/",
            b"-/",
            long.as_bytes(),
        ];
        let dir = crate::git::tests::repo();
        let mut seen = std::collections::HashSet::new();
        for name in names {
            let scope = scope(name);
            let whole = format!("{PLACES}id/{scope}/0000000001");
            git(dir.path(), &["check-ref-format", &whole]).unwrap();
            assert!(scope.len() <= 64 && !scope.contains('/'));
            assert!(seen.insert(scope.to_lowercase()), "{name:?}");
        }
        // Through git: a folder and one in it, with names a ref can't have.
        let top = dir.path();
        for name in ["a b..c.lock", "a b..c.lock/\u{e9} ~^:?*[", "a b..c"] {
            let sub = top.join(name);
            // Windows takes no such names.
            if fs::create_dir(&sub).is_err() {
                continue;
            }
            write(&sub, "f.txt", name);
            let turn = checkpoint(&sub, name).unwrap();
            assert_eq!((turn.number, turns(&sub)), (1, vec![turn.clone()]));
        }
        assert!(turns(top).is_empty());
    }

    /// Two folders whose names differ only in a byte that's no text are two places.
    #[cfg(target_os = "linux")]
    #[test]
    fn folders_that_differ_in_a_byte_that_is_no_text_have_their_own_turns() {
        use std::os::unix::ffi::OsStrExt;
        let dir = crate::git::tests::repo();
        let made = [(b"a\xff", "One"), (b"a\xfe", "Other")].map(|(name, label)| {
            let sub = dir.path().join(std::ffi::OsStr::from_bytes(name));
            fs::create_dir(&sub).unwrap();
            // Else both are the same tree, and in the same second git makes one commit of them.
            write(&sub, "f.txt", label);
            let turn = checkpoint(&sub, label).unwrap();
            (sub, turn)
        });
        let [(one, first), (other, second)] = &made;
        assert_ne!(first.commit, second.commit);
        let refs = |sub: &Path| Here::new(sub).unwrap().refs.unwrap();
        assert_ne!(refs(one), refs(other));
        for (sub, turn) in &made {
            assert_eq!(turns(sub), std::slice::from_ref(turn));
        }
        for (sub, turn) in [(one, second), (other, first)] {
            assert_eq!(
                restore(sub, &turn.commit).map(|_| ()),
                Err(NOT_HERE.to_string())
            );
        }
    }

    #[test]
    #[cfg(unix)]
    fn an_undos_merge_is_the_persons_alone_and_never_written_through_a_link() {
        use std::os::unix::fs::PermissionsExt;
        // SAFETY: umask only sets this process's mask.
        unsafe { libc::umask(0o022) };
        let elsewhere = tempfile::tempdir().unwrap();
        let planted: Vec<_> = (0..256)
            .map(|n| std::env::temp_dir().join(format!("cellix-undo-{}-{n}", std::process::id())))
            .filter(|at| std::os::unix::fs::symlink(elsewhere.path(), at).is_ok())
            .collect();
        let put = merged(b"a\nb\n", b"a\n", b"a\n");
        for at in planted {
            let _ = fs::remove_file(at);
        }
        assert_eq!(put.as_deref(), Ok(&b"a\nb\n"[..]));
        let taken = fs::read_dir(elsewhere.path()).unwrap().count();
        assert_eq!(taken, 0, "written through a link");
        let made = scratch().unwrap();
        let folder: &Path = made.as_ref();
        let mode = fs::symlink_metadata(folder).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    /// Undoing a turn takes back what it wrote and keeps what came after: another file a
    /// later turn changed, and the later turn's lines in a file both changed. Where the later
    /// turn changed the very lines, the file is left and named.
    #[test]
    fn undoing_one_turn_keeps_what_came_after() {
        let dir = repo();
        let root = dir.path();
        let lines = |n: &[&str]| n.iter().map(|l| format!("{l}\n")).collect::<String>();
        write(
            root,
            "a.txt",
            &lines(&["1", "2", "3", "4", "5", "6", "7", "8"]),
        );
        write(root, "b.txt", "b\n");
        write(root, "c.txt", "c\n");
        let first = checkpoint(root, "turn one").unwrap();
        // Turn one: a.txt's first line, a new file, and c.txt.
        write(
            root,
            "a.txt",
            &lines(&["one", "2", "3", "4", "5", "6", "7", "8"]),
        );
        write(root, "new.txt", "made\n");
        write(root, "c.txt", "c by one\n");
        let second = checkpoint(root, "turn two").unwrap();
        // Turn two, after it: a.txt's last line, b.txt, and c.txt's very line.
        write(
            root,
            "a.txt",
            &lines(&["one", "2", "3", "4", "5", "6", "7", "eight"]),
        );
        write(root, "b.txt", "b by two\n");
        write(root, "c.txt", "c by two\n");

        let undone = undo_turn(root, &first.commit, Some(&second.commit)).unwrap();
        assert_eq!(undone.files, 2, "{undone:?}");
        let left: Vec<_> = undone.left.iter().map(|l| (&*l.path, &*l.why)).collect();
        let why = "later work changed the same lines";
        assert_eq!(left, [(Path::new("c.txt"), why)]);
        assert_eq!(
            fs::read_to_string(root.join("a.txt")).unwrap(),
            lines(&["1", "2", "3", "4", "5", "6", "7", "eight"]),
            "turn one's line goes, turn two's stays"
        );
        assert!(!root.join("new.txt").exists(), "what it made goes");
        assert_eq!(
            fs::read_to_string(root.join("b.txt")).unwrap(),
            "b by two\n"
        );
        assert_eq!(
            fs::read_to_string(root.join("c.txt")).unwrap(),
            "c by two\n"
        );
        // And it can be undone: a checkpoint of the tree as it was stands last.
        let last = turns(root).last().cloned().unwrap();
        assert_eq!(last.label, "Before undoing a turn");
        assert_eq!(text_at(root, &last.commit, Path::new("new.txt")), "made\n");
    }

    fn write(root: &Path, name: &str, text: &str) {
        fs::write(root.join(name), text).unwrap();
    }

    #[test]
    fn a_checkpoint_taken_meanwhile_is_neither_replaced_nor_its_index_lost() {
        let dir = repo();
        let root = dir.path();
        write(root, "kept.txt", "first\n");
        let first = checkpoint(root, "agent one").unwrap();
        let refs = Here::new(root).unwrap().refs.unwrap();
        // Another agent's checkpoint took the next number after this one looked.
        write(root, "kept.txt", "second\n");
        let other = checkpoint(root, "agent two").unwrap();
        assert_eq!(
            claim(root, &refs, &first.commit, other.number),
            Some(other.number + 1)
        );
        let kept = turns(root);
        assert!(
            kept.iter()
                .any(|k| k.number == other.number && k.commit == other.commit)
        );
        // And while another checkpoint holds the shared index, this one is still taken, and
        // the shared index, which saves hashing every file again, is kept.
        let git_dir = root.join(".git");
        let shared = git_dir.join(SHARED);
        let is = || {
            (
                fs::read(&shared).unwrap(),
                fs::metadata(&shared).unwrap().modified().unwrap(),
            )
        };
        let (lock, was) = (IndexLock::take(&shared).unwrap(), is());
        write(root, "kept.txt", "third\n");
        let third = checkpoint(root, "agent three");
        assert!(third.is_some(), "taken from a copy of its own");
        assert!(is() == was, "the shared one was replaced");
        // And it's still held, whatever that one did, till whoever has it lets go.
        assert!(IndexLock::take(&shared).is_err(), "it lost its lock");
        drop(lock);
        write(root, "kept.txt", "fourth\n");
        assert!(checkpoint(root, "agent four").is_some());
        assert!(is() != was, "never replaced again");
    }

    #[test]
    fn checkpoints_taken_at_once_each_keep_their_own() {
        let dir = repo();
        write(dir.path(), "kept.txt", "a turn begins\n");
        let root = dir.path().to_path_buf();
        let taken: Vec<Turn> = std::thread::scope(|scope| {
            let runs: Vec<_> = (0..4)
                .map(|n| {
                    let root = &root;
                    scope.spawn(move || checkpoint(root, &format!("agent {n}")))
                })
                .collect();
            runs.into_iter()
                .map(|run| run.join().unwrap())
                .collect::<Option<_>>()
        })
        .expect("every checkpoint is taken");
        let kept = turns(&root);
        for turn in &taken {
            assert!(
                kept.iter()
                    .any(|k| k.number == turn.number && k.commit == turn.commit),
                "{turn:?} was replaced: {kept:?}"
            );
        }
        let git_dir = root.join(".git");
        assert!(git_dir.join(SHARED).exists(), "the shared index is kept");
        assert!(
            !fs::read_dir(&git_dir)
                .unwrap()
                .flatten()
                .any(|e| e.file_name().to_string_lossy().starts_with("cellix-index-"))
        );
    }

    #[test]
    fn a_checkpoint_sees_what_changed_after_it() {
        let dir = repo();
        write(dir.path(), "kept.txt", "before the turn\n");
        let turn = checkpoint(dir.path(), "first prompt").unwrap();
        write(dir.path(), "kept.txt", "after the turn\n");
        write(dir.path(), "made.txt", "new\n");
        let changes = changed_since(dir.path(), &turn.commit);
        assert_eq!(changes.len(), 2, "{changes:?}");
        let old = text_at(dir.path(), &turn.commit, Path::new("kept.txt"));
        assert_eq!(old, "before the turn\n");
    }

    #[test]
    fn checkpoints_leave_the_index_and_branch_alone() {
        let dir = repo();
        write(dir.path(), "kept.txt", "changed\n");
        let head = git(dir.path(), &["rev-parse", "HEAD"]);
        checkpoint(dir.path(), "x").unwrap();
        assert_eq!(git(dir.path(), &["rev-parse", "HEAD"]), head);
        assert_eq!(
            git(dir.path(), &["diff", "--cached", "--name-only"]).unwrap(),
            ""
        );
    }

    /// In a repository with no commit yet, undoing a turn takes back what the turn did and leaves
    /// what was there before the first one.
    #[test]
    fn undo_in_a_new_repository_keeps_what_was_there_before() {
        for whole in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            git(root, &["init", "-q"]).unwrap();
            fs::create_dir(root.join("sub")).unwrap();
            // The first name git lists, with a space before it, was read without the space, so
            // it wasn't in the first point, and undoing the turn took it away (codex-review).
            let mut there = vec![" notes.txt", "notes.txt", "sub/deep.txt"];
            for name in ["last ", "tab\tin.txt", "line\nbreak", "page[1].txt"] {
                // Windows has no such names.
                if fs::write(root.join(name), "").is_ok() && root.join(name).is_file() {
                    there.push(name);
                }
            }
            for name in &there {
                fs::write(root.join(name), format!("{name}, before\n")).unwrap();
            }
            let turn = checkpoint(root, "First").unwrap();
            for name in [" a.txt", "made.txt", "page1.txt"] {
                fs::write(root.join(name), "by the turn\n").unwrap();
            }
            fs::write(root.join("sub/deep.txt"), "changed\n").unwrap();
            if whole {
                restore(root, &turn.commit).unwrap();
            } else {
                undo_turn(root, &turn.commit, None).unwrap();
            }
            let read = |name: &str| fs::read_to_string(root.join(name)).ok();
            for name in there {
                assert_eq!(read(name), Some(format!("{name}, before\n")), "{name:?}");
            }
            for name in [" a.txt", "made.txt", "page1.txt"] {
                assert_eq!(read(name), None);
            }
            assert!(git(root, &["rev-parse", "--verify", "-q", "HEAD"]).is_none());
        }
    }

    /// A new file git lists and Cellix can't look at isn't left out unsaid: no point is taken.
    #[cfg(unix)]
    #[test]
    fn a_file_that_cant_be_looked_at_is_never_left_out_unsaid() {
        use std::os::unix::fs::PermissionsExt;
        let dir = repo();
        let root = dir.path();
        let sub = root.join("sub");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("f.txt"), "there\n").unwrap();
        let open = |mode| fs::set_permissions(&sub, fs::Permissions::from_mode(mode)).unwrap();
        // Its names can be read, and nothing of the files.
        open(0o444);
        let listed = git(root, &["ls-files", "-o", "--exclude-standard", "."]);
        let taken = checkpoint(root, "Closed");
        open(0o755);
        assert_eq!(listed.as_deref(), Some("sub/f.txt\n"));
        assert_eq!(taken, None);
        let turn = checkpoint(root, "Open").unwrap();
        assert_eq!(
            text_at(root, &turn.commit, Path::new("sub/f.txt")),
            "there\n"
        );
    }

    /// The git dir's own name is kept to the byte too, a space at its end with it.
    #[test]
    fn a_git_dir_whose_name_ends_in_a_space_has_checkpoints() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("work");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("f.txt"), "was\n").unwrap();
        let own = dir.path().join("own ");
        let at = format!("--separate-git-dir={}", own.display());
        git(&root, &["init", "-q", &at]).unwrap();
        let turn = checkpoint(&root, "First").unwrap();
        assert_eq!(text_at(&root, &turn.commit, Path::new("f.txt")), "was\n");
        if own.join("HEAD").is_file() && !cfg!(windows) {
            assert!(own.join(SHARED).is_file());
            assert!(!dir.path().join("own").exists());
        }
    }

    /// Where git tracks nothing yet, in a new repository or a folder of new files, a turn is
    /// saved like any other: git refused to look for changes there, and none was.
    #[test]
    fn a_folder_with_nothing_tracked_yet_has_checkpoints() {
        let (new, dir) = (tempfile::tempdir().unwrap(), repo());
        git(new.path(), &["init", "-q"]).unwrap();
        let sub = dir.path().join("sub");
        fs::create_dir(&sub).unwrap();
        for root in [new.path(), &sub] {
            checkpoint(root, "Nothing there").unwrap();
            fs::write(root.join("f.txt"), "was\n").unwrap();
            let turn = checkpoint(root, "First").unwrap();
            assert_eq!(text_at(root, &turn.commit, Path::new("f.txt")), "was\n");
            fs::write(root.join("f.txt"), "now\n").unwrap();
            let turn = checkpoint(root, "Second").unwrap();
            assert_eq!(text_at(root, &turn.commit, Path::new("f.txt")), "now\n");
            assert_eq!(turns(root).len(), 3);
        }
    }

    #[test]
    fn a_large_untracked_file_stays_out_of_checkpoints() {
        let dir = repo();
        write(dir.path(), "notes.txt", "small\n");
        let big = vec![b'x'; LARGEST_UNTRACKED as usize + 1];
        fs::write(dir.path().join("dump.bin"), big).unwrap();
        let turn = checkpoint(dir.path(), "prompt").unwrap();
        let files = git(dir.path(), &["ls-tree", "-r", "--name-only", &turn.commit]).unwrap();
        assert!(files.lines().any(|f| f == "notes.txt"), "{files}");
        assert!(!files.lines().any(|f| f == "dump.bin"), "{files}");
        // Nor does it show as a change the agent made.
        write(dir.path(), "notes.txt", "edited\n");
        let changes = changed_since(dir.path(), &turn.commit);
        assert_eq!(changes.len(), 1, "{changes:?}");
    }

    #[test]
    fn the_checkpoint_index_is_kept_and_follows_the_tree() {
        let dir = repo();
        write(dir.path(), "made.txt", "one\n");
        let first = checkpoint(dir.path(), "one").unwrap();
        let git_dir = git(dir.path(), &["rev-parse", "--absolute-git-dir"]).unwrap();
        assert!(Path::new(git_dir.trim()).join(SHARED).exists());
        // A file an earlier checkpoint took in, then deleted, leaves the next one.
        fs::remove_file(dir.path().join("made.txt")).unwrap();
        write(dir.path(), "kept.txt", "changed again\n");
        let second = checkpoint(dir.path(), "two").unwrap();
        let files = git(
            dir.path(),
            &["ls-tree", "-r", "--name-only", &second.commit],
        )
        .unwrap();
        assert!(!files.lines().any(|f| f == "made.txt"), "{files}");
        assert_eq!(
            text_at(dir.path(), &second.commit, Path::new("kept.txt")),
            "changed again\n"
        );
        assert_eq!(
            text_at(dir.path(), &first.commit, Path::new("made.txt")),
            "one\n"
        );
    }

    #[test]
    fn an_unchanged_tree_adds_no_checkpoint() {
        let dir = repo();
        checkpoint(dir.path(), "one").unwrap();
        checkpoint(dir.path(), "two").unwrap();
        assert_eq!(turns(dir.path()).len(), 1);
    }

    #[test]
    fn undoing_a_turn_can_be_undone() {
        let dir = repo();
        write(dir.path(), "kept.txt", "good\n");
        let turn = checkpoint(dir.path(), "prompt").unwrap();
        write(dir.path(), "kept.txt", "agent edit\n");
        write(dir.path(), "made.txt", "agent file\n");
        assert_eq!(restore(dir.path(), &turn.commit), Ok(2));
        assert_eq!(
            fs::read_to_string(dir.path().join("kept.txt")).unwrap(),
            "good\n"
        );
        assert!(!dir.path().join("made.txt").exists());

        let undo_point = turns(dir.path()).last().unwrap().commit.clone();
        restore(dir.path(), &undo_point).unwrap();
        let kept = fs::read_to_string(dir.path().join("kept.txt")).unwrap();
        assert_eq!(kept, "agent edit\n");
        assert!(dir.path().join("made.txt").exists());
    }
}
