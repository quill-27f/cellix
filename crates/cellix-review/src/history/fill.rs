//! Reads a project into the index its checkpoints keep, after one that ran out of time. That
//! one's git is ended, and what it had read with it, so where reading a project takes longer than
//! a prompt may wait, no checkpoint was ever made. This reads it in small parts, each kept as
//! soon as it's done, so a later checkpoint has only the rest to read.
//!
//! It changes nothing but that index: it makes no tree, no commit and no ref, whatever comes of it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use super::{
    EVERY_FILE, IndexLock, LARGEST_UNTRACKED, Own, by_rules, drop_from, entries, git_with_index,
    leave_out, missing, prefix, shared_index,
};
use crate::git::{
    Stop, command, fields, git_bytes, helpers_ended, low, path_of, path_said, said_by, stopped,
};
use crate::look::standing;

/// How much a pass takes on.
struct Limits {
    /// Files in one part, and their bytes, by which a prompt waits for no more than one. A
    /// tracked file larger than that is a part of its own.
    files: usize,
    bytes: u64,
    /// How long one part may take in all, the wait for the index too, as a disk or a filter that
    /// hangs is only seen by that.
    part: Duration,
    whole: Duration,
    /// The room there has to be for it to begin, and to go on: what's read is kept in `.git`.
    first: u64,
    after: u64,
    /// The rest between two parts. A checkpoint that waits looks every 20 ms.
    rest: Duration,
}

const LIMITS: Limits = Limits {
    files: 1000,
    bytes: 32 << 20,
    part: Duration::from_secs(2 * 60),
    whole: Duration::from_secs(10 * 60),
    first: 5 << 30,
    after: 2 << 30,
    rest: Duration::from_millis(100),
};
/// How many parts may fail one after another, as each does on a full disk.
const FAILED_MOST: usize = 3;

/// How a pass ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ended {
    /// All there was is read, but for parts that failed.
    Done,
    /// Another one is at it, in this folder or another of the repository.
    Another,
    /// There's little room, or the system doesn't say how much.
    NoRoom,
    OutOfTime,
    Failed,
}

/// Reads the project in `root` for the checkpoints to come. For a thread of its own, or a
/// process: it can take ten minutes. Only one runs in a repository at a time.
pub fn fill_cache(root: &Path) {
    let _ = fill(root, &LIMITS, &free_space, &mut |_| true);
}

/// The same with `limits` and the room `free` says there is. `between` is told how many parts are
/// done after each, and says whether to go on.
fn fill(
    root: &Path,
    limits: &Limits,
    free: &dyn Fn(&Path) -> Option<u64>,
    between: &mut dyn FnMut(usize) -> bool,
) -> Ended {
    let began = Instant::now();
    let whole = limits.whole;
    let stop = Stop::when(move || began.elapsed() >= whole);
    let ended = stop.over(|| parts(root, limits, &stop, free, between));
    match ended {
        _ if stop.stopped() => Ended::OutOfTime,
        Some(ended) => ended,
        None => Ended::Failed,
    }
}

fn parts(
    root: &Path,
    limits: &Limits,
    whole: &Stop,
    free: &dyn Fn(&Path) -> Option<u64>,
    between: &mut dyn FnMut(usize) -> bool,
) -> Option<Ended> {
    let dir = path_said(root, &["rev-parse", "--absolute-git-dir"])?;
    // Worktrees have an index each, and one store for what's read.
    let args = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
    let store = path_said(root, &args)?;
    // Both before anything that takes long.
    let Ok(_only) = IndexLock::take(&store.join(super::SHARED).with_extension("fill")) else {
        return Some(Ended::Another);
    };
    if free(&store).is_none_or(|room| room < limits.first) {
        return Some(Ended::NoRoom);
    }
    let shared = shared_index(root, &dir)?;
    let room = || free(&store);
    let filling = Filling {
        root,
        dir: &dir,
        shared: &shared,
        limits,
        room: &room,
    };
    let one = || {
        let (asked, most, whole) = (Instant::now(), limits.part, whole.clone());
        Stop::when(move || asked.elapsed() >= most || whole.stopped())
    };
    one().over(|| filling.begin())?;
    let mut tried = BTreeSet::new();
    let (mut done, mut failed) = (0, 0);
    loop {
        let time = one();
        let came = time.over(|| filling.part(&mut tried));
        if stopped() {
            return None;
        }
        if time.stopped() {
            return Some(Ended::Failed);
        }
        match came? {
            Part::Nothing => return Some(Ended::Done),
            Part::NoRoom => return Some(Ended::NoRoom),
            Part::Added => {
                failed = 0;
                done += 1;
            }
            Part::Failed => {
                failed += 1;
                if failed == FAILED_MOST {
                    return Some(Ended::Failed);
                }
            }
        }
        if !between(done) {
            return Some(Ended::OutOfTime);
        }
        // A prompt that waits goes first.
        std::thread::sleep(limits.rest);
    }
}

