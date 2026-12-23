//! Keeps what runs in the side pane alive without Cellix. Each program runs under a small
//! process of its own, which owns the PTY and a Unix socket and remembers recent output, so
//! Cellix can quit, or an SSH connection drop, and the next Cellix finds it still running.
//!
//! That's Unix only. On Windows there's no host yet: `start` says so, Cellix runs the program
//! itself over ConPTY, and it ends when Cellix does.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[cfg(unix)]
mod host;
pub use host::{
    Held, Keys, bring_back, keep_to_resume, launched, left_running, serve, start, start_within,
    stopped,
};
#[cfg(unix)]
pub use host::{UNREAD, left_by_earlier, said_earlier, start_named, start_named_within};

/// The name of a running program, as the system has it (`cargo`, `node`, `vim`), for a tab
/// to be called while it's in front of a shell. Linux and macOS say; elsewhere it's not known.
#[cfg(target_os = "linux")]
pub fn program_name(pid: u32) -> Option<String> {
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    Some(name.trim_end().to_string()).filter(|name| !name.is_empty())
}

#[cfg(target_os = "macos")]
pub fn program_name(pid: u32) -> Option<String> {
    let mut buffer = [0u8; 256];
    let pid = libc::c_int::try_from(pid).ok()?;
    // SAFETY: proc_name writes at most the buffer's length into it, and says how much it did.
    let length = unsafe { libc::proc_name(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    let length = usize::try_from(length).ok().filter(|length| *length > 0)?;
    Some(String::from_utf8_lossy(&buffer[..length]).into_owned())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn program_name(_pid: u32) -> Option<String> {
    None
}

/// The process group in front of the terminal `pid` runs in, the one its keys go to, by its
/// leader's number: what a held shell runs at its prompt, read from the shell's own process,
/// so a host of any version can be asked. None where the system doesn't say.
#[cfg(target_os = "linux")]
pub fn front_group(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // `pid (name) state ppid pgrp session tty_nr tpgid ...`, and the name can hold brackets.
    let (_, rest) = stat.rsplit_once(')')?;
    let group: i64 = rest.split_whitespace().nth(5)?.parse().ok()?;
    u32::try_from(group).ok().filter(|group| *group > 0)
}

#[cfg(target_os = "macos")]
pub fn front_group(pid: u32) -> Option<u32> {
    let pid = libc::c_int::try_from(pid).ok()?;
    // SAFETY: an all-zero proc_bsdinfo is a valid value of it, and proc_pidinfo writes at most
    // the size it's given into it, saying how much it did.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let into = (&raw mut info).cast();
    let read = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, into, size) };
    (read == size && info.e_tpgid > 0).then_some(info.e_tpgid)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn front_group(_pid: u32) -> Option<u32> {
    None
}

/// The process that started `pid`, where the system says.
#[cfg(target_os = "linux")]
pub fn parent_of(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // `pid (name) state ppid ...`, and the name can hold brackets.
    let (_, rest) = stat.rsplit_once(')')?;
    rest.split_whitespace().nth(1)?.parse().ok()
}

#[cfg(target_os = "macos")]
pub fn parent_of(pid: u32) -> Option<u32> {
    let pid = libc::c_int::try_from(pid).ok()?;
    // SAFETY: as `front_group`'s.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let into = (&raw mut info).cast();
    let read = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, into, size) };
    (read == size).then_some(info.pbi_ppid)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn parent_of(_pid: u32) -> Option<u32> {
    None
}

/// The folder process `pid` is in now, where the system says: where an agent that moved into
/// a worktree, or a shell after `cd`, names its files from.
#[cfg(target_os = "linux")]
pub fn folder_of_process(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

#[cfg(target_os = "macos")]
pub fn folder_of_process(pid: u32) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let pid = libc::c_int::try_from(pid).ok()?;
    // SAFETY: an all-zero proc_vnodepathinfo is a valid value of it, and proc_pidinfo writes
    // at most the size it's given into it, saying how much it did.
    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
    let into = (&raw mut info).cast();
    let read = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDVNODEPATHINFO, 0, into, size) };
    if read != size {
        return None;
    }
    // The path is one run of chars, ended by a zero, kept as rows of 32 for old compilers.
    let bytes: Vec<u8> = (info.pvi_cdir.vip_path.iter().flatten())
        .map(|c| *c as u8)
        .take_while(|b| *b != 0)
        .collect();
    (!bytes.is_empty()).then(|| PathBuf::from(std::ffi::OsStr::from_bytes(&bytes)))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn folder_of_process(_pid: u32) -> Option<PathBuf> {
    None
}

