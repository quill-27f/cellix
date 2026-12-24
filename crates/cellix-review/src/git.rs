use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub use cellix_wire::review::Change;

/// Each git `git` started that still runs, by its process group, which is its own: what a
/// server ends as it stops. Desktop's `Served` test found a `git log --follow` from a file's
/// timeline running 30 s after its server said it had stopped (claude-2, 0.39).
static RUNNING: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());
/// Set once the helpers were ended: the process is going, and starts no more.
static ENDED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// For a test only: run as soon as a git has been reaped, before anything else is done with
/// it, so a test can end the helpers in that moment rather than hope to meet it (#187).
#[doc(hidden)]
pub static AFTER_REAP: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

fn after_reap() {
    if let Some(hook) = AFTER_REAP.get() {
        hook();
    }
}

fn running() -> std::sync::MutexGuard<'static, Vec<u32>> {
    RUNNING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Ends every git this process started that still runs, with whatever each started in turn,
/// and starts none after: for a server as it stops, which nothing it ran may outlive. What
/// waited on one gets nothing, as from a git that failed. Windows isn't covered yet: its
/// children aren't in a group to end.
pub fn end_helpers() {
    ENDED.store(true, std::sync::atomic::Ordering::SeqCst);
    for group in running().drain(..) {
        end_group(group);
    }
}

fn end_group(group: u32) {
    #[cfg(unix)]
    if let Ok(group) = i32::try_from(group) {
        // SAFETY: killpg only sends a signal, to a group this process made and hasn't reaped.
        unsafe {
            libc::killpg(group, libc::SIGKILL);
        }
    }
    #[cfg(not(unix))]
    let _ = group;
}

pub(crate) fn git(root: &Path, args: &[&str]) -> Option<String> {
    git_within(root, args, None)
}

/// `git`, ended with what it started after `most`, if given, as from a git that failed.
pub(crate) fn git_within(
    root: &Path,
    args: &[&str],
    most: Option<std::time::Duration>,
) -> Option<String> {
    printed(root, args, most).map(|out| String::from_utf8_lossy(&out).into_owned())
}

/// `git`, with what it printed to the byte, as a path must be.
pub(crate) fn git_bytes(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    printed(root, args, None)
}

/// A path as git prints it. None where this system can't have a path of those bytes.
pub(crate) fn path_of(bytes: &[u8]) -> Option<PathBuf> {
    #[cfg(unix)]
    let path = Some(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(bytes));
    #[cfg(not(unix))]
    let path = std::str::from_utf8(bytes).ok();
    path.map(PathBuf::from)
}

fn printed(root: &Path, args: &[&str], most: Option<std::time::Duration>) -> Option<Vec<u8>> {
    use std::io::Read;
    if ENDED.load(std::sync::atomic::Ordering::SeqCst) {
        return None;
    }
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(root)
        .args(args)
        // This runs all the time, beside whatever else is using the repository. Left to
        // itself, `git status` takes the index lock, and a commit at that moment is refused.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // Its own group, so ending it ends what it started too.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = {
        // Registered as it starts, so one started as the helpers end is ended with them.
        let mut running = running();
        if ENDED.load(std::sync::atomic::Ordering::SeqCst) {
            return None;
        }
        let child = command.spawn().ok()?;
        running.push(child.id());
        child
    };
    let group = child.id();
    let stdout = child.stdout.take();
    let read = move || {
        let mut out = Vec::new();
        if let Some(mut stdout) = stdout {
            let _ = stdout.read_to_end(&mut out);
        }
        out
    };
    let (out, status) = match most {
        None => {
            let out = read();
            (Some(out), reap(&mut child, group, None))
        }
        Some(most) => {
            let reading = std::thread::spawn(read);
            let status = reap(&mut child, group, Some(most));
            (reading.join().ok(), status)
        }
    };
    let out = out?;
    status
        .filter(std::process::ExitStatus::success)
        .map(|_| out)
}

