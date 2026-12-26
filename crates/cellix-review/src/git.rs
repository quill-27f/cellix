use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::look;
pub use cellix_wire::review::{Change, UNNAMEABLE};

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

/// Whether `end_helpers` was, so no git is started any more.
pub(crate) fn helpers_ended() -> bool {
    ENDED.load(std::sync::atomic::Ordering::SeqCst)
}

fn end_group(group: u32) {
    #[cfg(unix)]
    signal_group(group, libc::SIGKILL);
    #[cfg(not(unix))]
    let _ = group;
}

#[cfg(unix)]
fn signal_group(group: u32, signal: libc::c_int) {
    if let Ok(group) = i32::try_from(group) {
        // SAFETY: killpg only sends a signal, to a group this process made and hasn't reaped.
        unsafe {
            libc::killpg(group, signal);
        }
    }
}

/// How long a git told to end has to clear away its lock before it's ended outright.
const STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(1);
/// How long the pipes of a git that was ended are still waited for: what it started and that
/// left its group can hold them open for ever.
const PIPES_GRACE: std::time::Duration = std::time::Duration::from_millis(500);
/// How often a git at work is looked at, for whether it's to be ended.
const LOOK: std::time::Duration = std::time::Duration::from_millis(10);

/// Ends, from another thread, the git that work done `over` it runs, with whatever that git
/// started, and lets the work start no more: for a checkpoint nobody waits for any longer
/// (#397). Only that work's own git is ever signalled, and only while it's unreaped.
#[derive(Clone, Default)]
pub struct Stop {
    told: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Whether that was for having no more time, not for nobody wanting it.
    late: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// What else says it's over, asked each time it's looked at.
    over: Option<std::sync::Arc<dyn Fn() -> bool + Send + Sync>>,
}

thread_local! {
    /// What can stop the work this thread is doing.
    static UNDER: std::cell::RefCell<Option<Stop>> = const { std::cell::RefCell::new(None) };
}

impl Stop {
    /// One that also stops the work once `over` says so. It's asked on the thread that does the
    /// work, before each git is started and as one runs, so it's true to the moment.
    pub fn when(over: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        Self {
            over: Some(std::sync::Arc::new(over)),
            ..Self::default()
        }
    }

    /// Does `work` on this thread, where `stop` can end the git it runs.
    pub fn over<T>(&self, work: impl FnOnce() -> T) -> T {
        let before = UNDER.replace(Some(self.clone()));
        let done = work();
        UNDER.set(before);
        done
    }