/// The user process `pid` runs as, where the system says.
#[cfg(target_os = "linux")]
pub fn owner_of(pid: u32) -> Option<u32> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(format!("/proc/{pid}"))
        .ok()
        .map(|m| m.uid())
}

#[cfg(target_os = "macos")]
pub fn owner_of(pid: u32) -> Option<u32> {
    let pid = libc::c_int::try_from(pid).ok()?;
    // SAFETY: as `front_group`'s.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let into = (&raw mut info).cast();
    let read = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, into, size) };
    (read == size).then_some(info.pbi_uid)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn owner_of(_pid: u32) -> Option<u32> {
    None
}

/// When process `pid` started, in the system's own units: what tells it from a process that
/// took its number after it ended.
#[cfg(target_os = "linux")]
pub fn started_of(pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // `pid (name) state ppid ...`, the name can hold brackets: its start time is the 22nd
    // field, the 20th after the name.
    let (_, rest) = stat.rsplit_once(')')?;
    rest.split_whitespace().nth(19)?.parse().ok()
}

#[cfg(target_os = "macos")]
pub fn started_of(pid: u32) -> Option<u64> {
    let pid = libc::c_int::try_from(pid).ok()?;
    // SAFETY: as `front_group`'s.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let into = (&raw mut info).cast();
    let read = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, into, size) };
    (read == size).then(|| info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn started_of(_pid: u32) -> Option<u64> {
    None
}

/// The program file process `pid` runs, where the system says. On Linux one an upgrade has
/// since taken away ends in " (deleted)".
#[cfg(target_os = "linux")]
pub fn program_of(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/exe")).ok()
}

#[cfg(target_os = "macos")]
pub fn program_of(pid: u32) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let pid = libc::c_int::try_from(pid).ok()?;
    let mut path = vec![0u8; 4096];
    // SAFETY: proc_pidpath writes at most the buffer's length into it, saying how much it did.
    let read = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
    let read = usize::try_from(read).ok().filter(|n| *n > 0)?;
    Some(PathBuf::from(std::ffi::OsStr::from_bytes(&path[..read])))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn program_of(_pid: u32) -> Option<PathBuf> {
    None
}

/// Where a held program's output goes: a channel, or a session's feed, which wakes Cellix's
/// loop as it comes (`wake.rs`).
pub trait Sink: Send + 'static {
    /// Passes a chunk on. Says whether anything is still there to take it.
    fn put(&self, bytes: Vec<u8>) -> bool;
}

impl Sink for std::sync::mpsc::Sender<Vec<u8>> {
    fn put(&self, bytes: Vec<u8>) -> bool {
        self.send(bytes).is_ok()
    }
}

impl Sink for crate::wake::Feed {
    fn put(&self, bytes: Vec<u8>) -> bool {
        self.send(bytes)
    }
}

/// What a held program is told about where it's held: the host's socket.
pub const HELD_VAR: &str = cellix_agent::hook::HELD_VAR;
/// The folder, among a project's sessions, for those that stopped without finishing.
#[cfg(unix)]
const STOPPED: &str = "stopped";
/// Beside a stopped session's job, when it was stopped by quitting Cellix rather than by the
/// machine or its host going.
#[cfg(unix)]
const QUIT: &str = "quit";

/// A session whose host died without finishing, as when the machine restarted.
#[derive(Clone, Debug)]
pub struct Stopped {
    pub job: Job,
    /// What it last showed.
    pub output: Vec<u8>,
    /// The agent's own session, if its hooks said, which is what resumes it.
    pub agent: Option<cellix_agent::hook::Resumable>,
    /// When it last showed anything, which is about when it stopped.
    pub ended: Option<std::time::SystemTime>,
    /// When its host started it.
    pub started: Option<std::time::SystemTime>,
    /// Whether it was stopped by Stop and Quit, kept to be resumed, rather than by the machine
    /// or its host going.
    pub by_quit: bool,
    /// Its job on disk, which names the rest.
    notes: PathBuf,
}

impl Stopped {
    /// What names it among the sessions here: its job's file, which its host's socket was
    /// named after.
    pub fn key(&self) -> Option<String> {
        Some(self.notes.file_stem()?.to_string_lossy().into_owned())
    }

    /// Whether the machine has started since it stopped, so the restart is what stopped it.
    pub fn by_restart(&self) -> bool {
        matches!((self.ended, booted_at()), (Some(ended), Some(booted)) if ended <= booted)
    }