/// Waits for the git `child`, whose group is `group`, to end, for at most `most` if given:
/// then it and what it started are ended, and it gives no status. It's reaped only under the
/// lock `end_helpers` signals under, and leaves the list in the same hold: until it's reaped
/// its number, and its group's, can't be another's, and once it is, nothing signals them. It
/// was reaped first and taken off after, and helpers ended between signalled a number that
/// might have been another program's by then (#187; as `hold/host.rs` keeps its program).
fn reap(
    child: &mut std::process::Child,
    group: u32,
    most: Option<std::time::Duration>,
) -> Option<std::process::ExitStatus> {
    let deadline = most.map(|most| std::time::Instant::now() + most);
    let mut told = true;
    let mut late = false;
    loop {
        if told && !late {
            // Told it has ended, or when to look again, without reaping it.
            match ended_unreaped(child.id(), deadline) {
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => told = false,
                Ok(()) => {}
            }
        }
        {
            let mut running = running();
            match child.try_wait() {
                Ok(None) => {}
                ended => {
                    after_reap();
                    running.retain(|running| *running != group);
                    return ended.ok().flatten().filter(|_| !late);
                }
            }
            if !late && deadline.is_some_and(|deadline| std::time::Instant::now() >= deadline) {
                // Too long: it and what it started end, unread; it's reaped as it goes.
                end_group(group);
                let _ = child.kill();
                late = true;
                continue;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// Waits for this process's own child `pid` to end, leaving it to be reaped; until
/// `deadline`, if given, when it says nothing has ended yet only by returning. Where that
/// can't be waited for without reaping, it returns at once, and is asked again in a moment.
#[cfg(unix)]
fn ended_unreaped(pid: u32, deadline: Option<std::time::Instant>) -> std::io::Result<()> {
    if deadline.is_some() {
        // A wait that can't be cut short: the caller looks every few milliseconds instead.
        return Ok(());
    }
    // SAFETY: a zeroed siginfo_t is valid for waitid to fill.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    // SAFETY: waits on this process's own child, leaving it to be reaped.
    let waited = unsafe {
        libc::waitid(
            libc::P_PID,
            pid as libc::id_t,
            &mut info,
            libc::WEXITED | libc::WNOWAIT,
        )
    };
    if waited == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(not(unix))]
fn ended_unreaped(_pid: u32, _deadline: Option<std::time::Instant>) -> std::io::Result<()> {
    Ok(())
}

/// Paths relative to `root`. Empty outside a repository.
pub fn changed_files(root: &Path) -> Vec<Change> {
    let Some(output) = git(
        root,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            ".",
        ],
    ) else {
        return Vec::new();
    };
    let mut changes = Vec::new();
    let mut fields = output.split('\0');
    while let Some(entry) = fields.next() {
        if entry.len() < 4 {
            continue;
        }
        let code = &entry[..2];
        // A rename's second field is the old path, which isn't needed here.
        if code.starts_with('R') || code.starts_with('C') {
            fields.next();
        }
        let status = match code {
            "??" => '?',
            c if c.contains('D') => 'D',
            c if c.starts_with('A') => 'A',
            _ => 'M',
        };
        changes.push(Change {
            path: PathBuf::from(&entry[3..]),
            status,
        });
    }
    changes
}

/// A file git knows something about: what's staged, and what isn't.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    /// X and Y of `git status`, with `?` for a file git doesn't track.
    pub index: char,
    pub worktree: char,
}

impl Entry {
    pub fn is_untracked(&self) -> bool {
        self.index == '?'
    }

    /// Both sides changed it and git couldn't merge them: `UU`, `AA`, `DD` and the rest.
    pub fn is_conflicted(&self) -> bool {
        matches!(
            (self.index, self.worktree),
            ('U', _) | (_, 'U') | ('A', 'A') | ('D', 'D')
        )
    }

    pub fn is_staged(&self) -> bool {
        !self.is_conflicted() && !matches!(self.index, ' ' | '?')
    }

    pub fn is_unstaged(&self) -> bool {
        !self.is_conflicted() && (self.is_untracked() || self.worktree != ' ')
    }

    /// The letter it shows in one list or the other, as VS Code writes them.
    pub fn letter(&self, staged: bool) -> char {
        if self.is_conflicted() {
            return 'C';
        }
        match (self.is_untracked(), staged) {
            (true, _) => 'U',
            (false, true) => self.index,
            (false, false) => self.worktree,
        }
    }
}

/// Every changed file, with both sides of its status.
pub fn status_entries(root: &Path) -> Vec<Entry> {
    let Some(output) = git(
        root,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            ".",
        ],
    ) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    let mut fields = output.split('\0');
    while let Some(entry) = fields.next() {
        let mut chars = entry.chars();
        let (Some(index), Some(worktree)) = (chars.next(), chars.next()) else {
            continue;
        };
        if entry.len() < 4 {
            continue;
        }
        if matches!(index, 'R' | 'C') {
            fields.next();
        }
        entries.push(Entry {
            path: PathBuf::from(&entry[3..]),
            index,
            worktree,
        });
    }
    entries
}

fn run_git(root: &Path, args: &[&str], paths: &[PathBuf]) -> Result<(), String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .args(paths)
        // Nothing here can answer a prompt, so one mustn't hang waiting.
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&output.stderr);
    let first = said.lines().find(|line| !line.trim().is_empty());
    Err(first.unwrap_or("git refused").trim().to_string())
}

/// Stages whole files.
pub fn stage(root: &Path, paths: &[PathBuf]) -> Result<(), String> {
    run_git(root, &["add", "-A", "--"], paths)
}

/// Takes files back out of what's staged, leaving their changes alone.
pub fn unstage(root: &Path, paths: &[PathBuf]) -> Result<(), String> {
    if git(root, &["rev-parse", "--verify", "-q", "HEAD"]).is_some() {
        run_git(root, &["reset", "-q", "HEAD", "--"], paths)
    } else {
        // Before the first commit there's nothing to go back to.
        run_git(root, &["rm", "-q", "--cached", "--"], paths)
    }
}

/// Throws a file's changes away. A file git never knew about simply goes.
pub fn discard(root: &Path, path: &Path, untracked: bool) -> Result<(), String> {
    if untracked {
        return std::fs::remove_file(root.join(path)).map_err(|e| e.to_string());
    }
    run_git(root, &["checkout", "--"], &[path.to_path_buf()])
}

/// Commits to push and to pull, or None with no upstream.
pub fn ahead_behind(root: &Path) -> Option<(usize, usize)> {
    let counts = git(
        root,
        &["rev-list", "--left-right", "--count", "HEAD...@{upstream}"],
    )?;
    let mut numbers = counts.split_whitespace().map(str::parse::<usize>);
    Some((numbers.next()?.ok()?, numbers.next()?.ok()?))
}

pub fn has_remote(root: &Path) -> bool {
    git(root, &["remote"]).is_some_and(|names| !names.trim().is_empty())
}

pub fn push(root: &Path) -> Result<(), String> {
    run_git(root, &["push", "-q"], &[])
}

pub fn pull(root: &Path) -> Result<(), String> {
    run_git(root, &["pull", "-q", "--ff-only"], &[])
}