    /// Has the work stop. Only says so, and waits for nothing: a window calls this, and the lock
    /// a git is started and signalled under can be held by one that's stuck starting
    /// (codex-review). The thread that does the work ends its git (`supervise`).
    pub fn stop(&self) {
        self.told.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// The same, as the work has had all the time there is for it.
    pub fn out_of_time(&self) {
        self.late.store(true, std::sync::atomic::Ordering::SeqCst);
        self.stop();
    }

    pub fn ran_out(&self) -> bool {
        self.late.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn stopped(&self) -> bool {
        if self.told.load(std::sync::atomic::Ordering::SeqCst) {
            return true;
        }
        // Over once is over for good.
        let over = self.over.as_ref().is_some_and(|over| over());
        if over {
            self.stop();
        }
        over
    }

    /// Does `work` on this thread as though it weren't under a `Stop`: for the one look at what
    /// a git that was ended had already done. That look has a limit of its own.
    pub(crate) fn aside<T>(work: impl FnOnce() -> T) -> T {
        let before = UNDER.take();
        let done = work();
        UNDER.set(before);
        done
    }
}

/// Whether the work this thread does was told to stop.
pub(crate) fn stopped() -> bool {
    UNDER.with_borrow(|under| under.as_ref().is_some_and(Stop::stopped))
}

/// What a look at this process's own child says of it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    Runs,
    /// It has ended, and is there to be reaped.
    Ended,
    /// It's no child of this process any more, so its number is no longer ours to signal.
    Lost,
    /// The look failed, which says nothing of it.
    Unknown,
}

fn failed_look(error: &std::io::Error) -> Look {
    #[cfg(unix)]
    if error.raw_os_error() == Some(libc::ECHILD) {
        return Look::Lost;
    }
    let _ = error;
    Look::Unknown
}

#[cfg(all(test, unix))]
thread_local! {
    /// Has the look at a git this thread waits for fail.
    static BLIND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
thread_local! {
    /// The thread the system refuses this one, by its name.
    static REFUSED: std::cell::Cell<&'static str> = const { std::cell::Cell::new("") };
}

/// Whether `child` has ended, leaving it to be reaped.
#[cfg(unix)]
fn look(child: &mut std::process::Child) -> Look {
    #[cfg(test)]
    if BLIND.get() {
        return Look::Unknown;
    }
    // SAFETY: a zeroed siginfo_t is valid for waitid to fill.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    // SAFETY: looks at this process's own child, leaving it to be reaped.
    let looked = unsafe {
        libc::waitid(
            libc::P_PID,
            child.id() as libc::id_t,
            &mut info,
            libc::WEXITED | libc::WNOWAIT | libc::WNOHANG,
        )
    };
    match looked {
        // Nothing is filled in while it runs.
        0 if info.si_signo == libc::SIGCHLD => Look::Ended,
        0 => Look::Runs,
        _ => failed_look(&std::io::Error::last_os_error()),
    }
}

/// There a child's number is its handle's, which `child` keeps, so asking takes nothing away.
#[cfg(not(unix))]
fn look(child: &mut std::process::Child) -> Look {
    match child.try_wait() {
        Ok(Some(_)) => Look::Ended,
        Ok(None) => Look::Runs,
        Err(error) => failed_look(&error),
    }
}

/// Does `work` on a thread of its own, or says that the system gives none.
fn on_a_thread(name: &'static str, work: impl FnOnce() + Send + 'static) -> bool {
    #[cfg(test)]
    if REFUSED.get() == name {
        return false;
    }
    let started = std::thread::Builder::new().name(name.into()).spawn(work);
    started.is_ok()
}

pub(crate) fn git(root: &Path, args: &[&str]) -> Option<String> {
    git_bytes(root, args).map(text_of)
}

/// `git`, with what it printed to the byte: whatever holds a file's name is read so. A name can
/// hold any byte but NUL, and one read as text, or trimmed, is another file's (#275).
pub(crate) fn git_bytes(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    git_on(root, args, &[])
}

/// `command`, giving way to whatever else the machine does.
#[cfg(unix)]
pub(crate) fn low(root: &Path) -> Command {
    let mut command = Command::new("nice");
    command.args(["-n", "10", "git", "-C"]).arg(root);
    for setting in READS_NAMES_BY {
        command.env_remove(setting);
    }
    command
}

#[cfg(not(unix))]
pub(crate) fn low(root: &Path) -> Command {
    command(root)
}

/// `git_bytes` with `names` after `args`, each made by `literal`, `at` or, for a command that
/// takes a plain path and no pattern, from the path as it is.
pub(crate) fn git_on(root: &Path, args: &[&str], names: &[OsString]) -> Option<Vec<u8>> {
    git_within(root, args, names, None)
}

/// What git printed, as text to show.
pub(crate) fn text_of(out: Vec<u8>) -> String {
    String::from_utf8_lossy(&out).into_owned()
}

/// What git printed under `-z`: one field after another, each ended by a NUL.
pub(crate) fn fields(out: &[u8]) -> Vec<&[u8]> {
    match out.strip_suffix(b"\0") {
        Some(out) => out.split(|b| *b == 0).collect(),
        None => Vec::new(),
    }
}

/// A path as git prints it. None where this system can't have a path of those bytes.
pub(crate) fn path_of(bytes: &[u8]) -> Option<PathBuf> {
    #[cfg(unix)]
    let path = Some(<OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(bytes));
    #[cfg(not(unix))]
    let path = std::str::from_utf8(bytes).ok();
    path.map(PathBuf::from)
}

/// A path as git prints it and whether that's the file it named, decided here once and kept
/// beside the path from then on. Where it isn't, the name is only near enough to show, each byte
/// that's no text by its number: no file of the person's is called that on such a system.
pub(crate) fn named(bytes: &[u8]) -> (PathBuf, bool) {
    match path_of(bytes) {
        Some(path) => (path, true),
        None => (shown(bytes).into(), false),
    }
}

fn shown(bytes: &[u8]) -> String {
    let mut name = String::new();
    for chunk in bytes.utf8_chunks() {
        name.push_str(chunk.valid());
        name.extend(chunk.invalid().iter().map(|byte| format!("<{byte:02X}>")));
    }
    name
}

/// The one path `args` have git print, without the line break after it.
pub(crate) fn path_said(root: &Path, args: &[&str]) -> Option<PathBuf> {
    path_of(git_bytes(root, args)?.strip_suffix(b"\n")?)
}

/// The top of the repository `folder` is in, looked up for `most` at most: for a hook, whose
/// agent waits for it.
pub fn top_within(folder: &Path, most: std::time::Duration) -> Option<PathBuf> {
    let said = git_within(folder, &["rev-parse", "--show-toplevel"], &[], Some(most))?;
    path_of(said.strip_suffix(b"\n")?)
}

/// Git's settings on how it reads the names it's given. With the first, what `literal` puts
/// before a name would be part of the name.
const READS_NAMES_BY: [&str; 4] = [
    "GIT_LITERAL_PATHSPECS",
    "GIT_GLOB_PATHSPECS",
    "GIT_NOGLOB_PATHSPECS",
    "GIT_ICASE_PATHSPECS",
];

/// Git in `root`, reading names as `literal` writes them. Every git that's given a file's name is
/// started here.
pub(crate) fn command(root: &Path) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(root);
    for setting in READS_NAMES_BY {
        command.env_remove(setting);
    }
    command
}

/// A file's name as git takes it for that file alone. Add, reset, checkout, log and the like take
/// patterns: `page[1].txt` was page1.txt too, and `:(top)x` one from outside the folder (#275).
/// Not for a command that takes a plain path: blame and hash-object fail on it, and check-attr
/// answers for a file of that name.
pub(crate) fn literal(path: &Path) -> OsString {
    let mut name = OsString::from(":(literal)");
    name.push(path);
    name
}

/// A file as `revision` has it, or as it's staged for an empty one, from the folder asked in.
pub(crate) fn at(revision: &str, path: &Path) -> OsString {
    let mut name = OsString::from(format!("{revision}:./"));
    name.push(path);
    name
}

/// `git_on`, ended with what it started after `most`, if given, as from a git that failed.
pub(crate) fn git_within(
    root: &Path,
    args: &[&str],
    names: &[OsString],
    most: Option<std::time::Duration>,
) -> Option<Vec<u8>> {
    let mut command = command(root);
    command.args(args).args(names);
    said_by(command, most, None)
}

/// What the git `command` starts prints, ended after `most`, if given. It's given `input` to
/// read, if any: names by NUL, as many as there are, where an argument list has its limit.
/// That's written from a thread of its own, as git answers while it reads.
pub(crate) fn said_by(
    command: Command,
    most: Option<std::time::Duration>,
    input: Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    said_beside(command, most, input, Stdio::null())
}

/// The same with what it warned of, in English: git leaves out what it can't read with a warning
/// only, and ends well.
pub(crate) fn said_and_warned(mut command: Command) -> Option<(Vec<u8>, Vec<u8>)> {
    use std::io::{Read, Seek};
    let mut warnings = tempfile::tempfile().ok()?;
    command.env("LC_ALL", "C");
    // What these have it say comes the same way, and none of it is a warning.
    for trace in [
        "GIT_TRACE",
        "GIT_TRACE_SETUP",
        "GIT_TRACE_PERFORMANCE",
        "GIT_TRACE2",
    ] {
        command.env_remove(trace);
    }
    let beside = Stdio::from(warnings.try_clone().ok()?);
    let said = said_beside(command, None, None, beside)?;
    let mut warned = Vec::new();
    warnings.rewind().ok()?;
    warnings.read_to_end(&mut warned).ok()?;
    Some((said, warned))
}

fn said_beside(
    mut command: Command,
    most: Option<std::time::Duration>,
    input: Option<Vec<u8>>,
    beside: Stdio,
) -> Option<Vec<u8>> {
    use std::io::Read;
    let under = UNDER.with_borrow(Clone::clone);
    if ENDED.load(std::sync::atomic::Ordering::SeqCst) {
        return None;
    }
    command
        // This runs all the time, beside whatever else is using the repository. Left to
        // itself, `git status` takes the index lock, and a commit at that moment is refused.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(beside);
    // Its own group, so ending it ends what it started too.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = {
        // Registered as it starts, so one started as the helpers end is ended with them.
        let mut running = running();
        if ENDED.load(std::sync::atomic::Ordering::SeqCst) || stopped() {
            return None;
        }
        let child = command.spawn().ok()?;
        running.push(child.id());
        child
    };
    let (piped, pipes) = std::sync::mpsc::channel();
    let feeding = input.zip(child.stdin.take());
    let fed = feeding.is_none().then_some(true);
    // What it didn't take in counts, whatever its status: a checkpoint short of some of the
    // names it was given would have Undo take those files for the turn's own (codex-review).
    let mut started = true;
    if let Some((input, mut stdin)) = feeding {
        let piped = piped.clone();
        started = on_a_thread("git-write", move || {
            let whole = stdin.write_all(&input).is_ok();
            // Closed before it's said, as a git that reads to the end waits for that.
            drop(stdin);
            let _ = piped.send(Piped::Fed(whole));
        });
    }
    let stdout = child.stdout.take();
    started = started
        && on_a_thread("git-read", move || {
            let mut out = Vec::new();
            let whole = stdout.is_none_or(|mut stdout| stdout.read_to_end(&mut out).is_ok());
            let _ = piped.send(Piped::Read(whole.then_some(out)));
        });
    // With nobody at its pipes it's ended at once and gives nothing: it's running, and has to
    // be reaped all the same (codex-review).
    let most = if started {
        most
    } else {
        Some(std::time::Duration::ZERO)
    };
    let said = supervise(&mut child, &pipes, fed, most, under.as_ref());
    said.filter(|_| started)
}

/// What the thread at one of a git's pipes says as it's done.
enum Piped {
    /// Whether all it was given to read was taken.
    Fed(bool),
    /// All it printed, or none where that couldn't be read whole.
    Read(Option<Vec<u8>>),
}