/// What came of one part.
enum Part {
    Added,
    Failed,
    /// All that can be read is.
    Nothing,
    NoRoom,
}

struct Filling<'a> {
    root: &'a Path,
    dir: &'a Path,
    shared: &'a Path,
    limits: &'a Limits,
    room: &'a dyn Fn() -> Option<u64>,
}

impl Filling<'_> {
    /// Whoever has the index is making a checkpoint, and that goes first.
    fn lock(&self) -> Option<IndexLock> {
        loop {
            if let Some(lock) = IndexLock::wait(self.shared) {
                return Some(lock);
            }
            if stopped() || helpers_ended() {
                return None;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// An index of its own with what the shared one holds, by the shared one's date.
    fn own(&self) -> Option<Own> {
        let mut own = Own::new(self.dir);
        match fs::File::open(self.shared) {
            Ok(seed) => own.copy(seed, true).ok()?,
            // Nothing in it that isn't read now.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => own.looked = own.began,
            Err(_) => return None,
        }
        own.whole = true;
        Some(own)
    }

    fn names(&self, own: &Own) -> Option<Vec<u8>> {
        let mut asked = command(self.root);
        asked.args(EVERY_FILE).env("GIT_INDEX_FILE", &own.at);
        said_by(asked, None, None)
    }

    /// Takes out what may have changed since the index's date, to be read again with what was
    /// never in it, and dates it now. By its old date git would take every file read here that
    /// changed since for one that may have changed again, and the next checkpoint would read them
    /// all once more. What stays was looked at after its last change, so it's as good by any date.
    ///
    /// And what git hasn't the words of any more: nothing refers to those a pass read till there's
    /// a checkpoint, so git can clear them away, and by its date the file would never be read.
    fn begin(&self) -> Option<()> {
        let _lock = self.lock()?;
        let mut own = self.own()?;
        if !own.made {
            return Some(());
        }
        let tracked = git_bytes(self.root, &EVERY_FILE)?;
        leave_out(self.root, &mut own, &fields(&tracked).into_iter().collect())?;
        // Some systems date a file by the second.
        let since = own.looked - Duration::from_secs(1);
        let args = ["ls-files", "-s", "-z", "."];
        let has = git_with_index(self.root, &own.at, &args)?;
        let has: Vec<_> = entries(&has).collect::<Option<_>>()?;
        let words: Vec<&str> = has.iter().filter_map(|(id, _)| *id).collect();
        let lost = missing(self.root, &words)?;
        let mut out = Vec::new();
        for (id, name) in has {
            if stopped() {
                return None;
            }
            let stands = readable(self.root, name)
                .is_some_and(|found| touched(&found).is_some_and(|at| at < since));
            if !stands || id.is_none_or(|id| lost.contains(id)) {
                out.extend(name);
                out.push(0);
            }
        }
        drop_from(self.root, &mut own, &out)?;
        own.looked = own.began;
        own.date();
        own.publish(self.shared);
        Some(())
    }

    /// Reads one part and keeps it. What's in it is asked only once the index is had, by the
    /// project's index and rules as they are then: a file can have been taken out of git, or
    /// ignored, since the part before.
    fn part(&self, tried: &mut BTreeSet<Vec<u8>>) -> Option<Part> {
        let _lock = self.lock()?;
        let mut own = self.own()?;
        let tracked = git_bytes(self.root, &EVERY_FILE)?;
        let tracked: BTreeSet<&[u8]> = fields(&tracked).into_iter().collect();
        leave_out(self.root, &mut own, &tracked)?;
        // None where a `.gitignore` can't be read: what it keeps out would be among them.
        let (others, _) = by_rules(self.root, None, &prefix(self.root)?, &["-o"])?;
        let has = self.names(&own)?;
        let has: BTreeSet<&[u8]> = fields(&has).into_iter().collect();
        let Some(room) = (self.room)().and_then(|room| room.checked_sub(self.limits.after)) else {
            return Some(Part::NoRoom);
        };
        // A file so large that git packs it is packed once more as it's kept.
        let room = room / 2;
        let (mut part, mut files, mut bytes) = (BTreeMap::new(), 0, 0_u64);
        for name in tracked.iter().copied().chain(fields(&others)) {
            if files == self.limits.files {
                break;
            }
            if has.contains(name) || tried.contains(name) {
                continue;
            }
            if stopped() {
                return None;
            }
            let found = readable(self.root, name);
            let size = found.as_ref().map(fs::Metadata::len);
            let with = size.map_or(0, |size| bytes.saturating_add(size));
            // The next part's.
            if files > 0 && with > self.limits.bytes.min(room) {
                break;
            }
            tried.insert(name.to_vec());
            // One larger than a part is a part of its own. One there's no room for is left to the
            // checkpoint, as is one that's gone, or a folder by now.
            let takes =
                size.is_some_and(|size| size <= LARGEST_UNTRACKED || tracked.contains(name));
            if !takes || with > room {
                continue;
            }
            part.insert(name, found);
            files += 1;
            bytes = with;
        }
        if part.is_empty() {
            return Some(Part::Nothing);
        }
        let read = add(self.root, &mut own, part.keys().copied())
            .and_then(|()| self.leave_changed(&mut own, &part))
            .and_then(|()| own.settle(self.root));
        if read.is_none() {
            return Some(Part::Failed);
        }
        own.publish(self.shared);
        Some(Part::Added)
    }

    /// Takes out those of `part` that have changed since they were looked at, right before they
    /// were read, for the next checkpoint or pass to read. By more than git goes by: a change of
    /// the same length whose date was put back shows in when the file was last touched.
    fn leave_changed(
        &self,
        own: &mut Own,
        part: &BTreeMap<&[u8], Option<fs::Metadata>>,
    ) -> Option<()> {
        let as_it_was = |name: &[u8], was: &Option<fs::Metadata>| {
            let now = readable(self.root, name);
            was.as_ref()
                .zip(now.as_ref())
                .is_some_and(|(was, now)| stamp(was) == stamp(now))
        };
        let changed = part.iter().filter(|(name, was)| !as_it_was(name, was));
        drop_from(self.root, own, &listed(changed.map(|(name, _)| *name)))
    }
}

/// What tells whether a file was changed or replaced.
#[cfg(unix)]
fn stamp(found: &fs::Metadata) -> impl PartialEq + use<> {
    use std::os::unix::fs::MetadataExt;
    let dates = (
        found.mtime(),
        found.mtime_nsec(),
        found.ctime(),
        found.ctime_nsec(),
    );
    (dates, found.len(), found.ino(), found.mode())
}

#[cfg(not(unix))]
fn stamp(found: &fs::Metadata) -> impl PartialEq + use<> {
    (found.modified().ok(), found.len())
}

/// Names as git takes them on its input.
fn listed<'a>(names: impl Iterator<Item = &'a [u8]>) -> Vec<u8> {
    let mut all = Vec::new();
    for name in names {
        all.extend(name);
        all.push(0);
    }
    all
}

/// Reads the files named into `own`. Each name is one file's: where a folder has come in its
/// place, git takes nothing that's in it.
fn add<'a>(root: &Path, own: &mut Own, names: impl Iterator<Item = &'a [u8]>) -> Option<()> {
    let mut git = low(root);
    git.args(["update-index", "--add", "--remove", "--replace"])
        .args(["-z", "--stdin"]);
    own.read(root, git, listed(names))
}