    /// Keeps word of the agent's own session beside it, once Cellix has found which it was,
    /// so it's offered to resume from here on as if the agent's hooks had said.
    pub fn remember_agent(&mut self, word: cellix_agent::hook::Resumable) {
        if let Ok(json) = serde_json::to_vec(&word) {
            let _ = std::fs::write(self.notes.with_extension("agent"), json);
        }
        self.agent = Some(word);
    }

    /// Forgets it, once it has been resumed, started fresh or closed.
    pub fn forget(&self) {
        for extension in ["json", "log", "agent", "pid", "quit", "test"] {
            let _ = std::fs::remove_file(self.notes.with_extension(extension));
        }
    }
}

/// What a host is told to run, kept beside its socket.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Job {
    pub name: String,
    pub argv: Vec<String>,
    pub env: Vec<String>,
    pub folder: PathBuf,
    pub size: (u16, u16),
    pub pixels: (u16, u16),
    /// What other agents know it by, so it's known again by the next Cellix.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<Member>,
}

/// How a session stands among the agents of its workspace: the name they reach it by, what
/// kind of program it is, and which agent started it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub name: String,
    /// `claude`, `codex`, `gemini`, or `command` for anything else.
    pub kind: String,
    /// The agent that started it, by name. Its children end with it unless `outlive`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default)]
    pub outlive: bool,
    /// Where it really runs, when that's another machine: this tab only shows it, over SSH.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub away: Option<Away>,
}

/// An agent running on another of the person's machines, which a tab here shows over SSH: the
/// machine as the person named it, how SSH reaches it, and where the agent's host is there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Away {
    pub machine: String,
    pub destination: String,
    /// The project's folder there, whole.
    pub folder: String,
    /// Its host's socket there.
    pub socket: String,
    /// The checkpoint taken there before the agent began, which its changes are read against.
    pub base: String,
    /// `claude`, `codex` or `gemini`.
    pub program: String,
}

/// The job kept beside a host's socket, which says what it runs and how it stands.
pub fn job_beside(socket: &Path) -> Option<Job> {
    // Read without waiting, as a FIFO there would have it (noend final review, 8).
    #[cfg(unix)]
    let notes = host::read_plain(&socket.with_extension("json"), 1 << 20).ok()?;
    #[cfg(not(unix))]
    let notes = std::fs::read(socket.with_extension("json")).ok()?;
    serde_json::from_slice(&notes).ok()
}

/// Cellix's own program, to start a session's host or a folder's broker with: the file this
/// process runs from, while it's there. An upgrade can take that file away from a broker or a
/// window that runs on, since a folder's broker lives as long as anything it started does:
/// Homebrew removes the old version's folder, and an install over it replaces the file. Linux
/// then names the file with " (deleted)" after its path, and macOS by the path it had, so a
/// host started from it never starts. Then it's the file at that path now, or else `cellix`
/// as PATH finds it.
pub fn own_program() -> std::io::Result<PathBuf> {
    let running = std::env::current_exe()?;
    own_program_from(running, &std::env::var_os("PATH").unwrap_or_default())
}

/// `own_program`, for the path this process runs from and the PATH it has.
pub fn own_program_from(running: PathBuf, path: &std::ffi::OsStr) -> std::io::Result<PathBuf> {
    if running.is_file() {
        return Ok(running);
    }
    let text = running.to_string_lossy();
    let named = PathBuf::from(text.strip_suffix(" (deleted)").unwrap_or(&text));
    if named.is_file() {
        return Ok(named);
    }
    let name = named
        .file_name()
        .map_or_else(|| "cellix".into(), |name| name.to_os_string());
    let found = std::env::split_paths(path)
        .filter(|folder| !folder.as_os_str().is_empty())
        .map(|folder| folder.join(&name))
        .find(|candidate| candidate.is_file());
    found.ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!(
                "Cellix's own program, {}, is gone, as after an upgrade, and no {} is on PATH",
                named.display(),
                name.to_string_lossy()
            ),
        )
    })
}

#[cfg(target_os = "macos")]
fn kern_boottime() -> Option<u64> {
    let mut boot = libc::timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    let mut size = std::mem::size_of::<libc::timeval>();
    let mut name = [libc::CTL_KERN, libc::KERN_BOOTTIME];
    // SAFETY: the name has two elements, the buffer is one timeval and size says so.
    let read = unsafe {
        libc::sysctl(
            name.as_mut_ptr(),
            2,
            (&raw mut boot).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (read == 0 && size == std::mem::size_of::<libc::timeval>() && boot.tv_sec > 0)
        .then_some(boot.tv_sec as u64)
}

#[cfg(not(target_os = "macos"))]
fn kern_boottime() -> Option<u64> {
    None
}

/// When this machine last started.
pub fn booted_at() -> Option<std::time::SystemTime> {
    let seconds: u64 = if cfg!(target_os = "linux") {
        let stat = std::fs::read_to_string("/proc/stat").ok()?;
        let line = stat.lines().find(|l| l.starts_with("btime "))?;
        line[6..].trim().parse().ok()?
    } else if cfg!(target_os = "macos") {
        // From the kernel itself, not a `sysctl` program found on PATH, which anything
        // there could stand in for (#163's review).
        kern_boottime()?
    } else {
        return None;
    };
    Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds))
}