/// Pushes a branch that has no upstream yet, and tracks it.
pub fn publish(root: &Path, branch: &str) -> Result<(), String> {
    run_git(root, &["push", "-q", "-u", "origin", branch], &[])
}

/// The checked-out branch, or None outside a repository or on a detached HEAD.
pub fn current_branch(root: &Path) -> Option<String> {
    let name = git(root, &["symbolic-ref", "--short", "-q", "HEAD"])?;
    Some(name.trim().to_string())
}

/// A local branch, and when it last moved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    pub name: String,
    pub when: String,
}

/// Local branches, most recently moved first, each with how long ago as the graph and the
/// commits beside them say it ("4 min"), where git's own words were "4 minutes ago".
pub fn branches(root: &Path) -> Vec<Branch> {
    let format = "--format=%(refname:short)%09%(committerdate:unix)";
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let args = [
        "for-each-ref",
        "--sort=-committerdate",
        format,
        "refs/heads",
    ];
    let Some(output) = git(root, &args) else {
        return Vec::new();
    };
    output
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(name, when)| Branch {
            name: name.to_string(),
            when: crate::log::age(when.trim().parse().unwrap_or(now), now),
        })
        .collect()
}

fn switch(root: &Path, args: &[&str]) -> Result<(), String> {
    let done = Command::new("git")
        .current_dir(root)
        .arg("switch")
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if done.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&done.stderr);
    let first = said.lines().find(|l| !l.trim().is_empty());
    Err(first.unwrap_or("git refused").trim().to_string())
}

/// Moves to a branch. Git refuses when that would lose changes, and says why.
pub fn switch_branch(root: &Path, name: &str) -> Result<(), String> {
    switch(root, &[name])
}

/// Starts a branch here and moves to it.
pub fn create_branch(root: &Path, name: &str) -> Result<(), String> {
    switch(root, &["-c", name])
}

/// Parses `--name-status -z` output.
pub(crate) fn parse_name_status(output: &str) -> Vec<Change> {
    let mut changes = Vec::new();
    let mut fields = output.split('\0');
    while let (Some(status), Some(path)) = (fields.next(), fields.next()) {
        let Some(letter) = status.chars().next() else {
            break;
        };
        changes.push(Change {
            path: PathBuf::from(path),
            status: letter,
        });
    }
    changes
}

/// The file as staged, or empty if it isn't in the index.
pub fn index_text(root: &Path, path: &Path) -> String {
    let spec = format!(":./{}", path.display());
    git(root, &["show", &spec]).unwrap_or_default()
}

/// Lines added and removed in each file since a commit, or HEAD for None.
pub fn numstat(root: &Path, base: Option<&str>) -> HashMap<PathBuf, (usize, usize)> {
    let text = git(root, &["diff", "--numstat", base.unwrap_or("HEAD")]).unwrap_or_default();
    parse_numstat(&text)
}

/// `git diff --numstat` output, by file.
pub(crate) fn parse_numstat(text: &str) -> HashMap<PathBuf, (usize, usize)> {
    let mut stats = HashMap::new();
    for line in text.lines() {
        let mut parts = line.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if let (Ok(added), Ok(removed)) = (added.parse(), removed.parse()) {
            stats.insert(PathBuf::from(path), (added, removed));
        }
    }
    stats
}

/// A checkout of this repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    pub branch: String,
    pub changes: usize,
}