/// What stands under a name git gave, if it's a file or a link.
fn readable(root: &Path, name: &[u8]) -> Option<fs::Metadata> {
    let path = path_of(name)?;
    standing(root, &path).ok()?;
    let found = fs::symlink_metadata(root.join(path)).ok()?;
    (found.is_file() || found.is_symlink()).then_some(found)
}

/// When a file was last changed, or put where it is: that leaves its own date as it was.
fn touched(found: &fs::Metadata) -> Option<SystemTime> {
    let changed = found.modified().ok()?;
    #[cfg(unix)]
    let changed = {
        use std::os::unix::fs::MetadataExt;
        let secs = Duration::from_secs(u64::try_from(found.ctime()).ok()?);
        changed.max(SystemTime::UNIX_EPOCH + secs)
    };
    Some(changed)
}

/// The room free where `folder` is, where the system can say.
#[cfg(unix)]
fn free_space(folder: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::CString::new(folder.as_os_str().as_bytes()).ok()?;
    // SAFETY: a valid path and a zeroed statvfs; the call writes only into it.
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let asked = unsafe { libc::statvfs(name.as_ptr(), &mut stat) };
    (asked == 0).then(|| (stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
}

#[cfg(not(unix))]
fn free_space(_folder: &Path) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    #[cfg(unix)]
    use super::super::CLOCK_SLACK;
    use super::super::tests::is_kept;
    #[cfg(unix)]
    use super::super::tests::{loses_words, sound, stores};
    use super::super::{SHARED, checkpoint, text_at};
    use super::*;
    use crate::git::git;
    use crate::git::tests::repo;

    const SMALL: Limits = Limits {
        files: 2,
        rest: Duration::ZERO,
        ..LIMITS
    };

    fn room(_: &Path) -> Option<u64> {
        Some(u64::MAX)
    }

    /// A project of its own with six files of the person's, `0.txt` and on, dated a little ahead:
    /// so each was changed in the second it's read in, however long that takes here.
    fn project() -> (tempfile::TempDir, PathBuf, SystemTime) {
        let dir = repo();
        let root = dir.path().canonicalize().unwrap();
        // By size and time alone, so a change neither shows can be made here.
        git(&root, &["config", "core.trustctime", "false"]).unwrap();
        let moment = SystemTime::now() + Duration::from_secs(60);
        for n in 0..6 {
            put(&root, n, "one", moment);
        }
        (dir, root, moment)
    }

    fn put(root: &Path, n: usize, words: &str, moment: SystemTime) {
        let file = root.join(format!("{n}.txt"));
        fs::write(&file, words).unwrap();
        let file = fs::OpenOptions::new().write(true).open(file).unwrap();
        file.set_modified(moment).unwrap();
    }

    fn cached(root: &Path) -> Vec<String> {
        let shared = root.join(".git").join(SHARED);
        let said = git_with_index(root, &shared, &["ls-files", "-z"]).unwrap_or_default();
        let names = fields(&said).into_iter();
        names
            .map(|name| String::from_utf8(name.to_vec()).unwrap())
            .collect()
    }

    /// It reads the whole project and makes nothing but the index: no ref, no tree, no commit.
    /// What's ignored or too large isn't in it, nor in `.git` at all.
    #[test]
    fn filling_the_cache_makes_no_checkpoint() {
        let (_dir, root, _) = project();
        fs::write(root.join(".gitignore"), "keys.env\n").unwrap();
        fs::write(root.join("keys.env"), "private\n").unwrap();
        let large = vec![b'x'; LARGEST_UNTRACKED as usize + 1];
        fs::write(root.join("large.bin"), large).unwrap();
        let every = [
            "cat-file",
            "--batch-all-objects",
            "--batch-check=%(objecttype)",
        ];
        let made = |root: &Path| {
            let said = git(root, &every).unwrap();
            said.lines().filter(|kind| *kind != "blob").count()
        };
        let (refs, before) = (git(&root, &["for-each-ref"]), made(&root));
        assert_eq!(fill(&root, &SMALL, &room, &mut |_| true), Ended::Done);
        assert_eq!(git(&root, &["for-each-ref"]), refs);
        assert_eq!(made(&root), before, "a tree or a commit was made");
        let has = cached(&root);
        for n in 0..6 {
            assert!(has.contains(&format!("{n}.txt")), "{has:?}");
        }
        assert!(has.contains(&"kept.txt".to_string()), "{has:?}");
        for out in ["keys.env", "large.bin"] {
            assert!(!has.contains(&out.to_string()), "{has:?}");
            let blob = git(&root, &["hash-object", out]).unwrap();
            assert_eq!(git(&root, &["cat-file", "-e", blob.trim()]), None, "{out}");
        }
        // And nothing of its own is left.
        let left = fs::read_dir(root.join(".git")).unwrap().flatten();
        let own = left.filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(super::super::OWN)
        });
        assert_eq!(own.count(), 0);
    }

    /// A file changed again in the second it was read, to words as long, is in the next
    /// checkpoint as it is: in the first part or a later one, with the pass done or cut short.
    #[test]
    fn a_checkpoint_after_filling_the_cache_has_the_files_as_they_are() {
        for (whole, changed) in [(true, 0), (true, 4), (false, 0), (false, 2)] {
            let (_dir, root, moment) = project();
            let said = format!("whole {whole}, file {changed}");
            let mut there = false;
            let seen = root.clone();
            let ended = fill(&root, &SMALL, &room, &mut |_| {
                let name = format!("{changed}.txt");
                if !there && cached(&seen).contains(&name) {
                    there = true;
                    put(&seen, changed, "two", moment);
                }
                whole || !there
            });
            let wanted = if whole { Ended::Done } else { Ended::OutOfTime };
            assert_eq!(ended, wanted, "{said}");
            assert!(there, "it was never read: {said}");
            // Git's own look at it by size and time sees nothing.
            let turn = checkpoint(&root, "Next").unwrap();
            for n in 0..6 {
                let words = text_at(&root, &turn.commit, Path::new(&format!("{n}.txt")));
                let wanted = if n == changed { "two" } else { "one" };
                assert_eq!(words, wanted, "{n}.txt: {said}");
            }
        }
    }

    /// Between two parts the index is free, so a checkpoint that waits is made; and while a part
    /// hangs, one that has little time ends in time. The part is ended, and the pass with it.
    #[cfg(unix)]
    #[test]
    fn filling_the_cache_holds_up_no_checkpoint() {
        let (_dir, root, _) = project();
        // It reads what the pass hasn't yet, so after it there's nothing left to read. That's in
        // the index only where it had it: held up, it goes by one of its own.
        let mut taken = Vec::new();
        let ended = fill(&root, &SMALL, &room, &mut |_| {
            let had = cached(&root).len();
            let asked = Instant::now();
            assert!(checkpoint(&root, "Between").is_some());
            let took = asked.elapsed();
            assert!(took < Duration::from_secs(10), "held up for {took:?}");
            taken.push((had, cached(&root).len()));
            true
        });
        assert_eq!(ended, Ended::Done);
        // The project's six files and the two it began with.
        assert_eq!(taken, [(SMALL.files, 8)]);

        let (_dir, root, _) = project();
        let hangs = "echo $$ > .git/hung; sleep 60; cat";
        git(&root, &["config", "filter.hangs.clean", hangs]).unwrap();
        fs::create_dir_all(root.join(".git/info")).unwrap();
        fs::write(root.join(".git/info/attributes"), "*.txt filter=hangs\n").unwrap();
        fs::write(root.join("kept.txt"), "changed\n").unwrap();
        let limits = Limits {
            part: Duration::from_secs(8),
            ..SMALL
        };
        let began = Instant::now();
        let filling = {
            let root = root.clone();
            std::thread::spawn(move || fill(&root, &limits, &room, &mut |_| true))
        };
        while !root.join(".git/hung").exists() {
            assert!(began.elapsed() < Duration::from_secs(30), "never hung");
            std::thread::sleep(Duration::from_millis(10));
        }
        let asked = Instant::now();
        let stop = Stop::when(move || asked.elapsed() >= Duration::from_secs(3));
        assert_eq!(stop.over(|| checkpoint(&root, "In time")), None);
        assert!(asked.elapsed() < Duration::from_secs(7), "it waited");
        assert_eq!(filling.join().unwrap(), Ended::Failed);
        assert!(began.elapsed() < Duration::from_secs(40), "it went on");
        assert!(super::super::turns(&root).is_empty());
        assert!(IndexLock::take(&root.join(".git").join(SHARED)).is_ok());
    }

    /// With another at it, or little room, it does nothing at all.
    #[test]
    fn the_cache_isnt_filled_twice_at_once_or_without_room() {
        let (_dir, root, _) = project();
        let shared = root.join(".git").join(SHARED);
        let slot = IndexLock::take(&shared.with_extension("fill")).unwrap();
        assert_eq!(fill(&root, &SMALL, &room, &mut |_| true), Ended::Another);
        drop(slot);
        for little in [None, Some(LIMITS.first - 1)] {
            assert_eq!(
                fill(&root, &SMALL, &|_| little, &mut |_| true),
                Ended::NoRoom
            );
        }
        assert!(!shared.exists());
        // It ends once what's left falls under what it keeps free.
        let asked = std::cell::Cell::new(0);
        let falls = |_: &Path| {
            asked.set(asked.get() + 1);
            Some(if asked.get() < 3 {
                u64::MAX
            } else {
                LIMITS.after - 1
            })
        };
        assert_eq!(fill(&root, &SMALL, &falls, &mut |_| true), Ended::NoRoom);
        let has = cached(&root);
        assert!(!has.is_empty(), "the first part isn't kept");
        assert!(!has.contains(&"5.txt".to_string()), "{has:?}");
    }

    /// Each part goes by the project as it is then. A file taken out of git and ignored since the
    /// last part isn't read, nor one that a checkpoint took in between and that's ignored since
    /// (codex-review on #398).
    #[test]
    fn a_file_ignored_while_the_cache_is_filled_stays_out() {
        for was_tracked in [true, false] {
            let (_dir, root, _) = project();
            fs::write(root.join("z.env"), "nothing yet\n").unwrap();
            if was_tracked {
                git(&root, &["add", "0.txt", "1.txt", "2.txt", "z.env"]).unwrap();
            }
            let mut first = true;
            let ended = fill(&root, &SMALL, &room, &mut |_| {
                if std::mem::take(&mut first) {
                    assert!(!cached(&root).contains(&"z.env".to_string()));
                    if was_tracked {
                        git(&root, &["rm", "-q", "--cached", "z.env"]).unwrap();
                    } else {
                        checkpoint(&root, "Between").unwrap();
                        assert!(cached(&root).contains(&"z.env".to_string()));
                    }
                    fs::write(root.join(".gitignore"), "z.env\n").unwrap();
                    fs::write(root.join("z.env"), "private words\n").unwrap();
                }
                true
            });
            assert_eq!(ended, Ended::Done);
            let has = cached(&root);
            assert!(has.contains(&".gitignore".to_string()), "{has:?}");
            assert!(!has.contains(&"z.env".to_string()), "{has:?}");
            assert!(!is_kept(&root, "private words\n"), "tracked: {was_tracked}");
        }
    }

    /// The same within one part, while a file before it is slow to read: its private words aren't in
    /// `.git`, with the part kept or failed once it had read them. One changed after it was read
    /// is left to the next checkpoint (codex-review on #398).
    #[cfg(unix)]
    #[test]
    fn a_file_ignored_while_its_part_is_read_stays_out() {
        for fails in [false, true] {
            let (_dir, root, moment) = project();
            let long_ago = SystemTime::now() - Duration::from_secs(3600);
            put(&root, 1, "one", long_ago);
            let hangs = "echo $$ > .git/hung; while [ ! -e .git/go ]; do sleep 0.05; done; cat";
            git(&root, &["config", "filter.hangs.clean", hangs]).unwrap();
            git(&root, &["config", "filter.fails.clean", "exit 1"]).unwrap();
            git(&root, &["config", "filter.fails.required", "true"]).unwrap();
            fs::create_dir_all(root.join(".git/info")).unwrap();
            let failing = if fails { "zz.txt filter=fails\n" } else { "" };
            let attributes = format!("a.txt filter=hangs\n{failing}");
            fs::write(root.join(".git/info/attributes"), attributes).unwrap();
            for file in ["a.txt", "z.env", "zz.txt"] {
                fs::write(root.join(file), "ordinary words\n").unwrap();
            }
            let filling = {
                let root = root.clone();
                let limits = Limits {
                    files: 100,
                    ..SMALL
                };
                std::thread::spawn(move || fill(&root, &limits, &room, &mut |_| true))
            };
            let began = Instant::now();
            while !root.join(".git/hung").exists() {
                assert!(began.elapsed() < Duration::from_secs(30), "never hung");
                std::thread::sleep(Duration::from_millis(10));
            }
            // As long as before and of the same date, which git can't tell by either.
            put(&root, 0, "two", moment);
            put(&root, 1, "two", long_ago);
            fs::write(root.join(".gitignore"), "z.env\n").unwrap();
            fs::write(root.join("z.env"), "private words\n").unwrap();
            fs::write(root.join(".git/go"), "").unwrap();
            assert_eq!(filling.join().unwrap(), Ended::Done);
            assert!(!is_kept(&root, "private words\n"), "fails: {fails}");
            assert_eq!(stores(&root), 0, "fails: {fails}");
            let has = cached(&root);
            assert_eq!(has.contains(&"a.txt".to_string()), !fails, "{has:?}");
            for out in ["0.txt", "1.txt", "z.env"] {
                assert!(!has.contains(&out.to_string()), "{has:?}");
            }
            fs::write(root.join(".git/info/attributes"), "").unwrap();
            let turn = checkpoint(&root, "Next").unwrap();
            let words = |file: &str| text_at(&root, &turn.commit, Path::new(file));
            assert_eq!(
                (words("0.txt"), words("1.txt")),
                ("two".into(), "two".into())
            );
            assert_eq!(words("a.txt"), "ordinary words\n");
            assert!(!is_kept(&root, "private words\n"), "fails: {fails}");
        }
    }

    /// A part whose words went missing before they were kept isn't: the index has none that names
    /// words git hasn't, and the next pass reads them (codex-review on #406).
    #[cfg(unix)]
    #[test]
    fn a_part_whose_words_went_missing_isnt_kept() {
        // The last leaves the store as empty as one nothing was read into.
        for (names, times) in [("??/*", 1), ("pack/*.idx", 1000), ("*", 1)] {
            let (_dir, root, moment) = project();
            git(&root, &["config", "core.bigFileThreshold", "1k"]).unwrap();
            for n in 0..6 {
                put(&root, n, &format!("one {n}\n").repeat(times), moment);
            }
            loses_words(&root, names);
            let ended = fill(&root, &SMALL, &room, &mut |_| true);
            assert_eq!(ended, Ended::Failed, "{names}");
            assert!(root.join(".git/was").exists());
            // Those git had words of all along.
            assert_eq!(sound(&root), 2, "{names}");
            fs::remove_file(root.join(".git/cut")).unwrap();
            assert_eq!(fill(&root, &SMALL, &room, &mut |_| true), Ended::Done);
            assert_eq!(sound(&root), 8, "{names}");
        }
    }

    /// Nothing refers to what a pass read, so git can clear it away. The next pass reads it again,
    /// though the files haven't changed (codex-review on #406).
    #[cfg(unix)]
    #[test]
    fn words_cleared_away_after_a_pass_are_read_again() {
        let (_dir, root, _) = project();
        let long_ago = SystemTime::now() - Duration::from_secs(3600);
        for n in 0..6 {
            put(&root, n, "one", long_ago);
        }
        // Touched well before the pass, so nothing but their words has them read again.
        std::thread::sleep(CLOCK_SLACK + Duration::from_secs(3));
        assert_eq!(fill(&root, &SMALL, &room, &mut |_| true), Ended::Done);
        assert_eq!(sound(&root), 8);
        git(&root, &["prune", "--expire=now"]).unwrap();
        assert!(!is_kept(&root, "one"), "they're still there");
        assert_eq!(fill(&root, &SMALL, &room, &mut |_| true), Ended::Done);
        assert_eq!(sound(&root), 8);
        let turn = checkpoint(&root, "Next").unwrap();
        assert_eq!(text_at(&root, &turn.commit, Path::new("0.txt")), "one");
    }

    /// A name that's a folder's by the time git comes to it has nothing in the folder read.
    #[test]
    fn a_folder_in_a_files_place_isnt_read_into_the_cache() {
        let (_dir, root, _) = project();
        fs::remove_file(root.join("5.txt")).unwrap();
        fs::create_dir(root.join("5.txt")).unwrap();
        fs::write(root.join("5.txt/keys.env"), "private words\n").unwrap();
        assert!(readable(&root, b"5.txt").is_none());
        for had in [false, true] {
            let mut own = Own::new(&root.join(".git"));
            if had {
                let blob = git(&root, &["hash-object", "-w", "0.txt"]).unwrap();
                let entry = format!("100644,{},5.txt", blob.trim());
                let args = ["update-index", "--add", "--cacheinfo", &entry];
                git_with_index(&root, &own.at, &args).unwrap();
            }
            let _ = add(&root, &mut own, [&b"5.txt"[..]].into_iter());
            let _ = own.settle(&root);
            let has = git_with_index(&root, &own.at, &["ls-files"]).unwrap_or_default();
            assert!(!String::from_utf8_lossy(&has).contains("keys.env"));
            assert!(!is_kept(&root, "private words\n"), "had it: {had}");
        }
    }

    /// Files changed since the last checkpoint are read again, and once: the next checkpoint has
    /// their words without reading them itself (codex-review on #398).
    #[cfg(unix)]
    #[test]
    fn a_file_changed_since_the_last_checkpoint_is_read_for_the_next() {
        let (_dir, root, _) = project();
        let long_ago = SystemTime::now() - Duration::from_secs(3600);
        for n in 0..6 {
            put(&root, n, "one", long_ago);
        }
        checkpoint(&root, "First").unwrap();
        // As long, and by the file's own date no newer than the index.
        for n in 0..6 {
            put(&root, n, "two", long_ago + Duration::from_secs(60));
        }
        let counts = "echo read >> .git/reads; cat";
        git(&root, &["config", "filter.counts.clean", counts]).unwrap();
        fs::create_dir_all(root.join(".git/info")).unwrap();
        let attributes = root.join(".git/info/attributes");
        fs::write(attributes, "[0-9].txt filter=counts\n").unwrap();
        assert_eq!(fill(&root, &SMALL, &room, &mut |_| true), Ended::Done);
        let reads = root.join(".git/reads");
        assert_eq!(fs::read_to_string(&reads).unwrap().lines().count(), 6);
        fs::remove_file(&reads).unwrap();
        let turn = checkpoint(&root, "Next").unwrap();
        assert!(!reads.exists(), "the checkpoint read them again");
        for n in 0..6 {
            let words = text_at(&root, &turn.commit, Path::new(&format!("{n}.txt")));
            assert_eq!(words, "two", "{n}.txt");
        }
    }

    /// A part is never more than its limit, but for one file larger than that, which goes alone,
    /// and is left where there's no room for it.
    #[test]
    fn a_part_of_the_cache_keeps_to_its_bytes() {
        for (free, large) in [(1000, true), (15, false)] {
            let (_dir, root, moment) = project();
            for n in 0..6 {
                put(&root, n, "123456", moment);
            }
            fs::write(root.join("kept.txt"), "x".repeat(20)).unwrap();
            let limits = Limits {
                files: 100,
                bytes: 10,
                first: 0,
                after: 0,
                ..SMALL
            };
            let mut had = 0;
            let ended = fill(&root, &limits, &|_| Some(free), &mut |_| {
                let has = cached(&root).len();
                assert_eq!(has, had + 1, "more than one in a part");
                had = has;
                true
            });
            assert_eq!(ended, Ended::Done);
            let has = cached(&root);
            assert_eq!(has.contains(&"kept.txt".to_string()), large, "{has:?}");
            // And `gone.txt`.
            assert_eq!(has.len(), 7 + usize::from(large), "{has:?}");
        }
    }

    /// A repository's worktrees keep what's read in one place, so one of them is read at a time.
    #[test]
    fn worktrees_of_one_repository_are_filled_one_at_a_time() {
        let (_dir, root, _) = project();
        let beside = tempfile::tempdir().unwrap();
        let linked = beside.path().canonicalize().unwrap().join("linked");
        let args = [
            "worktree",
            "add",
            "-q",
            "--detach",
            linked.to_str().unwrap(),
        ];
        git(&root, &args).unwrap();
        let slot = IndexLock::take(&root.join(".git").join(SHARED).with_extension("fill"));
        assert_eq!(fill(&linked, &SMALL, &room, &mut |_| true), Ended::Another);
        drop(slot);
        assert_eq!(fill(&linked, &SMALL, &room, &mut |_| true), Ended::Done);
        // Its index is its own.
        assert!(!root.join(".git").join(SHARED).exists());
        let dir = path_said(&linked, &["rev-parse", "--absolute-git-dir"]).unwrap();
        assert!(dir.join(SHARED).exists());
    }

    /// A part that fails, as with a file git can't read, loses that part alone.
    #[cfg(unix)]
    #[test]
    fn a_part_that_fails_loses_only_itself() {
        use std::os::unix::fs::PermissionsExt;
        let (_dir, root, moment) = project();
        let closed = root.join("2.txt");
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read(&closed).is_ok() {
            // Root reads everything: nothing fails then.
            return;
        }
        assert_eq!(fill(&root, &SMALL, &room, &mut |_| true), Ended::Done);
        let has = cached(&root);
        assert!(!has.contains(&"2.txt".to_string()), "{has:?}");
        assert!(has.contains(&"5.txt".to_string()), "{has:?}");
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o644)).unwrap();
        put(&root, 2, "one", moment);
        let turn = checkpoint(&root, "Next").unwrap();
        assert_eq!(text_at(&root, &turn.commit, Path::new("2.txt")), "one");
    }
}
