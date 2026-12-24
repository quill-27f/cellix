//! Checkpoints of the working tree, so review can ask what changed in an agent's turn and
//! a turn can be undone. They live in private refs and never touch the branch or the index.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};

use crate::git::{Change, git, git_bytes, parse_name_status, parse_numstat, path_of};
pub use cellix_wire::review::Turn;

const PLACES: &str = "refs/cellix/places/";
/// Where versions before 0.41.2 keep theirs, for all worktrees and folders together. Never
/// written or undone from: only whether there are any is asked.
const OLD: &str = "refs/cellix/turns/";
/// Untracked files bigger than this stay out of checkpoints. Hashing a project's data dumps on
/// every prompt made the prompt hook outlast the time an agent gives it, and each checkpoint
/// copied them into `.git`.
pub const LARGEST_UNTRACKED: u64 = 10 * 1024 * 1024;
/// A lock on the checkpoint index older than this was left by a git that was stopped.
const STALE_LOCK: Duration = Duration::from_secs(10 * 60);
/// How long a checkpoint waits for another one to finish with the shared index.
const LOCK_WAIT: Duration = Duration::from_millis(1500);
/// How many numbers a checkpoint tries, when others take them first.
const TRIES: u64 = 16;

/// Runs git with a private index, so a snapshot can't disturb what's staged, giving it `input`.
fn git_with_index_fed(root: &Path, index: &Path, args: &[&str], input: &[u8]) -> Option<String> {
    let mut child = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_INDEX_FILE", index)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    let fed = stdin.write_all(input).is_ok();
    drop(stdin);
    let output = child.wait_with_output().ok()?;
    (fed && output.status.success())
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn git_with_index(root: &Path, index: &Path, args: &[&str]) -> Option<String> {
    git_with_index_fed(root, index, args, &[])
}

/// The tree object for the working directory as it stands, ignored files and untracked files
/// over `LARGEST_UNTRACKED` aside.
pub(crate) fn snapshot_tree(root: &Path) -> Option<String> {
    let dir = PathBuf::from(git(root, &["rev-parse", "--absolute-git-dir"])?.trim());
    // Kept from one checkpoint to the next, so git knows each file's size and time and hashes
    // only what changed. Rebuilt from scratch, every file was read again on every prompt.
    let index = dir.join("cellix-index");
    let lock = dir.join("cellix-index.lock");
    if let Some(tree) = snapshot_with(root, &dir, &index) {
        return Some(tree);
    }
    // Another checkpoint has it, as when two agents prompt at once, or had it a moment ago
    // and has let go since: this one waits a little for the lock to go, and tries again.
    let deadline = SystemTime::now() + LOCK_WAIT;
    while lock.exists() && SystemTime::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    if let Some(tree) = snapshot_with(root, &dir, &index) {
        return Some(tree);
    }
    // Still not: it works from an index of its own, which nothing else can hold, so a
    // checkpoint is only ever lost to git itself. Named for the process and thread, since
    // checkpoints can run side by side in one.
    let own = dir.join(format!(
        "cellix-index-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = fs::copy(&index, &own);
    // A copy taken while the other was writing can't be read; then this one starts afresh.
    let tree = snapshot_with(root, &dir, &own).or_else(|| {
        let _ = fs::remove_file(&own);
        snapshot_with(root, &dir, &own)
    });
    // With nobody writing the shared one, this one's takes its place in one step. If the
    // shared one couldn't be read, that mends it; either way the next checkpoint has every
    // file's size and time to go by. While another holds it, the shared one is left alone.
    if tree.is_some() && !lock.exists() {
        let _ = fs::rename(&own, &index);
    }
    let _ = fs::remove_file(&own);
    tree
}

fn snapshot_with(root: &Path, dir: &Path, index: &Path) -> Option<String> {
    let lock = dir.join("cellix-index.lock");
    if fs::metadata(&lock)
        .and_then(|m| m.modified())
        .is_ok_and(|at| SystemTime::now().duration_since(at).unwrap_or_default() > STALE_LOCK)
    {
        let _ = fs::remove_file(&lock);
    }
    if !index.exists() {
        // The repository's own index already knows the tracked files, so the first checkpoint
        // hashes only what has changed since they were staged.
        let seeded = fs::copy(dir.join("index"), index).is_ok();
        if !seeded && git(root, &["rev-parse", "--verify", "-q", "HEAD"]).is_some() {
            git_with_index(root, index, &["read-tree", "HEAD"])?;
        }
    }
    // What's already in it, tracked or added by an earlier checkpoint, as it stands now.
    // Git refuses to when it's nothing yet, as in a new repository or a folder of new files.
    if !git_with_index(root, index, &["ls-files", "-z", "."])?.is_empty() {
        git_with_index(root, index, &["add", "-u", "."])?;
    }
    let untracked = git_with_index_fed(
        root,
        index,
        &["ls-files", "-z", "-o", "--exclude-standard", "."],
        &[],
    )?;
    let small: Vec<&str> = untracked
        .split('\0')
        .filter(|path| !path.is_empty())
        .filter(|path| {
            fs::symlink_metadata(root.join(path)).is_ok_and(|m| m.len() <= LARGEST_UNTRACKED)
        })
        .collect();
    if !small.is_empty() {
        let mut paths = small.join("\0").into_bytes();
        paths.push(0);
        let args = ["add", "--pathspec-from-file=-", "--pathspec-file-nul"];
        git_with_index_fed(root, index, &args, &paths)?;
    }
    git_with_index(root, index, &["write-tree"])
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

/// Records the tree. Nothing is added when it hasn't changed since the last checkpoint here.
pub fn checkpoint(root: &Path, label: &str) -> Option<Turn> {
    let tree = snapshot_tree(root)?;
    let refs = Here::new(root).and_then(|here| here.refs);
    let last = (refs.as_deref()).and_then(|refs| turns_in(root, refs).pop());
    if let Some(turn) = &last {
        let spec = format!("{}^{{tree}}", turn.commit);
        if git(root, &["rev-parse", &spec]).is_some_and(|t| t.trim() == tree) {
            return Some(turn.clone());
        }
    }
    let refs = refs.unwrap_or_else(|| format!("{PLACES}{NOWHERE}/"));
    let latest = last.or_else(|| turns_in(root, &refs).pop());
    let identity = [
        "-c",
        "user.name=Cellix",
        "-c",
        "user.email=cellix@localhost",
    ];
    let mut args = identity.to_vec();
    args.extend(["commit-tree", &tree, "-m", label]);
    let commit = git(root, &args)?.trim().to_string();
    let number = claim(root, &refs, &commit, latest.map_or(1, |t| t.number + 1))?;
    Some(Turn {
        commit,
        number,
        label: label.to_string(),
    })
}

/// Gives `commit` the first checkpoint number from `first` that no other in `refs` has. A ref is
/// made only where none is yet, so two checkpoints taken at once, as two agents prompting
/// together, each get a number, and neither replaces the other.
fn claim(root: &Path, refs: &str, commit: &str, first: u64) -> Option<u64> {
    (first..first + TRIES).find(|number| {
        let name = format!("{refs}{number:010}");
        git(root, &["update-ref", &name, commit, ""]).is_some()
    })
}

/// Files that differ between a checkpoint and the tree now.
pub fn changed_since(root: &Path, commit: &str) -> Vec<Change> {
    let Some(tree) = snapshot_tree(root) else {
        return Vec::new();
    };
    let args = ["diff-tree", "-r", "--name-status", "-z", commit, &tree];
    git(root, &args).map_or_else(Vec::new, |output| parse_name_status(&output))
}

/// Files that differ between two checkpoints, as one turn changed them.
pub fn changed_between(root: &Path, from: &str, to: &str) -> Vec<Change> {
    let args = ["diff-tree", "-r", "--name-status", "-z", from, to];
    git(root, &args).map_or_else(Vec::new, |output| parse_name_status(&output))
}

/// Lines added and removed by file between two checkpoints.
pub fn numstat_between(root: &Path, from: &str, to: &str) -> HashMap<PathBuf, (usize, usize)> {
    let text = git(root, &["diff", "--numstat", from, to]).unwrap_or_default();
    parse_numstat(&text)
}

/// A file as it was at a commit, or empty if it didn't exist.
pub fn text_at(root: &Path, commit: &str, path: &Path) -> String {
    let spec = format!("{commit}:./{}", path.display());
    git(root, &["show", &spec]).unwrap_or_default()
}

/// Puts the tree back as it was at a checkpoint, after checkpointing it as it is now, so
/// the undo can itself be undone. Returns how many files changed.
pub fn restore(root: &Path, commit: &str) -> Result<usize, String> {
    taken_here(root, &[commit])?;
    checkpoint(root, "Before undoing a turn").ok_or("Could not save the current state")?;
    let changes = changed_since(root, commit);
    for change in &changes {
        let target = root.join(&change.path);
        let spec = format!("{commit}:./{}", change.path.display());
        let shown = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["show", &spec])
            .output()
            .map_err(|e| e.to_string())?;
        if shown.status.success() {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            fs::write(&target, shown.stdout).map_err(|e| e.to_string())?;
        } else {
            fs::remove_file(&target).map_err(|e| e.to_string())?;
        }
    }
    Ok(changes.len())
}

/// What undoing one turn did: how many files it put back, and those it left as they are,
/// because what came after changed the same lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TurnUndone {
    pub files: usize,
    pub left: Vec<PathBuf>,
}

/// A file's bytes at a commit, or None where it didn't exist.
fn bytes_at(root: &Path, commit: &str, path: &Path) -> Result<Option<Vec<u8>>, String> {
    let spec = format!("{commit}:./{}", path.display());
    let shown = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["show", &spec])
        .output()
        .map_err(|e| e.to_string())?;
    Ok(shown.status.success().then_some(shown.stdout))
}

/// `ours` with what `base` to `theirs` did put on it, as git's three-way file merge does, or
/// None where the two change the same lines.
fn merged(ours: &[u8], base: &[u8], theirs: &[u8]) -> Option<Vec<u8>> {
    let dir = scratch()?;
    let files = [("ours", ours), ("base", base), ("theirs", theirs)];
    for (name, bytes) in files {
        fs::write(dir.path().join(name), bytes).ok()?;
    }
    let output = Command::new("git")
        .current_dir(dir.path())
        .args(["merge-file", "-p", "--quiet", "ours", "base", "theirs"])
        .output()
        .ok()?;
    // The exit code is how many conflicts there were.
    output.status.success().then_some(output.stdout)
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
    let now =
        checkpoint(root, "Before undoing a turn").ok_or("Could not save the current state")?;
    let after = after.unwrap_or(&now.commit);
    let mut undone = TurnUndone::default();
    for change in changed_between(root, before, after) {
        let target = root.join(&change.path);
        let was = bytes_at(root, before, &change.path)?;
        let then = bytes_at(root, after, &change.path)?;
        let here = fs::read(&target).ok();
        let wanted = if here == then {
            // Nothing touched it since the turn: as it was before.
            Some(was)
        } else {
            // Changed since: the turn's change taken out of what's there, where the two
            // don't overlap. A file made or removed on either side can't be merged.
            match (&here, &then, &was) {
                (Some(here), Some(then), Some(was)) => merged(here, then, was).map(Some),
                _ => None,
            }
        };
        match wanted {
            Some(Some(bytes)) => {
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                fs::write(&target, bytes).map_err(|e| e.to_string())?;
                undone.files += 1;
            }
            Some(None) => {
                if target.exists() {
                    fs::remove_file(&target).map_err(|e| e.to_string())?;
                }
                undone.files += 1;
            }
            None => undone.left.push(change.path.clone()),
        }
    }
    Ok(undone)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::repo;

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
            ("", ""),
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
        assert_eq!(put.as_deref(), Some(&b"a\nb\n"[..]));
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
        assert_eq!(undone.left, [PathBuf::from("c.txt")]);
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
        fs::write(git_dir.join("cellix-index.lock"), "").unwrap();
        write(root, "kept.txt", "third\n");
        let third = checkpoint(root, "agent three");
        assert!(third.is_some(), "taken from a copy of its own");
        assert!(git_dir.join("cellix-index").exists());
        fs::remove_file(git_dir.join("cellix-index.lock")).unwrap();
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
        assert!(
            git_dir.join("cellix-index").exists(),
            "the shared index is kept"
        );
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
            fs::write(root.join("notes.txt"), "there before\n").unwrap();
            fs::write(root.join("sub/deep.txt"), "there too\n").unwrap();
            let turn = checkpoint(root, "First").unwrap();
            fs::write(root.join("made.txt"), "by the turn\n").unwrap();
            fs::write(root.join("sub/deep.txt"), "changed\n").unwrap();
            if whole {
                restore(root, &turn.commit).unwrap();
            } else {
                undo_turn(root, &turn.commit, None).unwrap();
            }
            let read = |name: &str| fs::read_to_string(root.join(name)).ok();
            assert_eq!(read("notes.txt").as_deref(), Some("there before\n"));
            assert_eq!(read("sub/deep.txt").as_deref(), Some("there too\n"));
            assert_eq!(read("made.txt"), None);
            assert!(git(root, &["rev-parse", "--verify", "-q", "HEAD"]).is_none());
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
        assert!(Path::new(git_dir.trim()).join("cellix-index").exists());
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