/// Paths reported by Git, with the primary checkout first. This query is
/// used in an ownership check, so a repository-local executable or inherited
/// GIT_DIR must not substitute a different worktree family.
#[cfg(unix)]
pub fn registered_checkouts(root: &Path) -> Option<Vec<PathBuf>> {
    use std::io::Read;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::var_os("PATH")?;
    let program = std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .find_map(|dir| {
            let path = std::fs::canonicalize(dir.join("git")).ok()?;
            let file = std::fs::metadata(&path).ok()?;
            (file.is_file()
                && file.permissions().mode() & 0o111 != 0
                && !path
                    .ancestors()
                    .any(|dir| std::fs::symlink_metadata(dir.join(".git")).is_ok()))
            .then_some(path)
        })?;
    let mut command = Command::new(program);
    for (key, _) in std::env::vars_os() {
        if key.as_bytes().starts_with(b"GIT_") {
            command.env_remove(key);
        }
    }
    let mut child = command
        .arg("-C")
        .arg(root)
        .args(["worktree", "list", "--porcelain", "-z"])
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    const MAX: u64 = 512 * 1024;
    let mut output = Vec::new();
    let read = child.stdout.take()?.take(MAX + 1).read_to_end(&mut output);
    if read.is_err() || output.len() as u64 > MAX {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    if !child.wait().ok()?.success() {
        return None;
    }
    let paths: Vec<_> = output
        .split(|b| *b == 0)
        .filter_map(|field| {
            field
                .strip_prefix(b"worktree ")
                .map(|p| PathBuf::from(std::ffi::OsStr::from_bytes(p)))
        })
        .collect();
    (!paths.is_empty()).then_some(paths)
}

/// Every worktree, each with how many files differ from its HEAD.
pub fn worktrees(root: &Path) -> Vec<Worktree> {
    let Some(output) = git(root, &["worktree", "list", "--porcelain"]) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for block in output.split("\n\n") {
        let field = |name: &str| block.lines().find_map(|l| l.strip_prefix(name));
        let Some(path) = field("worktree ") else {
            continue;
        };
        let path = PathBuf::from(path);
        let branch = field("branch refs/heads/")
            .unwrap_or("detached")
            .to_string();
        let changes = changed_files(&path).len();
        found.push(Worktree {
            path,
            branch,
            changes,
        });
    }
    found
}

/// The repository's own checkout: the folder its common git directory is in. From a linked
/// worktree, that's the main one's, and None outside a repository.
pub fn main_checkout(root: &Path) -> Option<PathBuf> {
    let args = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
    let common = PathBuf::from(git(root, &args)?.trim());
    common.parent().map(Path::to_path_buf)
}

/// Whether `name` can be a branch's.
pub fn valid_branch(root: &Path, name: &str) -> bool {
    !name.is_empty() && git(root, &["check-ref-format", "--branch", name]).is_some()
}

/// Checks out `branch` in a new worktree at `path`: the branch where it's there, or a new one
/// from HEAD. The branch is never moved.
pub fn add_worktree(root: &Path, branch: &str, path: &Path) -> Result<(), String> {
    let reference = format!("refs/heads/{branch}");
    let there = git(root, &["rev-parse", "--verify", "-q", &reference]).is_some();
    let target = path.to_string_lossy();
    if there {
        run_git(root, &["worktree", "add", &target, branch], &[])
    } else {
        run_git(
            root,
            &["worktree", "add", "-b", branch, &target, "HEAD"],
            &[],
        )
    }
}

/// Takes away the worktree at `path`, leaving its branch. Git refuses one with changes not
/// committed unless `force`.
pub fn remove_worktree(root: &Path, path: &Path, force: bool) -> Result<(), String> {
    let target = path.to_string_lossy();
    let mut args = vec!["worktree", "remove"];
    if force {
        args.push("--force");
    }
    args.push(&target);
    run_git(root, &args, &[])
}

/// What's staged, by a name for what git's index holds: the same name while nothing staged
/// changes, so what Review showed can be told from what's staged now. None where git can't
/// say, as with conflicts not yet resolved.
pub fn staged_tree(root: &Path) -> Option<String> {
    staged_tree_or_why(root).ok()
}

/// What's staged, as `staged_tree`, or why git can't commit it, in words to say: "Can't
/// commit while cart.rs has conflicts: resolve them first" (#196). Read from `git ls-files
/// --stage`, which only reads: `git write-tree` takes the index's lock, so a status run beside
/// it, as Cellix's own reads are, made it fail and read as a change.
pub fn staged_tree_or_why(root: &Path) -> Result<String, String> {
    use std::hash::{Hash, Hasher};
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-files", "--stage", "-z"])
        .output()
        .map_err(|e| format!("Can't commit: {e}"))?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        let first = error
            .lines()
            .next()
            .unwrap_or("git can't say what's staged");
        return Err(format!("Can't commit: {first}"));
    }
    let listing = String::from_utf8_lossy(&output.stdout);
    // "<mode> <object> <stage>\t<path>": a conflicted file is there once for each side git
    // holds of it, at a stage other than 0.
    let mut unmerged: Vec<&str> = Vec::new();
    for entry in listing.split('\0') {
        let Some((info, path)) = entry.split_once('\t') else {
            continue;
        };
        if info.split(' ').nth(2).is_some_and(|stage| stage != "0") && !unmerged.contains(&path) {
            unmerged.push(path);
        }
    }
    match unmerged.as_slice() {
        [] => {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            output.stdout.hash(&mut hasher);
            Ok(format!("{:016x}", hasher.finish()))
        }
        [one] => Err(format!(
            "Can't commit while {one} has conflicts: resolve them first"
        )),
        [first, ..] => Err(format!(
            "Can't commit while {first} and {} more have conflicts: resolve them first",
            unmerged.len() - 1
        )),
    }
}

/// Each file's content as git would stage it now, by its object name; None where it's gone
/// (#196).
pub fn contents(root: &Path, paths: &[PathBuf]) -> Vec<Option<String>> {
    paths
        .iter()
        .map(|path| {
            if std::fs::symlink_metadata(root.join(path)).is_err() {
                return None;
            }
            let path = path.to_string_lossy();
            git(root, &["hash-object", "--", &path]).map(|out| out.trim().to_string())
        })
        .collect()
}

/// Each file's content as staged, by its object name; None where it isn't in the index
/// (#196).
pub fn staged_contents(root: &Path, paths: &[PathBuf]) -> Vec<Option<String>> {
    paths
        .iter()
        .map(|path| {
            let path = path.to_string_lossy();
            let out = git(root, &["ls-files", "-s", "--", &path])?;
            // "100644 <object> 0\tpath"
            out.split_whitespace().nth(1).map(str::to_string)
        })
        .collect()
}

/// How many files are staged.
pub fn staged_count(root: &Path) -> usize {
    git(root, &["diff", "--cached", "--name-only"]).map_or(0, |o| o.lines().count())
}