/// Waits for the git `child`, which leads a group of its own, and for its pipes, and gives what
/// it printed where all of it went well.
///
/// After `most`, if given, it's ended with what it started, and gives nothing. Told to stop, by
/// `under` or as the helpers end, it's asked to end first, so it takes its lock with it, then
/// ended with what it started; done well by then all the same, what it printed counts.
///
/// It's reaped only once its pipes are done with, and until then it's on the list `end_helpers`
/// signals: a git that ends well can leave a child of its group holding them, and with git
/// reaped nothing could reach that child any more (codex-review). It's reaped only under the
/// lock `end_helpers` signals under, and leaves the list in the same hold: until it's reaped
/// its number, and its group's, can't be another's, and once it is, nothing signals them. It
/// was reaped first and taken off after, and helpers ended between signalled a number that
/// might have been another program's by then (#187; as `hold/host.rs` keeps its program).
fn supervise(
    child: &mut std::process::Child,
    pipes: &std::sync::mpsc::Receiver<Piped>,
    mut fed: Option<bool>,
    most: Option<std::time::Duration>,
    under: Option<&Stop>,
) -> Option<Vec<u8>> {
    use std::sync::mpsc::RecvTimeoutError;
    use std::time::{Duration, Instant};
    let group = child.id();
    let deadline = most.map(|most| Instant::now() + most);
    let mut read: Option<Option<Vec<u8>>> = None;
    let mut asked: Option<Instant> = None;
    let mut swept: Option<Instant> = None;
    let mut late = false;
    let mut rest = Duration::from_millis(1);
    loop {
        let seen = look(child);
        let gone = seen == Look::Ended;
        let whole = read.is_some() && fed.is_some();
        let stopping =
            ENDED.load(std::sync::atomic::Ordering::SeqCst) || under.is_some_and(Stop::stopped);
        {
            let mut running = running();
            if seen == Look::Lost {
                running.retain(|running| *running != group);
                return None;
            }
            if swept.is_none() {
                let over = deadline.is_some_and(|deadline| Instant::now() >= deadline);
                let sweep = if over && !(gone && whole) {
                    late = true;
                    true
                } else if stopping {
                    let at = *asked.get_or_insert_with(|| {
                        #[cfg(unix)]
                        signal_group(group, libc::SIGTERM);
                        Instant::now()
                    });
                    // Nothing asks it to end elsewhere, so there it's ended at once.
                    cfg!(not(unix)) || gone || at.elapsed() >= STOP_GRACE
                } else {
                    false
                };
                if sweep {
                    end_group(group);
                    let _ = child.kill();
                    swept = Some(Instant::now());
                }
            }
            // Where the look failed, reaping it is the look: one that still runs is waited for.
            let piped = whole || swept.is_some_and(|at| at.elapsed() >= PIPES_GRACE);
            if piped && seen != Look::Runs {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        after_reap();
                        running.retain(|running| *running != group);
                        let whole = status.success() && !late && fed == Some(true);
                        return read.flatten().filter(|_| whole);
                    }
                    Err(error) if failed_look(&error) == Look::Lost => {
                        running.retain(|running| *running != group);
                        return None;
                    }
                    Ok(None) | Err(_) => {}
                }
            }
        }
        if whole {
            // Its pipes are closed, so it ends any moment, as a rule.
            std::thread::sleep(rest);
            rest = (rest * 2).min(LOOK);
            continue;
        }
        match pipes.recv_timeout(LOOK) {
            Ok(Piped::Fed(whole)) => fed = Some(whole),
            Ok(Piped::Read(out)) => read = Some(out),
            Err(RecvTimeoutError::Timeout) => {}
            // A thread at a pipe is gone without a word: nothing it had is trusted.
            Err(RecvTimeoutError::Disconnected) => {
                read.get_or_insert(None);
                fed.get_or_insert(false);
            }
        }
    }
}

/// What git says of one file: X, Y, its name, and for a rename or a copy the one it had.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Status {
    pub index: char,
    pub worktree: char,
    pub name: Vec<u8>,
    pub old: Option<Vec<u8>>,
}

/// `git status` in `root`, of the whole worktree or, for `here`, of that folder alone, named from
/// it. None where git can't say, or says what can't be read: that's never the same as nothing
/// changed.
pub(crate) fn status(root: &Path, here: bool) -> Option<Vec<Status>> {
    let mut args = vec!["status", "--porcelain=v1", "-z", "--untracked-files=all"];
    if !here {
        return parse_status(&git_bytes(root, &args)?);
    }
    args.push(".");
    let files = parse_status(&git_bytes(root, &args)?)?;
    let prefix = git_bytes(root, &["rev-parse", "--show-prefix"])?;
    Some(from_folder(files, prefix.strip_suffix(b"\n")?))
}

/// Files git names from the repository's top, whatever folder it's asked in, as they're named
/// from the folder at `prefix`, which a workspace may be. One renamed or copied from outside it
/// is new there: what it was isn't this folder's to take away or put back.
fn from_folder(files: Vec<Status>, prefix: &[u8]) -> Vec<Status> {
    let own = |name: &[u8]| name.strip_prefix(prefix).map(<[u8]>::to_vec);
    (files.into_iter())
        .filter_map(|file| {
            let old = file.old.as_deref().and_then(own);
            let outside = file.old.is_some() && old.is_none();
            let code = |code: char| match code {
                'R' | 'C' if outside => 'A',
                code => code,
            };
            Some(Status {
                index: code(file.index),
                worktree: code(file.worktree),
                name: own(&file.name)?,
                old,
            })
        })
        .collect()
}

/// The only reader of `git status -z`. A rename's old name follows it as a field of its own, of
/// any length, and is taken with it: one passed over puts every file after it out of step.
fn parse_status(out: &[u8]) -> Option<Vec<Status>> {
    if !out.is_empty() && !out.ends_with(b"\0") {
        return None;
    }
    let mut files = Vec::new();
    let mut entries = fields(out).into_iter();
    while let Some(entry) = entries.next() {
        let [index, worktree, b' ', name @ ..] = entry else {
            return None;
        };
        if name.is_empty() {
            return None;
        }
        let mut old = None;
        // One git sees only on disk is told in the second column.
        if [index, worktree]
            .iter()
            .any(|code| matches!(code, b'R' | b'C'))
        {
            old = Some(entries.next()?.to_vec());
        }
        files.push(Status {
            index: *index as char,
            worktree: *worktree as char,
            name: name.to_vec(),
            old,
        });
    }
    Some(files)
}

/// Paths relative to `root`. Empty outside a repository.
pub fn changed_files(root: &Path) -> Vec<Change> {
    (status(root, true).unwrap_or_default().into_iter())
        .map(|file| {
            let (path, carried) = named(&file.name);
            let status = match (file.index, file.worktree) {
                ('?', _) => '?',
                ('D', _) | (_, 'D') => 'D',
                ('A', _) => 'A',
                _ => 'M',
            };
            Change {
                path,
                status,
                carried,
            }
        })
        .collect()
}

/// A file git knows something about: what's staged, and what isn't.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    /// X and Y of `git status`, with `?` for a file git doesn't track.
    pub index: char,
    pub worktree: char,
    /// What a rename or a copy was called, on the side that says `R` or `C`.
    pub old: Option<PathBuf>,
    /// Whether these are the files git named. False for a name this system can't have, on
    /// either: it's only shown then, and nothing may be done to it.
    pub carried: bool,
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

    /// The name it was renamed from, in one list or the other: gone there as this one is new.
    pub fn renamed_from(&self, staged: bool) -> Option<&Path> {
        let code = if staged { self.index } else { self.worktree };
        self.old.as_deref().filter(|_| code == 'R')
    }

    /// The files its change is of, in one list or the other, to stage or to take back: both
    /// names of a rename, or half of it would be left; none that can't be handed to git.
    pub fn files(&self, staged: bool) -> Vec<PathBuf> {
        if !self.carried {
            return Vec::new();
        }
        let old = self.renamed_from(staged).map(Path::to_path_buf);
        std::iter::once(self.path.clone()).chain(old).collect()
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
    (status(root, true).unwrap_or_default().into_iter())
        .map(|file| {
            let (path, carried) = named(&file.name);
            let old = file.old.as_deref().map(named);
            Entry {
                path,
                index: file.index,
                worktree: file.worktree,
                carried: carried && old.as_ref().is_none_or(|(_, carried)| *carried),
                old: old.map(|(path, _)| path),
            }
        })
        .collect()
}