/// Where every project's sessions are kept, each in a folder of its own.
pub fn sessions_base() -> PathBuf {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let cache = var("XDG_CACHE_HOME").or_else(|| var("HOME").map(|home| home.join(".cache")));
    let base = cache
        .unwrap_or_else(std::env::temp_dir)
        .join("cellix")
        .join("sessions");
    // Where recent.json, ide.json, state.json and every host's socket are kept.
    crate::kept_apart_in_tests(&base);
    base
}

/// Where a project's sessions are kept.
pub fn folder_of(project: &Path) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    project.hash(&mut hasher);
    sessions_base().join(format!("{:016x}", hasher.finish()))
}

/// Notes which project a sessions folder is for, so it can be found from the folder.
pub fn mark_project(project: &Path) {
    let folder = folder_of(project);
    let file = folder.join(PROJECT);
    // A path that isn't text can't be found again this way, which only costs the bar.
    let Some(named) = project.to_str() else {
        return;
    };
    #[cfg(unix)]
    {
        // Only into a folder that's this user's own all the way down, never written through
        // a link (972979ce review, 5), and never to what isn't a plain file.
        if host::read_plain(&file, 64 * 1024).is_ok_and(|known| known == named.as_bytes()) {
            return;
        }
        if host::ensure_private(&folder).is_ok() {
            let _ = host::write_plain(&file, named.as_bytes());
        }
    }
    #[cfg(not(unix))]
    {
        if std::fs::read_to_string(&file).is_ok_and(|known| known == named) {
            return;
        }
        if std::fs::create_dir_all(&folder).is_ok() {
            let _ = std::fs::write(file, named);
        }
    }
}

/// The file in a sessions folder that names its project.
const PROJECT: &str = "project";
/// Beside it from when the project is opened as a workspace until it's closed from its tile,
/// so it opens again with nothing running in it, as an editor brings back the windows it had,
/// however the Cellix that had it open came to an end.
const OPEN: &str = "open";

/// Notes that a project is an open workspace, so the next Cellix opens it.
pub fn remember_open(project: &Path) {
    mark_project(project);
    let _ = std::fs::write(folder_of(project).join(OPEN), "");
}

/// Forgets that, once its workspace is closed on purpose.
pub fn forget_open(project: &Path) {
    let _ = std::fs::remove_file(folder_of(project).join(OPEN));
}

/// What's running for a project, or stopped without finishing and waiting to be resumed, and
/// whether it's an open workspace, now or when the Cellix that had it ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Activity {
    pub running: Vec<String>,
    pub stopped: Vec<String>,
    pub open: bool,
}

impl Activity {
    pub fn is_empty(&self) -> bool {
        self.running.is_empty() && self.stopped.is_empty() && !self.open
    }

    /// Whether a new Cellix opens the folder on its own: it was an open workspace, or
    /// something is running in it. What only stopped there is offered (the folder picker,
    /// `cellix ls`), not opened: a workspace closed from its tile with a session that had
    /// stopped in it came back every time Cellix started.
    pub fn reopens(&self) -> bool {
        self.open || !self.running.is_empty()
    }
}

/// What's running, or waiting to be resumed, for a project.
pub fn activity(project: &Path) -> Activity {
    let folder = folder_of(project);
    // A tab that only showed an agent on another machine didn't stop what it showed.
    let away = |s: &Stopped| s.job.member.as_ref().is_some_and(|m| m.away.is_some());
    let stopped = (stopped(&folder).into_iter())
        .filter(|s| !away(s))
        .map(|s| s.job.name)
        .collect();
    let running = left_running(&folder)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    let open = folder.join(OPEN).exists();
    Activity {
        running,
        stopped,
        open,
    }
}

/// Only canonical, marked folders whose brokers answered a passive probe.
/// Open flags, stopped jobs and orphaned terminals cannot prove a broker identity.
#[cfg(unix)]
pub fn desktop_sessions() -> std::io::Result<Vec<(String, String)>> {
    sessions_answering(std::time::Duration::from_millis(250))
}