/// Stages one change by applying a patch to the index, leaving the rest of the file alone.
pub fn stage_patch(root: &Path, path: &Path, patch: &str) -> Result<(), String> {
    unfiltered(root, path)?;
    let file = path.to_string_lossy();
    if !root.join(path).exists() || index_text(root, path).is_empty() {
        // A new file has to be known to the index before a patch can apply to it.
        let _ = git(root, &["add", "--intent-to-add", "--", &file]);
    }
    let mut child = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["apply", "--cached", "--whitespace=nowarn", "--recount", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(patch.as_bytes())
            .map_err(|e| e.to_string())?;
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

/// What git printed for `args`, to the byte, with its exit code. None where it said anything on
/// the side: a warning can mean an attribute or a setting it passed over.
fn quietly(root: &Path, args: &[&str], path: Option<&Path>) -> Option<(i32, Vec<u8>)> {
    let mut command = Command::new("git");
    command.arg("-C").arg(root).args(args);
    if let Some(path) = path {
        command.arg("--").arg(path);
    }
    let output = command.stdin(Stdio::null()).output().ok()?;
    let code = output.status.code()?;
    output.stderr.is_empty().then_some((code, output.stdout))
}

/// `git check-attr -z`'s answer, "<path>\0<attribute>\0<value>\0" for each, as attributes and
/// their values. None where any of it is about another path than the one asked for.
fn attributes_said<'a>(said: &'a [u8], path: &Path) -> Option<Vec<(&'a [u8], &'a [u8])>> {
    if said.is_empty() {
        return Some(Vec::new());
    }
    let fields: Vec<&[u8]> = said.strip_suffix(b"\0")?.split(|b| *b == 0).collect();
    let (fields, []) = fields.as_chunks::<3>() else {
        return None;
    };
    (fields.iter())
        .map(|[of, name, value]| {
            (*of == path.as_os_str().as_encoded_bytes()).then_some((*name, *value))
        })
        .collect()
}

/// The filter, `ident` and encoding git's attributes name for a file, by those on disk or those
/// staged. None where git can't say, or says it in words that could mean two things.
fn attributes(root: &Path, path: &Path, staged: bool) -> Option<[Option<String>; 3]> {
    let asked = |what: &[&str]| {
        let mut args = vec!["check-attr", "-z"];
        args.extend(staged.then_some("--cached"));
        args.extend(what);
        let (code, said) = quietly(root, &args, Some(path))?;
        (code == 0).then_some(said)
    };
    let said = asked(&["filter", "ident", "working-tree-encoding"])?;
    let [
        (b"filter", filter),
        (b"ident", ident),
        (b"working-tree-encoding", encoding),
    ] = attributes_said(&said, path)?[..]
    else {
        return None;
    };
    let text = |value: &[u8]| String::from_utf8(value.to_vec()).ok();
    // Git prints a filter by the name of "unset" as it prints that there's none: with a command
    // under that name it can't be told which it is.
    let filter = match text(filter)? {
        word if matches!(&*word, "unset" | "unspecified") => {
            if filter_is_set_up(root, &word)? {
                return None;
            }
            None
        }
        name => Some(name),
    };
    let ident = Some(text(ident)?).filter(|word| !matches!(&**word, "unset" | "unspecified"));
    let encoding = match text(encoding)? {
        // Named that, it's among all the file has; with none named, it isn't.
        word if word == "unspecified" => {
            let all = asked(&["-a"])?;
            let named = |(name, _): &(&[u8], &[u8])| *name == b"working-tree-encoding";
            if attributes_said(&all, path)?.iter().any(named) {
                return None;
            }
            None
        }
        // Turned off, or an encoding by that name, which git fails on.
        word if matches!(&*word, "unset" | "set") => return None,
        // Git takes an empty one as none.
        word => Some(word).filter(|word| !word.is_empty()),
    };
    Some([filter, ident, encoding])
}

/// Whether git's settings have a command that filter `name` runs as a file is staged. None where
/// git can't say.
fn filter_is_set_up(root: &Path, name: &str) -> Option<bool> {
    for kind in ["clean", "process"] {
        let key = format!("filter.{name}.{kind}");
        match quietly(root, &["config", "--get", &key], None)? {
            // Git takes an empty one as none.
            (0, command) if !command.trim_ascii().is_empty() => return Some(true),
            // 1 is git's "not set".
            (0 | 1, _) => {}
            _ => return None,
        }
    }
    Some(false)
}

/// Refuses a file git changes by more than its line endings as it's staged: a hunk of it as it
/// is on disk would go in as it is, a secret a filter takes out with it. Staging the whole file
/// goes by the attributes on disk, so the person is sent there only where those and the staged
/// ones agree and the filter has a command here; else that could stage the secret too.
fn unfiltered(root: &Path, path: &Path) -> Result<(), String> {
    let unsaid =
        "Git doesn't say whether it filters this file; check its Git attributes before staging";
    let disk = attributes(root, path, false).ok_or(unsaid)?;
    if disk != attributes(root, path, true).ok_or(unsaid)? {
        return Err("Git's attributes for this file differ between the disk and what's staged; check .gitattributes before staging".into());
    }
    let why = match disk {
        [None, None, None] => return Ok(()),
        [Some(name), ..] => {
            // "set" is `filter` with no name, and an empty name is none: neither has a command.
            let named = !matches!(&*name, "" | "set");
            if !named || !filter_is_set_up(root, &name).ok_or(unsaid)? {
                let name = if name.is_empty() { "no name" } else { &name };
                return Err(format!(
                    "Git filters this file ({name}), but that filter isn't set up here; set it up before staging"
                ));
            }
            format!("Git filters this file ({name})")
        }
        [_, Some(_), _] => "Git writes its own $Id$ into this file".into(),
        [_, _, Some(name)] => format!("Git stores this file in another encoding ({name})"),
    };
    Err(format!("{why}; stage the whole file in Source Control"))
}

/// Commits what's staged. Returns git's first line of output.
pub fn commit(root: &Path, message: &str) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["commit", "-q", "-m", message])
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(format!("Committed: {message}"))
    } else {
        let error = String::from_utf8_lossy(&output.stderr);
        Err(error
            .lines()
            .next()
            .unwrap_or("Could not commit")
            .to_string())
    }
}

/// The commit HEAD is at. None before the first commit, and outside a repository.
pub fn head(root: &Path) -> Option<String> {
    let hash = git(root, &["rev-parse", "--verify", "-q", "HEAD"])?;
    Some(hash.trim().to_string())
}