/// Runs git on exactly these files. On none it does nothing: git takes no names for all of them.
fn run_on(root: &Path, args: &[&str], paths: &[PathBuf]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    let names: Vec<OsString> = paths.iter().map(|path| literal(path)).collect();
    run_git(root, args, &names)
}

pub(crate) fn run_git(root: &Path, args: &[&str], names: &[OsString]) -> Result<(), String> {
    let output = command(root)
        .args(args)
        .args(names)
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

/// Stages whole files, each as that file or nothing (`look::to_stage`).
pub fn stage(root: &Path, paths: &[PathBuf]) -> Result<(), String> {
    look::to_stage(root, paths, "both go together, so use Stage All")?;
    run_on(root, &["add", "-A", "--"], paths)
}

/// Takes files back out of what's staged, leaving their changes alone.
pub fn unstage(root: &Path, paths: &[PathBuf]) -> Result<(), String> {
    let commit = git(root, &["rev-parse", "--verify", "-q", "HEAD"]).is_some();
    look::to_unstage(root, paths, commit)?;
    if commit {
        run_on(root, &["reset", "-q", "HEAD", "--"], paths)
    } else {
        // Before the first commit there's nothing to go back to.
        run_on(root, &["rm", "-q", "--cached", "--"], paths)
    }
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
pub(crate) fn parse_name_status(out: &[u8]) -> Vec<Change> {
    let fields = fields(out);
    let (changes, _) = fields.as_chunks::<2>();
    (changes.iter())
        .filter_map(|[status, name]| {
            let status = *status.first()? as char;
            let (path, carried) = named(name);
            Some(Change {
                path,
                status,
                carried,
            })
        })
        .collect()
}

/// The file as staged, or empty if it isn't in the index.
pub fn index_text(root: &Path, path: &Path) -> String {
    git_on(root, &["show"], &[at("", path)]).map_or_else(String::new, text_of)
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

/// Git's list of worktrees, each field ended by `end`, an empty one after each worktree. One
/// that isn't as git writes them has a line break in its path, cut at it for want of -z: it's
/// left out, and so is the next, which may be the rest of that path. No path is made of a piece.
fn worktrees_said(output: &[u8], end: u8) -> Vec<Worktree> {
    let fields: Vec<&[u8]> = output.split(|b| *b == end).collect();
    let mut found = Vec::new();
    let mut after_a_cut = false;
    for said in fields
        .split(|field| field.is_empty())
        .filter(|said| !said.is_empty())
    {
        let known = |field: &&[u8]| {
            [&b"locked"[..], b"prunable"]
                .iter()
                .any(|word| field.starts_with(word))
        };
        let whole = match said {
            [path, b"bare", rest @ ..] => rest.iter().all(known).then_some((path, None)),
            [path, head, on, rest @ ..] if head.starts_with(b"HEAD ") => {
                let branch = on.strip_prefix(b"branch refs/heads/");
                let on_known = *on == b"detached" || on.starts_with(b"branch ");
                (on_known && rest.iter().all(known)).then_some((path, branch))
            }
            _ => None,
        };
        let whole = whole.and_then(|(path, on)| Some((path.strip_prefix(b"worktree ")?, on)));
        if let Some((path, branch)) = whole.filter(|_| !after_a_cut) {
            let branch = branch.map(|name| String::from_utf8_lossy(name).into_owned());
            found.push(Worktree {
                path: named(path).0,
                branch: branch.unwrap_or_else(|| "detached".to_string()),
                changes: 0,
            });
        }
        after_a_cut = whole.is_none();
    }
    found
}

/// What names a repository to git, its folder, its worktree, its index or its settings, in place
/// of the one it's started in: `git rev-parse --local-env-vars`.
const NAMES_A_REPOSITORY: [&str; 15] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_CONFIG",
    "GIT_CONFIG_COUNT",
    "GIT_CONFIG_PARAMETERS",
    "GIT_DIR",
    "GIT_GRAFT_FILE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_OBJECT_DIRECTORY",
    "GIT_PREFIX",
    "GIT_REPLACE_REF_BASE",
    "GIT_SHALLOW_FILE",
    "GIT_WORK_TREE",
];

/// Those of `paths`, files under `root`, that git ignores: none that's tracked, and none at all
/// when git can't say. One git answers for all of them, by the names' own bytes: made into
/// text, a name that isn't UTF-8 is another file's, which may be ignored where this one is
/// tracked. It's `root`'s own index that says what's tracked, whichever Cellix was started with.
pub fn ignored(root: &Path, paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut names = Vec::new();
    for path in paths {
        names.extend_from_slice(path.as_os_str().as_encoded_bytes());
        names.push(0);
    }
    let mut command = command(root);
    for name in NAMES_A_REPOSITORY {
        command.env_remove(name);
    }
    command.args(["check-ignore", "-z", "--stdin"]);
    let said = said_by(command, None, Some(names)).unwrap_or_default();
    fields(&said).into_iter().filter_map(path_of).collect()
}

/// Every worktree, each with how many files differ from its HEAD.
pub fn worktrees(root: &Path) -> Vec<Worktree> {
    // A git before 2.36 has no -z here.
    let mut found = worktrees_by_nul(root).unwrap_or_else(|| worktrees_by_line(root));
    for worktree in &mut found {
        worktree.changes = changed_files(&worktree.path).len();
    }
    found
}

fn worktrees_by_nul(root: &Path) -> Option<Vec<Worktree>> {
    let args = ["worktree", "list", "--porcelain", "-z"];
    Some(worktrees_said(&git_bytes(root, &args)?, 0))
}

/// The worktrees as a git without -z lists them. One path with line breaks in it can read as
/// several whole ones, so each is shown only where git says from inside it that it's a worktree
/// of this repository by that very path, with the branch it has there (codex-review).
fn worktrees_by_line(root: &Path) -> Vec<Worktree> {
    let common = |at: &Path| {
        let said = path_said(at, &["rev-parse", "--git-common-dir"])?;
        std::fs::canonicalize(at.join(said)).ok()
    };
    let (Some(output), Some(ours)) = (
        git_bytes(root, &["worktree", "list", "--porcelain"]),
        common(root),
    ) else {
        return Vec::new();
    };
    let mut found: Vec<Worktree> = Vec::new();
    for mut worktree in worktrees_said(&output, b'\n') {
        let at = &worktree.path;
        let top = path_said(at, &["rev-parse", "--show-toplevel"]);
        let own = top.is_some_and(|top| top.as_os_str() == at.as_os_str())
            && common(at).as_ref() == Some(&ours);
        if own && !found.iter().any(|w| w.path == *at) {
            worktree.branch = current_branch(at).unwrap_or_else(|| "detached".to_string());
            found.push(worktree);
        }
    }
    found
}

/// The repository's own checkout: the folder its common git directory is in. From a linked
/// worktree, that's the main one's, and None outside a repository.
pub fn main_checkout(root: &Path) -> Option<PathBuf> {
    let args = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
    let common = path_said(root, &args)?;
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
    let target = path.as_os_str().to_owned();
    if there {
        run_git(root, &["worktree", "add"], &[target, branch.into()])
    } else {
        let args = ["worktree", "add", "-b", branch];
        run_git(root, &args, &[target, "HEAD".into()])
    }
}

/// Takes away the worktree at `path`, leaving its branch. Git refuses one with changes not
/// committed unless `force`.
pub fn remove_worktree(root: &Path, path: &Path, force: bool) -> Result<(), String> {
    let mut args = vec!["worktree", "remove"];
    if force {
        args.push("--force");
    }
    run_git(root, &args, &[path.into()])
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
            let said = git_on(root, &["hash-object", "--"], &[path.into()]);
            said.map(|out| text_of(out).trim().to_string())
        })
        .collect()
}