/// `desktop_sessions`, giving each server `wait` to answer.
#[cfg(unix)]
pub fn sessions_answering(wait: std::time::Duration) -> std::io::Result<Vec<(String, String)>> {
    let base = sessions_base();
    match base.symlink_metadata() {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Ok(meta) if !meta.is_dir() => return Ok(Vec::new()),
        Err(err) => return Err(err),
        Ok(_) => {}
    }
    let mut found = Vec::new();
    for entry in std::fs::read_dir(base)?.flatten() {
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let marker = entry.path().join(PROJECT);
        if !marker
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 16384)
        {
            continue;
        }
        let Ok(path) = std::fs::read_to_string(marker) else {
            continue;
        };
        let project = Path::new(&path);
        if project.is_absolute()
            && !path.chars().any(char::is_control)
            && folder_of(project) == entry.path()
            && project.is_dir()
            && project
                .canonicalize()
                .is_ok_and(|p| p.as_os_str() == project.as_os_str())
            && let Some(runtime) = cellix_agent::route::running_runtime_within(project, wait)
        {
            found.push((path, runtime));
        }
    }
    found.sort_unstable();
    Ok(found)
}

/// The projects on this machine with something running, stopped and waiting to be resumed,
/// or open as a workspace, by their folders, sorted.
pub fn projects_with_activity() -> Vec<(PathBuf, Activity)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(sessions_base())
        .into_iter()
        .flatten()
        .flatten()
    {
        let Ok(named) = std::fs::read_to_string(entry.path().join(PROJECT)) else {
            continue;
        };
        let project = PathBuf::from(named);
        // A folder whose name isn't this project's hash is someone else's, or stale.
        if folder_of(&project) != entry.path() || !project.is_dir() {
            continue;
        }
        let activity = activity(&project);
        if !activity.is_empty() {
            found.push((project, activity));
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// No host: nothing is ever held, so there's nothing to join, and a program in the side pane
/// is Cellix's own.
#[cfg(not(unix))]
mod host {
    use std::io::{self, ErrorKind, Write};
    use std::path::{Path, PathBuf};

    use super::Job;

    fn unsupported() -> io::Error {
        io::Error::new(
            ErrorKind::Unsupported,
            "sessions that outlive Cellix need Unix",
        )
    }

    pub fn start(_program: &Path, _folder: &Path, _job: &Job) -> io::Result<Held> {
        Err(unsupported())
    }

    pub fn start_within(
        _program: &Path,
        _folder: &Path,
        _job: &Job,
        _wait: std::time::Duration,
    ) -> io::Result<Held> {
        Err(unsupported())
    }

    pub fn left_running(_folder: &Path) -> Vec<(String, PathBuf)> {
        Vec::new()
    }

    pub fn launched(_error: &io::Error) -> bool {
        false
    }

    pub fn stopped(_folder: &Path) -> Vec<super::Stopped> {
        Vec::new()
    }

    pub fn keep_to_resume(_socket: &Path) {}

    pub fn bring_back(_socket: &Path) {}

    pub fn serve(_socket: &Path) -> io::Result<()> {
        Err(unsupported())
    }

    /// Can't be made, so none of its methods can be reached.
    pub enum Held {}

    pub enum Keys {}

    impl Write for Keys {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            match *self {}
        }

        fn flush(&mut self) -> io::Result<()> {
            match *self {}
        }
    }

    impl Held {
        pub fn connect(_socket: &Path) -> io::Result<Self> {
            Err(unsupported())
        }

        pub fn connect_in(_socket: &Path, _folder: &Path) -> io::Result<Self> {
            Err(unsupported())
        }

        pub fn left_by_earlier(&self) -> bool {
            false
        }

        /// Never said here: no end is proven.
        pub fn program_ended(&self) -> bool {
            false
        }

        pub fn keys(&self) -> io::Result<Keys> {
            match *self {}
        }

        pub fn listen(
            &self,
            _output: impl super::Sink,
            _ended: impl FnOnce() + Send + 'static,
        ) -> io::Result<()> {
            match *self {}
        }

        pub fn at_prompt(&self) -> bool {
            match *self {}
        }

        pub fn foreground(&self) -> String {
            match *self {}
        }

        pub fn resize(&self, _size: (u16, u16), _pixels: (u16, u16)) {
            match *self {}
        }

        pub fn leave(&self) {
            match *self {}
        }

        pub fn kill(&self) {
            match *self {}
        }

        pub fn watch(&self) -> io::Result<()> {
            match *self {}
        }

        pub fn program_size(&self) -> Option<[u16; 4]> {
            match *self {}
        }

        pub fn replayed(&self) -> usize {
            match *self {}
        }
    }
}