/// The file as committed, or empty if it's new.
pub fn head_text(root: &Path, path: &Path) -> String {
    let spec = format!("HEAD:./{}", path.display());
    git(root, &["show", &spec]).unwrap_or_default()
}

/// "abc1234 Author: summary" for a 1-based line.
pub fn blame_line(root: &Path, path: &Path, line: usize) -> Option<String> {
    let range = format!("{line},{line}");
    let file = path.to_string_lossy();
    let output = git(root, &["blame", "--porcelain", "-L", &range, "--", &file])?;
    let hash = output.split_whitespace().next()?.get(..7)?.to_string();
    let field = |key: &str| {
        output
            .lines()
            .find_map(|l| l.strip_prefix(key))
            .map(str::to_string)
    };
    if hash == "0000000" {
        return Some("Not committed yet".into());
    }
    Some(format!(
        "{hash} {}: {}",
        field("author ")?,
        field("summary ")?
    ))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn reading_never_takes_the_lock_a_commit_needs() {
        let dir = repo();
        let told = ["-c", "alias.told=!printenv GIT_OPTIONAL_LOCKS", "told"];
        let told = git(dir.path(), &told);
        assert_eq!(told.as_deref().map(str::trim), Some("0"));
    }

    pub(crate) fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let run = |args: &[&str]| {
            assert!(
                Command::new("git")
                    .arg("-C")
                    .arg(dir.path())
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
        };
        run(&["init", "-q"]);
        run(&["config", "user.email", "test@example.com"]);
        run(&["config", "user.name", "Tester"]);
        fs::write(dir.path().join("kept.txt"), "one\n").unwrap();
        fs::write(dir.path().join("gone.txt"), "bye\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-q", "-m", "first"]);
        dir
    }

    #[test]
    fn status_lists_every_kind_of_change() {
        let dir = repo();
        fs::write(dir.path().join("kept.txt"), "two\n").unwrap();
        fs::remove_file(dir.path().join("gone.txt")).unwrap();
        fs::create_dir(dir.path().join("sub")).unwrap();
        fs::write(dir.path().join("sub/new file.txt"), "x\n").unwrap();
        let mut changes = changed_files(dir.path());
        changes.sort_by(|a, b| a.path.cmp(&b.path));
        let summary: Vec<(String, char)> = changes
            .iter()
            .map(|c| (c.path.display().to_string(), c.status))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("gone.txt".to_string(), 'D'),
                ("kept.txt".to_string(), 'M'),
                ("sub/new file.txt".to_string(), '?'),
            ]
        );
    }

    #[test]
    fn head_text_reads_the_commit() {
        let dir = repo();
        fs::write(dir.path().join("kept.txt"), "two\n").unwrap();
        assert_eq!(head_text(dir.path(), Path::new("kept.txt")), "one\n");
        assert_eq!(head_text(dir.path(), Path::new("missing.txt")), "");
    }

    #[test]
    fn blame_names_the_commit() {
        let dir = repo();
        let blame = blame_line(dir.path(), Path::new("kept.txt"), 1).unwrap();
        assert!(blame.ends_with("Tester: first"), "{blame}");
    }

    /// f.txt with `attributes`, those staged and those on disk, and a secret in it that isn't
    /// in the index: a filter took it out of the committed one, where there is one.
    fn with_attributes(staged: &str, disk: &str, tracked: bool, clean: &str) -> tempfile::TempDir {
        let dir = repo();
        let root = dir.path();
        let write = |name: &str, text: &str| fs::write(root.join(name), text).unwrap();
        git(root, &["config", "filter.hide.clean", clean]).unwrap();
        if tracked {
            write(".gitattributes", "f.txt filter=hide\n");
            write("f.txt", "key=SECRET\nold\n");
            git(root, &["add", "f.txt"]).unwrap();
            git(root, &["commit", "-q", "-m", "f"]).unwrap();
            // Away while the attributes are staged: git would read it by them, and fail on some.
            fs::remove_file(root.join("f.txt")).unwrap();
        }
        write(".gitattributes", staged);
        git(root, &["add", ".gitattributes"]).unwrap();
        write(".gitattributes", disk);
        write("f.txt", "key=SECRET\nnew\n");
        dir
    }

    fn objects(root: &Path) -> String {
        let args = ["cat-file", "--batch", "--batch-all-objects"];
        git(root, &args).unwrap()
    }

    /// Stages f.txt's first hunk, and says what it said: neither the index nor git's objects
    /// may have changed.
    fn refused(root: &Path) -> String {
        let path = Path::new("f.txt");
        let index = || fs::read(root.join(".git/index")).unwrap();
        let before = (index(), objects(root));
        let (old, new) = (head_text(root, path), "key=SECRET\nnew\n");
        let diff = crate::file_diff(&old, new);
        let patch = crate::hunk_patch(path, &old, new, &diff.hunks[0]);
        let said = stage_patch(root, path, &patch).unwrap_err();
        assert!((index(), objects(root)) == before, "{said}");
        assert!(!objects(root).contains("SECRET"));
        said
    }

    const REDACT: &str = "sed s/SECRET/REDACTED/";

    /// A file git filters on its way in isn't staged by a hunk, tracked or new: the hunk would
    /// take in what the filter takes out. What's said sends the person on to stage the whole
    /// file only where that goes through a filter that's set up; the attributes are as they
    /// were at the press.
    #[test]
    fn a_hunk_of_a_file_git_filters_is_not_staged() {
        let hide = "f.txt filter=hide\n";
        let whole = "stage the whole file in Source Control";
        let differ = "Git's attributes for this file differ between the disk and what's staged; check .gitattributes before staging";
        let unsaid =
            "Git doesn't say whether it filters this file; check its Git attributes before staging";
        let absent = |name: &str| {
            format!(
                "Git filters this file ({name}), but that filter isn't set up here; set it up before staging"
            )
        };
        // The same on disk and staged, and what's said of it.
        let both = |line: &'static str, says: String| (line, line, says);
        let cases = [
            both("f.txt filter\n", absent("set")),
            both("f.txt filter=\n", absent("no name")),
            both("f.txt working-tree-encoding\n", unsaid.into()),
            both("f.txt -working-tree-encoding\n", unsaid.into()),
            both("f.txt working-tree-encoding=unset\n", unsaid.into()),
            both("f.txt working-tree-encoding=unspecified\n", unsaid.into()),
            // Git warns of the line it passes over.
            both("!f.txt filter=hide\n", unsaid.into()),
            (hide, hide, format!("Git filters this file (hide); {whole}")),
            (hide, "", differ.into()),
            ("", hide, differ.into()),
            (hide, "f.txt filter=other\n", differ.into()),
            both("f.txt filter=absent\n", absent("absent")),
            (
                "f.txt ident\n",
                "f.txt ident\n",
                format!("Git writes its own $Id$ into this file; {whole}"),
            ),
            (
                "f.txt working-tree-encoding=UTF-16\n",
                "f.txt working-tree-encoding=UTF-16\n",
                format!("Git stores this file in another encoding (UTF-16); {whole}"),
            ),
        ];
        for tracked in [true, false] {
            for (staged, disk, says) in &cases {
                let dir = with_attributes(staged, disk, tracked, REDACT);
                assert_eq!(refused(dir.path()), *says, "tracked: {tracked}");
            }
            // An index git can't read, so it can't say what's staged.
            let dir = with_attributes(hide, hide, tracked, REDACT);
            fs::write(dir.path().join(".git/index"), "nothing").unwrap();
            assert_eq!(refused(dir.path()), unsaid);
            // A filter by the name of a state: git prints the one as the other.
            for (word, line) in [
                ("unset", "f.txt filter=unset\n"),
                ("unspecified", "f.txt filter=unspecified\n"),
                ("set", "f.txt filter=set\n"),
            ] {
                let dir = with_attributes(line, line, tracked, REDACT);
                git(
                    dir.path(),
                    &["config", &format!("filter.{word}.clean"), REDACT],
                )
                .unwrap();
                let says = if word == "set" {
                    absent(word)
                } else {
                    unsaid.into()
                };
                assert_eq!(refused(dir.path()), says);
            }
        }
        // A filter set up as a process is one, and an empty command is none.
        let dir = with_attributes(hide, hide, false, "");
        assert_eq!(filter_is_set_up(dir.path(), "hide"), Some(false));
        git(dir.path(), &["config", "filter.hide.process", "hide"]).unwrap();
        assert_eq!(filter_is_set_up(dir.path(), "hide"), Some(true));
        // Another file there is staged as ever, and so is one whose attributes are turned off.
        let free = |path: &str| unfiltered(dir.path(), Path::new(path));
        assert_eq!(free("g.txt"), Ok(()));
        let off = "* filter=hide ident\nf.txt -filter -ident !working-tree-encoding\né.txt !filter !ident working-tree-encoding=\n";
        fs::write(dir.path().join(".gitattributes"), off).unwrap();
        git(dir.path(), &["add", ".gitattributes"]).unwrap();
        assert_eq!((free("f.txt"), free("é.txt")), (Ok(()), Ok(())));
        assert!(free("g.txt").is_err());
        // A folder of the repository names its files from itself, as Review does.
        fs::create_dir(dir.path().join("sub")).unwrap();
        fs::write(dir.path().join("sub/.gitattributes"), "f.txt filter=hide\n").unwrap();
        git(dir.path(), &["add", "sub"]).unwrap();
        let said = unfiltered(&dir.path().join("sub"), Path::new("f.txt"));
        assert!(said.is_err_and(|e| e.starts_with("Git filters this file (hide)")));
        // A name that isn't text is asked for, and answered for, as it is.
        #[cfg(unix)]
        {
            let name = <std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(b"g\xff.txt");
            let said = unfiltered(dir.path(), Path::new(name));
            assert!(said.is_err_and(|e| e.starts_with("Git filters this file (hide)")));
        }
    }

    /// An answer about another path, or cut short, is none.
    #[test]
    fn gits_attributes_are_read_only_for_the_path_asked() {
        let path = Path::new("f.txt");
        let one = (&b"filter"[..], &b"hide"[..]);
        assert_eq!(
            attributes_said(b"f.txt\0filter\0hide\0", path),
            Some(vec![one])
        );
        assert_eq!(attributes_said(b"", path), Some(Vec::new()));
        for said in [
            &b"sub/f.txt\0filter\0hide\0"[..],
            b"f.txt\0filter\0hide\0g.txt\0ident\0set\0",
            b"f.txt\0filter\0hide",
            b"f.txt\0filter\0",
        ] {
            assert_eq!(attributes_said(said, path), None);
        }
    }

    /// Staging the whole file, straight after a hunk of it was refused with that advice, stores
    /// what the filter makes of it.
    #[test]
    fn a_whole_file_staged_after_its_hunk_was_refused_is_filtered() {
        let hide = "f.txt filter=hide\n";
        let pointer = "sh -c 'cat >/dev/null; echo pointer'";
        for (clean, stored) in [(REDACT, "key=REDACTED\nnew\n"), (pointer, "pointer\n")] {
            for tracked in [true, false] {
                let dir = with_attributes(hide, hide, tracked, clean);
                let root = dir.path();
                assert!(refused(root).ends_with("stage the whole file in Source Control"));
                stage(root, &[PathBuf::from("f.txt")]).unwrap();
                assert_eq!(index_text(root, Path::new("f.txt")), stored);
                assert!(!objects(root).contains("SECRET"));
            }
        }
    }

    #[test]
    fn accepting_a_hunk_stages_only_it() {
        let dir = repo();
        let old: String = (0..30).map(|i| format!("{i}\n")).collect();
        fs::write(dir.path().join("long.txt"), &old).unwrap();
        git(dir.path(), &["add", "."]).unwrap();
        git(dir.path(), &["commit", "-q", "-m", "long"]).unwrap();
        let new = old
            .replace("\n2\n", "\ntwo\n")
            .replace("27\n", "twenty-seven\n");
        fs::write(dir.path().join("long.txt"), &new).unwrap();
        let path = Path::new("long.txt");
        let diff = crate::file_diff(&old, &new);
        let patch = crate::hunk_patch(path, &old, &new, &diff.hunks[0]);
        stage_patch(dir.path(), path, &patch).unwrap();
        let staged = index_text(dir.path(), path);
        assert!(staged.contains("two\n"), "{staged}");
        assert!(staged.contains("\n27\n"), "the other hunk stays unstaged");
        assert_eq!(
            fs::read_to_string(dir.path().join("long.txt")).unwrap(),
            new
        );
        // The second hunk still applies, now that the file has moved on.
        let patch = crate::hunk_patch(path, &old, &new, &diff.hunks[1]);
        stage_patch(dir.path(), path, &patch).unwrap();
        assert_eq!(index_text(dir.path(), path), new);
    }

    #[test]
    fn a_new_file_can_be_staged() {
        let dir = repo();
        fs::write(dir.path().join("made.txt"), "x\ny\n").unwrap();
        let path = Path::new("made.txt");
        let diff = crate::file_diff("", "x\ny\n");
        let patch = crate::hunk_patch(path, "", "x\ny\n", &diff.hunks[0]);
        stage_patch(dir.path(), path, &patch).unwrap();
        assert_eq!(index_text(dir.path(), path), "x\ny\n");
    }

    #[test]
    fn numstat_counts_lines_by_file() {
        let dir = repo();
        fs::write(dir.path().join("kept.txt"), "two\nthree\n").unwrap();
        let stats = numstat(dir.path(), None);
        assert_eq!(stats[Path::new("kept.txt")], (2, 1));
    }

    #[test]
    fn worktrees_are_listed_with_their_changes() {
        let dir = repo();
        let other = tempfile::tempdir().unwrap();
        let path = other.path().join("wt");
        let target = path.to_string_lossy();
        git(
            dir.path(),
            &["worktree", "add", "-q", "-b", "agent-a", &target],
        )
        .unwrap();
        fs::write(path.join("kept.txt"), "edited there\n").unwrap();
        let found = worktrees(dir.path());
        assert_eq!(found.len(), 2, "{found:?}");
        let agent = found.iter().find(|w| w.branch == "agent-a").unwrap();
        assert_eq!(agent.changes, 1);
    }

    #[test]
    fn a_worktree_is_added_beside_and_removed_leaving_its_branch() {
        let dir = repo();
        let root = fs::canonicalize(dir.path()).unwrap();
        let main = |at: &Path| main_checkout(at).map(|m| fs::canonicalize(m).unwrap());
        assert_eq!(main(&root).as_deref(), Some(root.as_path()));
        assert!(valid_branch(&root, "fix/pop-order"));
        assert!(!valid_branch(&root, "two words"));
        assert!(!valid_branch(&root, ""));
        let other = tempfile::tempdir().unwrap();
        let path = other.path().join("wt");
        add_worktree(&root, "fix/pop-order", &path).unwrap();
        assert_eq!(
            main(&path).as_deref(),
            Some(root.as_path()),
            "from the worktree too"
        );
        let head = |at: &Path| git(at, &["rev-parse", "HEAD"]).unwrap();
        assert_eq!(head(&path), head(&root), "from HEAD");
        // Changes there: refused, then forced. The branch stays.
        fs::write(path.join("kept.txt"), "changed\n").unwrap();
        assert!(remove_worktree(&root, &path, false).is_err());
        assert!(path.exists());
        remove_worktree(&root, &path, true).unwrap();
        assert!(!path.exists());
        assert!(
            git(
                &root,
                &["rev-parse", "--verify", "-q", "refs/heads/fix/pop-order"]
            )
            .is_some()
        );
        // A branch that's there is checked out, not made again.
        let again = other.path().join("again");
        add_worktree(&root, "fix/pop-order", &again).unwrap();
        assert_eq!(
            git(&again, &["branch", "--show-current"]).unwrap().trim(),
            "fix/pop-order"
        );
    }

    #[test]
    fn commit_records_what_is_staged() {
        let dir = repo();
        fs::write(dir.path().join("kept.txt"), "two\n").unwrap();
        git(dir.path(), &["add", "."]).unwrap();
        assert_eq!(staged_count(dir.path()), 1);
        commit(dir.path(), "Say two").unwrap();
        assert_eq!(staged_count(dir.path()), 0);
        assert!(changed_files(dir.path()).is_empty());
    }

    #[test]
    fn outside_a_repository_nothing_changed() {
        let dir = tempfile::tempdir().unwrap();
        assert!(changed_files(dir.path()).is_empty());
    }
}