/// Each file's content as staged, by its object name; None where it isn't in the index
/// (#196).
pub fn staged_contents(root: &Path, paths: &[PathBuf]) -> Vec<Option<String>> {
    let held = look::staged(root).unwrap_or_default();
    // "100644 <object> 0", of the file by that name and none under it.
    let object = |held: &String| held.split(' ').nth(1).map(str::to_string);
    paths.iter().map(|p| held.get(p).and_then(object)).collect()
}

/// How many files are staged.
pub fn staged_count(root: &Path) -> usize {
    git(root, &["diff", "--cached", "--name-only"]).map_or(0, |o| o.lines().count())
}

/// Stages one change by applying a patch to the index, leaving the rest of the file alone.
pub fn stage_patch(root: &Path, path: &Path, patch: &str) -> Result<(), String> {
    let one = [path.to_path_buf()];
    unfiltered(root, path)?;
    look::to_stage(root, &one, "stage it in Source Control")?;
    if !root.join(path).exists() || index_text(root, path).is_empty() {
        // A new file has to be known to the index before a patch can apply to it.
        let _ = git_on(root, &["add", "--intent-to-add", "--"], &[literal(path)]);
    }
    apply_to_index(root, &["--whitespace=nowarn", "--recount"], patch)
}

/// Changes the index by a patch. Git holds the index from before it compares until it's written,
/// and changes nothing where it doesn't hold what the patch goes from.
pub(crate) fn apply_to_index(root: &Path, args: &[&str], patch: &str) -> Result<(), String> {
    let mut child = command(root)
        .args(["apply", "--cached"])
        .args(args)
        .arg("-")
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
    let mut command = command(root);
    command.args(args);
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
pub(crate) fn attributes(root: &Path, path: &Path, staged: bool) -> Option<[Option<String>; 3]> {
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
pub(crate) fn unfiltered(root: &Path, path: &Path) -> Result<(), String> {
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
    git_on(root, &["show"], &[at("HEAD", path)]).map_or_else(String::new, text_of)
}

/// "abc1234 Author: summary" for a 1-based line.
pub fn blame_line(root: &Path, path: &Path, line: usize) -> Option<String> {
    let range = format!("{line},{line}");
    let args = ["blame", "--porcelain", "-L", &range, "--"];
    let output = git_on(root, &args, &[path.into()]).map(text_of)?;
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

    /// A program that stops reading what it's given before the end hasn't done what it was
    /// asked, though it says it has: a checkpoint's `git add` would have left names out, and
    /// Undo would remove those files (codex-review on #397).
    #[cfg(unix)]
    #[test]
    fn a_git_that_leaves_names_unread_has_failed_whatever_it_says() {
        // More than a pipe holds, so what isn't read can't be written.
        let names = "a name\0".repeat(200_000).into_bytes();
        let said = |script: &str| {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", script]);
            said_by(command, None, Some(names.clone()))
        };
        assert_eq!(said("exec <&-; echo done"), None);
        assert_eq!(said("head -c 10 > /dev/null; echo done"), None);
        assert_eq!(said("cat > /dev/null; echo done").unwrap(), b"done\n");
        let whole = said("cat").unwrap();
        assert!(whole == names, "{} of {} bytes", whole.len(), names.len());
    }

    /// Waits for a file a stand-in writes, and gives what's in it.
    #[cfg(unix)]
    fn written(at: &Path) -> String {
        let began = std::time::Instant::now();
        loop {
            let said = fs::read_to_string(at).unwrap_or_default();
            if said.ends_with('\n') {
                return said.trim().to_string();
            }
            assert!(began.elapsed().as_secs() < 30, "{at:?} never came");
            std::thread::sleep(LOOK);
        }
    }

    /// Whether a process still runs: one that has ended may wait to be reaped.
    #[cfg(unix)]
    fn runs(pid: &str) -> bool {
        let said = Command::new("ps").args(["-o", "stat=", "-p", pid]).output();
        let said = text_of(said.unwrap().stdout);
        !said.trim().is_empty() && !said.trim().starts_with('Z')
    }

    #[cfg(unix)]
    fn ends(pid: &str) {
        let began = std::time::Instant::now();
        while runs(pid) {
            assert!(began.elapsed().as_secs() < 10, "{pid} runs on");
            std::thread::sleep(LOOK);
        }
    }

    /// Runs `script` as a git on a thread of its own, where the `Stop` can end it.
    #[cfg(unix)]
    fn at_work(script: String) -> (Stop, std::sync::mpsc::Receiver<Option<Vec<u8>>>) {
        let stop = Stop::default();
        let (done, answer) = std::sync::mpsc::channel();
        let under = stop.clone();
        std::thread::spawn(move || {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", &script]);
            let _ = done.send(under.over(|| said_by(command, None, None)));
        });
        (stop, answer)
    }

    /// A git that closes its output and works on is waited for though the look at it fails: taken
    /// for ended, it ran on with nobody to end it (codex-review on #397).
    #[cfg(unix)]
    #[test]
    fn a_git_is_waited_for_though_the_look_at_it_fails() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("done");
        let mut command = Command::new("/bin/sh");
        let script = format!("exec >&-; sleep 1; echo > {}", at.display());
        command.args(["-c", &script]);
        BLIND.set(true);
        let said = said_by(command, None, None);
        BLIND.set(false);
        assert!(at.exists(), "it wasn't waited for");
        assert_eq!(said, Some(Vec::new()));
    }

    /// With the system out of threads for either of its pipes, a git is ended and reaped, and
    /// gives nothing: the panic left it running, and a prompt went as if it were done
    /// (codex-review on #397).
    #[cfg(unix)]
    #[test]
    fn a_git_with_nobody_at_a_pipe_is_ended() {
        for refused in ["git-write", "git-read"] {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", "cat > /dev/null; echo done; exec sleep 60"]);
            let began = std::time::Instant::now();
            REFUSED.set(refused);
            let said = said_by(command, None, Some(b"a name".to_vec()));
            REFUSED.set("");
            assert_eq!(said, None, "{refused}");
            assert!(began.elapsed().as_secs() < 20, "{refused}: waited for it");
        }
    }

    /// Stopping is said at once, though the lock gits are started and signalled under is held,
    /// as by one stuck starting: a window says it, and would hang with it (codex-review on #397).
    /// The work's git ends as soon as that lock is free.
    #[cfg(unix)]
    #[test]
    fn stopping_waits_for_no_lock() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("pid");
        let (stop, answer) = at_work(format!("echo $$ > {}; sleep 60", at.display()));
        let pid = written(&at);
        let held = running();
        let (said, heard) = std::sync::mpsc::channel();
        let asking = stop.clone();
        std::thread::spawn(move || {
            asking.stop();
            let _ = said.send(());
        });
        let at_once = heard.recv_timeout(std::time::Duration::from_secs(5));
        let still = answer.try_recv();
        drop(held);
        assert!(at_once.is_ok(), "it waited for the lock");
        assert!(still.is_err(), "reaped without the lock");
        let ended = answer.recv_timeout(std::time::Duration::from_secs(10));
        assert_eq!(ended.expect("it never ended"), None);
        ends(&pid);
    }

    /// A git that ends well and leaves a child of its group holding its output is waited for,
    /// and can still be ended with that child, one that won't be asked: reaped first, its
    /// group was out of reach and the wait had no end (codex-review on #397).
    #[cfg(unix)]
    #[test]
    fn a_child_left_holding_gits_output_is_ended_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("pid");
        let script = format!(
            "/bin/sh -c 'trap \"\" TERM; echo $$ > {}; while :; do sleep 1; done' & exit 0",
            at.display()
        );
        let (stop, answer) = at_work(script.clone());
        let pid = written(&at);
        let waits = answer.recv_timeout(std::time::Duration::from_millis(300));
        assert!(waits.is_err(), "its output isn't whole yet");
        stop.stop();
        answer
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the wait has no end");
        ends(&pid);
        // The same past a time limit, which gives nothing.
        fs::remove_file(&at).unwrap();
        let mut command = Command::new("/bin/sh");
        command.args(["-c", &script]);
        let most = std::time::Duration::from_secs(5);
        assert_eq!(said_by(command, Some(most), None), None);
        ends(&written(&at));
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

    /// Discard of a file's unstaged change, asked of what git lists now and answered at once.
    pub(crate) fn throw_away(root: &Path, path: &Path, untracked: bool) -> Result<(), String> {
        let code = if untracked { '?' } else { 'M' };
        let listed = status_entries(root).into_iter().find(|e| e.path == path);
        let entry = listed.unwrap_or(Entry {
            path: path.to_path_buf(),
            index: if untracked { '?' } else { ' ' },
            worktree: code,
            old: None,
            carried: true,
        });
        assert_eq!(entry.is_untracked(), untracked, "{entry:?}");
        look::discard(root, &look::ask_discard(root, &entry)?).map_err(|not| not.why)
    }

    /// Keep on a file whose name ends as a patch's own times do stages that file, and not the
    /// one whose name is what stands before it (codex-review).
    #[test]
    fn a_kept_change_of_a_name_that_ends_in_a_time_is_of_that_file() {
        // Windows has no colons in a name.
        let long = if cfg!(windows) {
            "f 2026-01-02"
        } else {
            "f 2026-01-02 03:04:05 +0000"
        };
        for folder in ["", "sub"] {
            let dir = repo();
            let root = dir.path().join(folder);
            fs::create_dir_all(&root).unwrap();
            for name in ["f", long] {
                fs::write(root.join(name), "one\n").unwrap();
            }
            git(dir.path(), &["add", "-A", "."]).unwrap();
            git(dir.path(), &["commit", "-q", "-m", "both"]).unwrap();
            fs::write(root.join(long), "two\n").unwrap();
            let diff = crate::file_diff("one\n", "two\n");
            let patch = crate::hunk_patch(Path::new(long), "one\n", "two\n", &diff.hunks[0]);
            stage_patch(&root, Path::new(long), &patch).unwrap();
            assert_eq!(staged_names(&root), [Path::new(long)]);
            assert_eq!(index_text(&root, Path::new(long)), "two\n");
            assert_eq!(index_text(&root, Path::new("f")), "one\n");
        }
    }

    /// A name that's no text is shown by its bytes where it can't be a path, so it never reads
    /// as another file's, one with U+FFFD in it included, which is a name as any other.
    #[test]
    fn a_name_that_is_no_text_is_shown_by_its_bytes() {
        assert_eq!(shown(b"lost\xff"), "lost<FF>");
        assert_eq!(shown(b"a\xc3b\xfe\xff.txt"), "a<C3>b<FE><FF>.txt");
        let real = "lost\u{fffd}";
        assert_eq!(shown(real.as_bytes()), real);
        assert_eq!(named(real.as_bytes()), (PathBuf::from(real), true));
        let dir = repo();
        fs::write(dir.path().join(real), "x\n").unwrap();
        let entries = status_entries(dir.path());
        assert!(entries[0].carried);
        stage(dir.path(), &entries[0].files(false)).unwrap();
        assert_eq!(staged_names(dir.path()), [Path::new(real)]);
    }

    /// Without -z, a path with a line break in it is left out, whatever stands after the break:
    /// never cut into the path of another folder.
    #[test]
    fn a_worktree_path_cut_at_a_line_break_is_left_out() {
        let main = "worktree /main\nHEAD 11\nbranch refs/heads/main\n\n";
        let last = "worktree /last\nHEAD 33\ndetached\nlocked for now\n\n";
        for odd in [
            "/a\nb",
            "/a\nHEAD 9\nbranch refs/heads/x",
            "/a\n\nworktree /b",
            "/a\nbare",
            "/a\n",
        ] {
            let said = format!("{main}{last}worktree {odd}\nHEAD 22\nbranch refs/heads/odd\n\n");
            let found = worktrees_said(said.as_bytes(), b'\n');
            let paths: Vec<_> = found.iter().map(|w| w.path.to_str().unwrap()).collect();
            assert_eq!(paths, ["/main", "/last"], "{odd:?}");
            let said = said
                .replace('\n', "\0")
                .replace(&odd.replace('\n', "\0"), odd);
            let found = worktrees_said(said.as_bytes(), 0);
            assert_eq!(found.len(), 3, "{odd:?}");
            assert_eq!(
                (&*found[2].branch, found[2].path.to_str()),
                ("odd", Some(odd))
            );
        }
    }

    /// Without -z, one path can hold what reads as two whole worktrees. Neither is listed, be
    /// they folders, or another repository's; the ones that are this one's are, by their branch.
    #[cfg_attr(windows, ignore = "Windows has no such names")]
    #[test]
    fn a_worktree_path_that_reads_as_two_is_left_out_without_nul() {
        let dir = repo();
        let at = tempfile::tempdir().unwrap();
        let at = fs::canonicalize(at.path()).unwrap();
        let (a, b, real) = (at.join("a"), at.join("b"), at.join("real"));
        let odd = format!("{}\nbare\n\nworktree {}", a.display(), b.display());
        add_worktree(dir.path(), "real", &real).unwrap();
        add_worktree(dir.path(), "odd", Path::new(&odd)).unwrap();
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        git(&b, &["init", "-q"]).unwrap();
        let said = git_bytes(dir.path(), &["worktree", "list", "--porcelain"]).unwrap();
        let read = worktrees_said(&said, b'\n');
        assert!(read.iter().any(|w| w.path == a) && read.iter().any(|w| w.path == b));
        let own = fs::canonicalize(dir.path()).unwrap();
        let listed = |found: Vec<Worktree>| -> Vec<_> {
            (found.into_iter()).map(|w| (w.path, w.branch)).collect()
        };
        let main = current_branch(dir.path()).unwrap();
        let expected = [(own, main), (real.clone(), "real".to_string())];
        assert_eq!(listed(worktrees_by_line(dir.path())), expected);
        // In a worktree of its own too, where git names the common folder another way.
        assert_eq!(listed(worktrees_by_line(&real)), expected);
        // One of the pieces is a worktree: it's listed once, by the branch it has itself.
        fs::remove_dir_all(&b).unwrap();
        add_worktree(dir.path(), "b", &b).unwrap();
        let found = listed(worktrees_by_line(dir.path()));
        assert_eq!(found.iter().filter(|w| w.0 == b).count(), 1);
        assert!(found.contains(&(b, "b".to_string())), "{found:?}");
    }

    /// A worktree in a folder with a line break in its name is one worktree, by that name.
    #[cfg_attr(windows, ignore = "Windows has no such names")]
    #[test]
    fn a_worktree_in_a_folder_with_a_line_break_is_listed_by_its_name() {
        let dir = repo();
        let at = tempfile::tempdir().unwrap();
        let at = fs::canonicalize(at.path())
            .unwrap()
            .join("a\nbranch refs/heads/b");
        add_worktree(dir.path(), "other", &at).unwrap();
        let found = worktrees(dir.path());
        assert_eq!(found.len(), 2);
        assert_eq!((&found[1].path, &*found[1].branch), (&at, "other"));
    }

    /// Names git would read as a pattern, or as from the top, each beside one it would take in.
    const PATTERNS: [(&str, &str); 5] = [
        ("page[1].txt", "page1.txt"),
        ("a*b", "axb"),
        (":(top)x", "x"),
        ("!y", "y"),
        (":z", "z"),
    ];

    /// What's staged under `root`, by name.
    fn staged_names(root: &Path) -> Vec<PathBuf> {
        let args = ["diff", "--cached", "--name-only", "--relative", "-z"];
        let out = git_bytes(root, &args).unwrap();
        fields(&out)
            .into_iter()
            .map(|name| path_of(name).unwrap())
            .collect()
    }

    /// Stage, Unstage and Discard, on a tracked file and a new one, at the top and in a folder,
    /// act on the file named and never on another its name would match as a pattern (#275).
    #[test]
    fn a_name_git_reads_as_a_pattern_is_that_file_alone() {
        for (odd, plain) in PATTERNS {
            for tracked in [true, false] {
                for folder in ["", "sub"] {
                    let dir = repo();
                    let root = dir.path().join(folder);
                    fs::create_dir_all(&root).unwrap();
                    // At the top too, where ":(top)x" from the folder would reach.
                    let files = [root.join(odd), root.join(plain), dir.path().join(plain)];
                    if fs::write(&files[0], "was\n").is_err() {
                        // Windows has no such name.
                        continue;
                    }
                    let write = |text: &str| files.iter().for_each(|f| fs::write(f, text).unwrap());
                    write("was\n");
                    if tracked {
                        git(dir.path(), &["add", "-A", "."]).unwrap();
                        git(dir.path(), &["commit", "-q", "-m", "all"]).unwrap();
                        write("now\n");
                    }
                    let one = [PathBuf::from(odd)];
                    stage(&root, &one).unwrap();
                    assert_eq!(staged_names(&root), one, "{odd} {tracked} {folder}");
                    assert_eq!(contents(&root, &one), staged_contents(&root, &one));
                    git(dir.path(), &["add", "-A", "."]).unwrap();
                    let all = staged_names(dir.path()).len();
                    unstage(&root, &one).unwrap();
                    assert!(!staged_names(&root).contains(&one[0]));
                    assert_eq!(staged_names(dir.path()).len(), all - 1, "{odd}");
                    git(dir.path(), &["reset", "-q", "HEAD"]).unwrap();
                    throw_away(&root, &one[0], !tracked).unwrap();
                    let left = fs::read_to_string(&files[0]).ok();
                    assert_eq!(left.as_deref(), tracked.then_some("was\n"));
                    for file in &files[1..] {
                        let text = fs::read_to_string(file).unwrap();
                        assert_eq!(text, if tracked { "now\n" } else { "was\n" });
                    }
                }
            }
        }
    }

    /// On no files there's nothing to do: git takes no names for every file there is.
    #[test]
    fn staging_no_files_stages_none() {
        let dir = repo();
        fs::write(dir.path().join("kept.txt"), "two\n").unwrap();
        stage(dir.path(), &[]).unwrap();
        assert!(staged_names(dir.path()).is_empty());
        stage(dir.path(), &["kept.txt".into()]).unwrap();
        unstage(dir.path(), &[]).unwrap();
        assert_eq!(staged_names(dir.path()), [Path::new("kept.txt")]);
    }

    /// Each command is given a name in the form it reads, a pattern's or a plain path's: what it
    /// says is of that file, and not of one its name would match, nor of none.
    #[test]
    fn every_git_command_reads_the_name_it_is_given() {
        for (odd, plain) in PATTERNS {
            let dir = repo();
            let root = dir.path().join("sub");
            fs::create_dir(&root).unwrap();
            if fs::write(root.join(odd), "odd\n").is_err() {
                continue;
            }
            let commit = |message: &str| {
                git(dir.path(), &["add", "-A", "."]).unwrap();
                git(dir.path(), &["commit", "-q", "-m", message]).unwrap();
            };
            commit("the odd one");
            fs::write(root.join(plain), "plain\n").unwrap();
            fs::write(dir.path().join(plain), "top\n").unwrap();
            commit("the plain ones");
            let path = Path::new(odd);
            assert_eq!(head_text(&root, path), "odd\n");
            assert_eq!(index_text(&root, path), "odd\n");
            assert_eq!(crate::text_at(&root, "HEAD", path), "odd\n");
            let blamed = blame_line(&root, path, 1).unwrap();
            assert!(blamed.ends_with("the odd one"), "{blamed}");
            let history = crate::file_history(&root, path, 9);
            let subjects: Vec<&str> = history.iter().map(|c| c.summary.as_str()).collect();
            assert_eq!(subjects, ["the odd one"]);
            // Asked by another form of its name, git would say no filter is on it.
            let quoted: String = odd
                .chars()
                .map(|c| if "[]*!:()".contains(c) { '?' } else { c })
                .collect();
            let set = format!("{quoted} filter=redact\n");
            fs::write(dir.path().join(".gitattributes"), set).unwrap();
            let filter = attributes(&root, path, false).unwrap()[0].clone();
            assert_eq!(filter.as_deref(), Some("redact"), "{odd}");
            fs::write(root.join(odd), "odd\nand more\n").unwrap();
            let refused = stage_patch(&root, path, "").unwrap_err();
            assert!(
                refused.contains("attributes for this file differ"),
                "{refused}"
            );
        }
    }

    /// Git's own settings on how names are read are off for what Cellix runs: with one of them a
    /// name marked as literal is no file's.
    #[test]
    fn settings_on_how_git_reads_names_are_left_out() {
        let dir = repo();
        let command = command(dir.path());
        let off: Vec<&OsStr> = (command.get_envs())
            .filter_map(|(name, value)| value.is_none().then_some(name))
            .collect();
        for setting in READS_NAMES_BY {
            assert!(off.contains(&OsStr::new(setting)), "{setting}");
        }
        let mut set = super::command(dir.path());
        set.env(READS_NAMES_BY[0], "1").args(["ls-files", "--"]);
        let said = set.arg(literal(Path::new("kept.txt"))).output().unwrap();
        assert!(said.stdout.is_empty(), "or there'd be no need to");
    }

    /// A rename git sees only on disk names the old file after the new one too: that's no entry
    /// of its own. With a space third in it, it read as one, of a file that isn't there.
    #[test]
    fn a_rename_on_disk_alone_is_one_entry() {
        let dir = repo();
        let root = dir.path();
        fs::write(root.join("zz.txt"), "new\n").unwrap();
        fs::write(
            root.join("my notes.txt"),
            "a line to know it by\nand another\n",
        )
        .unwrap();
        git(root, &["add", "my notes.txt"]).unwrap();
        git(root, &["commit", "-q", "-m", "notes"]).unwrap();
        fs::rename(root.join("my notes.txt"), root.join("moved.txt")).unwrap();
        git(root, &["add", "--intent-to-add", "moved.txt"]).unwrap();
        let entries = status_entries(root);
        let said: Vec<_> = (entries.iter())
            .map(|e| (e.index, e.worktree, e.path.to_str().unwrap()))
            .collect();
        assert_eq!(said, [(' ', 'R', "moved.txt"), ('?', '?', "zz.txt")]);
        assert_eq!(changed_files(root).len(), 2);
    }

    /// What git says of its files is read whole or not at all: a file passed over would be
    /// committed by a merge, or thrown away, unsaid.
    #[test]
    fn a_status_that_cant_be_read_whole_is_no_status() {
        let read = |out: &str| {
            let files = parse_status(out.as_bytes())?;
            let named = |file: Status| {
                let old = file.old.map(|old| format!(" from {}", text_of(old)));
                let (x, y, name) = (file.index, file.worktree, text_of(file.name));
                format!("{x}{y} {name}{}", old.unwrap_or_default())
            };
            Some(files.into_iter().map(named).collect::<Vec<_>>())
        };
        assert_eq!(read(""), Some(vec![]));
        for old in ["a", "ab", "a.c", "?? a", "M  other.txt"] {
            for code in ["R ", " R", "C ", " C"] {
                let said = format!("{code} new\0{old}\0?? big.bin\0");
                let files = vec![format!("{code} new from {old}"), "?? big.bin".into()];
                assert_eq!(read(&said), Some(files), "{said:?}");
            }
        }
        for said in [
            "M", "M \0", "M  \0", "a\0", "R  new\0", "?? cut", "\0?? a\0",
        ] {
            assert_eq!(read(said), None, "{said:?}");
        }
    }

    /// In a folder under the repository's top each file is named from there, not as the top's
    /// file of that name, with both names of a rename; one that came from outside is new (#275).
    #[test]
    fn a_folder_under_the_top_lists_its_files_by_their_names_there() {
        let dir = repo();
        let sub = dir.path().join("sub");
        fs::create_dir_all(sub.join("sub")).unwrap();
        for at in ["", "sub", "sub/sub"] {
            fs::write(
                dir.path().join(at).join("f \u{f6}.txt"),
                format!("{at}\nline\n"),
            )
            .unwrap();
        }
        fs::write(sub.join("old"), "a line to know it by\nand another\n").unwrap();
        git(dir.path(), &["add", "-A"]).unwrap();
        git(dir.path(), &["commit", "-q", "-m", "all"]).unwrap();
        for at in ["", "sub", "sub/sub"] {
            fs::write(dir.path().join(at).join("f \u{f6}.txt"), "now\n").unwrap();
        }
        git(dir.path(), &["mv", "sub/old", "sub/new"]).unwrap();
        let entries = status_entries(&sub);
        let paths: Vec<_> = entries.iter().map(|e| e.path.to_str().unwrap()).collect();
        assert_eq!(paths, ["f \u{f6}.txt", "new", "sub/f \u{f6}.txt"]);
        assert_eq!(entries[1].renamed_from(true), Some(Path::new("old")));
        stage(&sub, &entries[0].files(false)).unwrap();
        assert_eq!(
            index_text(dir.path(), Path::new("sub/f \u{f6}.txt")),
            "now\n"
        );
        assert_eq!(
            index_text(dir.path(), Path::new("f \u{f6}.txt")),
            "\nline\n"
        );
        let file = |old: &str| Status {
            index: 'R',
            worktree: ' ',
            name: b"sub/new".to_vec(),
            old: Some(old.into()),
        };
        let found = from_folder(
            vec![file("sub/old"), file("old"), file("subs/old")],
            b"sub/",
        );
        let said: Vec<_> = found.iter().map(|f| (f.index, f.old.as_deref())).collect();
        assert_eq!(said, [('R', Some(&b"old"[..])), ('A', None), ('A', None)]);
    }

    /// Spaces, tabs and line breaks are part of a name, wherever they stand in it.
    #[test]
    fn a_name_keeps_its_spaces_and_line_breaks() {
        let dir = repo();
        let root = dir.path();
        let mut made = Vec::new();
        for name in [" first", "last ", "a\tb", "a\nb", "\n"] {
            // Windows has no such names.
            if fs::write(root.join(name), "x\n").is_ok() && root.join(name).is_file() {
                made.push(PathBuf::from(name));
            }
        }
        made.sort();
        let listed = || {
            let mut names: Vec<_> = status_entries(root).into_iter().map(|e| e.path).collect();
            names.sort();
            names
        };
        assert_eq!(listed(), made);
        stage(root, &made).unwrap();
        assert_eq!(staged_names(root), made);
        for name in &made {
            assert_eq!(index_text(root, name), "x\n");
            // Kept by a patch as well, which names it in quotes.
            fs::write(root.join(name), "x\ny\n").unwrap();
            let diff = crate::file_diff("x\n", "x\ny\n");
            let patch = crate::hunk_patch(name, "x\n", "x\ny\n", &diff.hunks[0]);
            stage_patch(root, name, &patch).unwrap();
            assert_eq!(index_text(root, name), "x\ny\n", "{name:?}");
        }
        unstage(root, &made).unwrap();
        made.iter()
            .for_each(|name| throw_away(root, name, true).unwrap());
        assert!(listed().is_empty());
    }

    /// Two names that differ only in a byte that's no text are two files, each acted on alone.
    #[cfg(target_os = "linux")]
    #[test]
    fn names_that_differ_in_a_byte_that_is_no_text_are_two_files() {
        for tracked in [true, false] {
            let dir = repo();
            let root = dir.path();
            let [one, other] = [&b"a\xff"[..], b"a\xfe"].map(|name| path_of(name).unwrap());
            fs::write(root.join(&one), "one\n").unwrap();
            fs::write(root.join(&other), "other\n").unwrap();
            if tracked {
                git(root, &["add", "-A"]).unwrap();
                git(root, &["commit", "-q", "-m", "both"]).unwrap();
                fs::write(root.join(&one), "one, now\n").unwrap();
                fs::write(root.join(&other), "other, now\n").unwrap();
            }
            let both = status_entries(root);
            assert!(both.iter().all(|e| e.carried) && both.len() == 2);
            let one = [one];
            stage(root, &one).unwrap();
            assert_eq!(staged_names(root), one);
            assert_eq!(
                index_text(root, &one[0]),
                fs::read_to_string(root.join(&one[0])).unwrap()
            );
            stage(root, std::slice::from_ref(&other)).unwrap();
            unstage(root, &one).unwrap();
            assert_eq!(staged_names(root), std::slice::from_ref(&other));
            unstage(root, std::slice::from_ref(&other)).unwrap();
            throw_away(root, &one[0], !tracked).unwrap();
            assert_eq!(status_entries(root).len(), 1);
            let left = fs::read_to_string(root.join(&other)).unwrap();
            assert_eq!(left, if tracked { "other, now\n" } else { "other\n" });
        }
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
