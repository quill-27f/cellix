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
#[cfg(unix)]
pub(crate) use host::Locked;
#[cfg(all(test, unix))]
pub(crate) use host::launched_for_test;
pub(crate) use host::ran;
#[cfg(unix)]
pub(crate) use host::{
    Again, connect_within as reach_host, greets, job_of, left_aside, own_store, seen_ended,
    start_known, stop_again, token_of,
};
pub use host::{
    Held, Keys, Moving, bring_back, claim_move, keep_to_move, keep_to_resume, keep_unsure,
    launched, left_running, mark_moving, serve, start, start_within, stopped, unmark_moving,
    unread_stopped,
};
#[cfg(unix)]
pub use host::{
    Look, UNREAD, held_program, left_by_earlier, look_running, said_earlier, start_named,
    start_named_within,
};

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

/// The process that started `pid` and its program's name, of another user's too: macOS says no
/// more than that of one, as of `login` over a terminal's shell, or `sudo`. For telling where a
/// process runs, never for what it may do (`parent_of`).
#[cfg(target_os = "macos")]
pub fn over_and_name(pid: u32) -> (Option<u32>, Option<String>) {
    let Ok(number) = libc::c_int::try_from(pid) else {
        return (None, None);
    };
    // SAFETY: an all-zero proc_bsdshortinfo is a valid value of it, and proc_pidinfo writes at
    // most the size it's given into it, saying how much it did.
    let mut info: libc::proc_bsdshortinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdshortinfo>() as libc::c_int;
    let into = (&raw mut info).cast();
    let read = unsafe { libc::proc_pidinfo(number, libc::PROC_PIDT_SHORTBSDINFO, 0, into, size) };
    if read != size {
        return (None, None);
    }
    let name: Vec<u8> = (info.pbsi_comm.iter())
        .map(|c| *c as u8)
        .take_while(|b| *b != 0)
        .collect();
    let name = String::from_utf8_lossy(&name).into_owned();
    (Some(info.pbsi_ppid), Some(name).filter(|n| !n.is_empty()))
}

#[cfg(not(target_os = "macos"))]
pub fn over_and_name(pid: u32) -> (Option<u32>, Option<String>) {
    (parent_of(pid), program_name(pid))
}

/// The terminal `pid` runs in, by its device's number, where the system says that it has one.
#[cfg(target_os = "linux")]
pub fn terminal_of(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // `pid (name) state ppid pgrp session tty_nr ...`, and the name can hold brackets.
    let (_, rest) = stat.rsplit_once(')')?;
    let terminal: i64 = rest.split_whitespace().nth(4)?.parse().ok()?;
    u32::try_from(terminal).ok().filter(|device| *device != 0)
}

#[cfg(target_os = "macos")]
pub fn terminal_of(pid: u32) -> Option<u32> {
    let pid = libc::c_int::try_from(pid).ok()?;
    // SAFETY: as `front_group`'s.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let into = (&raw mut info).cast();
    let read = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, into, size) };
    // Without one it's no device, all ones.
    (read == size && info.e_tdev != 0 && info.e_tdev != u32::MAX).then_some(info.e_tdev)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn terminal_of(_pid: u32) -> Option<u32> {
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
/// Beside a stopped record, the machine a move took it to whose answer never came: it may be
/// running there (9502151b review, 5).
const MOVING: &str = "moving";

/// Beside a record a move or a quit kept aside, that its host was told to end and isn't known to
/// have: it may still run here. Only its end seen here takes this away (`host::seen_ended`), or,
/// a quit's, which names its launch, its own host as its program ends (`Held::keep_to_quit`,
/// #360); nothing Cellix looks at settles it, and it's resumed only as the person says, on its
/// card (#137).
const UNSURE: &str = "unsure";

/// A stopped record taken to be resumed: renamed so, once, so that no other window takes it
/// too (`Stopped::recheck`).
const CLAIMED: &str = "claimed";

/// A small file's bytes, at most `most`: never through a link, and never waiting, as on a
/// FIFO there (Codex's 7a1f2d18 review, 5).
pub(crate) fn read_small(path: &Path, most: u64) -> std::io::Result<Vec<u8>> {
    #[cfg(unix)]
    return host::read_plain(path, most);
    #[cfg(not(unix))]
    {
        let _ = most;
        std::fs::read(path)
    }
}

/// Who told the host of a record marked `UNSURE` to end, as the mark says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    /// Stop and Quit, of the launch it names: a host's token, or, of one from before tokens, a
    /// name its connection was given, which begins with a dash.
    Quit(String),
    /// A move, whose mark is empty.
    Move,
    /// It can't be read now, or says something else: it proves nothing, and is left as it is.
    Unknown,
}

impl Asked {
    /// What the mark at `path` says, or none where there's no mark: one look for both, as a
    /// host may take its mark away between two (codex-review on #360, 4).
    pub(crate) fn at(path: &Path) -> Option<Self> {
        match read_small(path, 256) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => Some(Self::Unknown),
            Ok(said) if said.is_empty() => Some(Self::Move),
            Ok(said) => Some(
                (String::from_utf8(said).ok())
                    .and_then(|said| Some(Self::Quit(said.strip_prefix("quit ")?.to_string())))
                    .unwrap_or(Self::Unknown),
            ),
        }
    }

    /// What it proves beside a record whose notes name `token`: a quit's says who may be told to
    /// stop only where the record is that very launch's. One that disagrees, or stands beside
    /// notes with no token, proves nothing, and nobody is told by it (codex-review on #360, 1).
    #[cfg(unix)]
    fn beside(self, token: std::io::Result<Option<String>>) -> Self {
        match self {
            Self::Quit(launch) if !matches!(&token, Ok(Some(id)) if *id == launch) => Self::Unknown,
            asked => asked,
        }
    }
}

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
    /// The machine a move took it to, whose answer never came: it may be running there, and
    /// it's resumed here only as the person says (9502151b review, 5).
    pub moving: Option<String>,
    /// Its host was told to end as it moved, and wasn't seen to: it may still run here. No
    /// look at its host settles that, only its end seen (`UNSURE`); it's resumed only as the
    /// person says (Codex's 4c03eaff review, 2).
    pub unsure: bool,
    /// Who told it to end, where it's `unsure`: read with it, in one look.
    pub asked: Option<Asked>,
    /// When it was last known to run here, for its card to say.
    pub last_seen: Option<std::time::SystemTime>,
    /// Its job on disk, which names the rest.
    notes: PathBuf,
}

impl Stopped {
    /// What names it among the sessions here: its job's file, which its host's socket was
    /// named after.
    pub fn key(&self) -> Option<String> {
        Some(self.notes.file_stem()?.to_string_lossy().into_owned())
    }

    /// What it was among the agents here, with the role linked to it since (`member_of`).
    pub fn member(&self) -> Option<Member> {
        member_of(&self.notes, &self.job)
    }

    /// Whether the machine has started since it stopped, so the restart is what stopped it.
    pub fn by_restart(&self) -> bool {
        matches!((self.ended, booted_at()), (Some(ended), Some(booted)) if ended <= booted)
    }

    /// Keeps word of the agent's own session beside it, once Cellix has found which it was,
    /// so it's offered to resume from here on as if the agent's hooks had said.
    pub fn remember_agent(&mut self, word: cellix_agent::hook::Resumable) {
        if let Ok(json) = serde_json::to_vec(&word) {
            // Never through a link, nor held up by a FIFO there (Codex's d5cca529 review, 4).
            #[cfg(unix)]
            let _ = host::write_plain(&self.notes.with_extension("agent"), &json);
            #[cfg(not(unix))]
            let _ = std::fs::write(self.notes.with_extension("agent"), json);
        }
        self.agent = Some(word);
    }

    /// Says, beside it, that it may be running on `machine`, as a move there whose answer
    /// never came.
    pub fn may_run_on(&mut self, machine: &str) {
        // Never through a link, nor held up by a FIFO (Codex's 68ef337a review, 3).
        #[cfg(unix)]
        let _ = host::write_plain(&self.notes.with_extension(MOVING), machine.as_bytes());
        #[cfg(not(unix))]
        let _ = std::fs::write(self.notes.with_extension(MOVING), machine);
        self.moving = Some(machine.to_string());
    }

    /// Looks again at its marks as it's about to be resumed: they must be as it holds them,
    /// which is what the question that asked the person said, or it isn't resumed, and it
    /// takes what they are now (Codex's 0efc280e review, 5; 4c03eaff review, 6). Then it's
    /// taken, once.
    pub fn recheck(&mut self) -> Result<(), String> {
        self.look_again()?;
        // Taken once: another window that resumed or closed it took it first (Codex's
        // 7a1f2d18 review, 6).
        let name = &self.job.name;
        match std::fs::rename(&self.notes, self.notes.with_extension(CLAIMED)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Err(format!("{name} was resumed or closed in another window"))
            }
            Err(e) => Err(format!("Cellix couldn't take {name}'s record: {e}")),
        }
    }

    /// Whether its marks on disk are still as it holds them: where they aren't, says how, and
    /// takes them as they are now. A mark that can't be looked at is there.
    pub fn look_again(&mut self) -> Result<(), String> {
        let name = self.job.name.clone();
        let there = |path: &Path| {
            !matches!(
                std::fs::symlink_metadata(path),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound
            )
        };
        let unsure_mark = self.notes.with_extension(UNSURE);
        let asked = Asked::at(&unsure_mark);
        #[cfg(unix)]
        let asked = asked.map(|asked| asked.beside(host::token_of(&self.notes)));
        let unsure = asked.is_some();
        let mark = self.notes.with_extension(MOVING);
        let moving = there(&mark).then(|| {
            read_small(&mark, 1024)
                .ok()
                .map(|m| String::from_utf8_lossy(&m).trim().to_string())
                .filter(|m| !m.is_empty())
                .unwrap_or_else(|| "another machine".to_string())
        });
        if asked != self.asked || unsure != self.unsure || moving != self.moving {
            let said = match (&moving, unsure) {
                (_, true) if !self.unsure => {
                    format!("{name} may still be running here: look for it first")
                }
                (Some(machine), _) if self.moving.as_ref() != Some(machine) => {
                    format!("{name} may be running on {machine}: look there first")
                }
                _ => format!("{name} changed since its card was drawn: it says how it stands now"),
            };
            if unsure && !self.unsure {
                self.last_seen = std::fs::symlink_metadata(&unsure_mark)
                    .and_then(|m| m.modified())
                    .ok();
            }
            self.unsure = unsure;
            self.asked = asked;
            self.moving = moving;
            return Err(said);
        }
        Ok(())
    }

    /// Forgets it, once it has been resumed, started fresh or closed.
    pub fn forget(&self) {
        for extension in [
            "json", "log", "agent", "pid", "quit", MOVING, UNSURE, CLAIMED, "test", ROLE, UNDER,
            LEAD,
        ] {
            let _ = std::fs::remove_file(self.notes.with_extension(extension));
        }
    }
}

/// What's said where `name` couldn't be started, with `error`: "could not" only where nothing ran.
/// One whose program may run is said to, or whoever reads it starts it a second time, just before
/// its tab comes by itself (codex-review on #347's ledger).
pub(crate) fn start_failed(name: &str, error: &std::io::Error) -> String {
    if !launched(error) {
        return format!("could not start {name}: {error}");
    }
    let error = error.to_string();
    let why = error.split(". Its program may be running").next();
    format!(
        "{name} may be running, but Cellix couldn't connect to it ({}). Don't start it again: it \
         shows here by itself once it answers",
        why.unwrap_or_default()
    )
}

/// `start_failed`, as a sentence of its own.
pub(crate) fn start_failed_said(name: &str, error: &std::io::Error) -> String {
    let said = start_failed(name, error);
    match said.strip_prefix("could") {
        Some(rest) if !launched(error) => format!("Could{rest}"),
        _ => said,
    }
}

#[cfg(unix)]
impl Stopped {
    /// Whether it's the record of the launch whose host says `token`, by its own notes.
    pub(crate) fn is_of(&self, token: Option<&str>) -> bool {
        token.is_some() && host::token_of(&self.notes).is_ok_and(|id| id.as_deref() == token)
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
    /// The harness role it was started as (`cellix agent run --role`), by its file's name: a
    /// label the harness page and Give find it by, whoever started it, and never a right.
    /// One linked to it since is kept beside its socket (`role_of`) (#198).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// What named its parent's session (`Session::tab_key`) as it started this: so that only
    /// that session's end, never another's given its name, ends this (Codex's 0efc280e
    /// review, 3). None from before, and one of those is never ended by a parent: nothing
    /// says which session that was (Codex's 7a1f2d18 review, 4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_key: Option<String>,
    /// The hosts this one was resumed from, the latest first, at most `FORMERLY`: a helper
    /// whose starter's job is gone stands under the live one that holds it here (#199).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub formerly: Vec<String>,
    /// The agent the person chose to show it under, by that one's `Session::tab_key`: for
    /// showing only. It gives that agent no right to end, answer or approve for it, and it
    /// doesn't end with it; `parent` and `parent_key` stay as its start recorded them. Kept
    /// beside its socket (`UNDER`), where only a press of the person's writes it (to-do
    /// #250, "Put Under"). One that can't be read is none, and never costs the job it's in.
    #[serde(
        default,
        deserialize_with = "cellix_wire::or_default",
        skip_serializing_if = "Option::is_none"
    )]
    pub under: Option<String>,
    /// How it's shown while others stand under it: its colour and whether it's folded. Kept
    /// beside its socket (`LEAD`), and carried by a resume (to-do #250).
    #[serde(
        default,
        deserialize_with = "cellix_wire::or_default",
        skip_serializing_if = "LeadLook::is_plain"
    )]
    pub lead: LeadLook,
}

/// How a lead is shown: which of the lead colours is its own, given when it first has a helper
/// and kept from then on, and whether its helpers are folded away under it. Each is read on
/// its own: one that can't be is as none, and costs neither the other nor the job they're in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeadLook {
    #[serde(
        default,
        deserialize_with = "cellix_wire::or_default",
        skip_serializing_if = "Option::is_none"
    )]
    pub colour: Option<u8>,
    #[serde(default, deserialize_with = "cellix_wire::or_default")]
    pub folded: bool,
}

impl LeadLook {
    fn is_plain(&self) -> bool {
        *self == Self::default()
    }
}

/// Beside a host's socket, how its agent is shown as a lead (`Member::lead`).
pub const LEAD: &str = "lead";

/// How the agent of the host at `socket` is shown as a lead, as kept beside it: none where
/// nothing is, or what's there says nothing of it.
pub fn lead_kept(socket: &Path) -> Option<LeadLook> {
    let path = socket.with_extension(LEAD);
    #[cfg(unix)]
    let bytes = host::read_plain(&path, 256).ok()?;
    #[cfg(not(unix))]
    let bytes = std::fs::read(&path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Keeps beside the host at `socket` how its agent is shown as a lead.
pub fn set_lead(socket: &Path, look: LeadLook) -> std::io::Result<()> {
    let said = serde_json::to_vec(&look).map_err(std::io::Error::other)?;
    write_beside(socket, LEAD, &said)
}

/// Writes `bytes` beside `socket` under `extension`: whole, then renamed into place, so a
/// reader never sees half of them.
fn write_beside(socket: &Path, extension: &str, bytes: &[u8]) -> std::io::Result<()> {
    let path = socket.with_extension(extension);
    let part = socket.with_extension(format!("{extension}-{}", std::process::id()));
    #[cfg(unix)]
    host::write_plain(&part, bytes)?;
    #[cfg(not(unix))]
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, &path).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })
}

/// Beside a host's socket, the key of the agent the person chose to show it under, or an empty
/// file where they took it out again (`Member::under`).
pub const UNDER: &str = "under";

/// How many earlier hosts a resumed one remembers.
pub const FORMERLY: usize = 8;

/// Beside a host's socket, the harness role it was linked to after it started, or an empty
/// file where it was unlinked from the one it started as. Written apart from its notes, which
/// are written in place and hold its token: a reader never sees half of them.
pub const ROLE: &str = "role";

/// Whether `role` can name a harness role: its file's name, as a role's stem is.
pub fn is_role(role: &str) -> bool {
    (1..=64).contains(&role.len())
        && role.starts_with(|c: char| c.is_ascii_alphanumeric())
        && role
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The harness role the host at `socket`, running `job`, goes by: one linked to it since it
/// started, else the one it started as. A label, never a right (#198).
pub fn role_of(socket: &Path, job: &Job) -> Option<String> {
    match linked_role(socket) {
        Some(linked) => linked,
        None => job.member.as_ref()?.role.clone().filter(|r| is_role(r)),
    }
}

/// The role kept beside the host at `socket` since it started, by a link or an unlink: none
/// where nothing was kept, `Some(None)` where it was unlinked. What a Cellix that already shows
/// the agent reads again, since a link another made is kept only there (#198).
pub fn role_kept(socket: &Path) -> Option<Option<String>> {
    linked_role(socket)
}

/// What's kept beside `socket` of a role linked after it started: none where nothing is,
/// `Some(None)` where it was unlinked or what's there isn't a role.
fn linked_role(socket: &Path) -> Option<Option<String>> {
    let path = socket.with_extension(ROLE);
    #[cfg(unix)]
    let bytes = host::read_plain(&path, 256).ok()?;
    #[cfg(not(unix))]
    let bytes = std::fs::read(&path).ok()?;
    let said = String::from_utf8(bytes).ok().map(|s| s.trim().to_string());
    Some(said.filter(|s| is_role(s)))
}

/// The member record of the host at `socket`, running `job`, with the role it goes by now: how
/// a Cellix that joins it knows it again, by name, parent and role.
pub fn member_of(socket: &Path, job: &Job) -> Option<Member> {
    let mut member = job.member.clone()?;
    member.role = role_of(socket, job);
    if let Some(under) = under_kept(socket) {
        member.under = under;
    }
    if let Some(look) = lead_kept(socket) {
        member.lead = look;
    }
    Some(member)
}

/// Whether `key` can name an agent's session as `Session::tab_key` gives it: a host's socket's
/// stem or a tab's number, never a path.
fn is_key(key: &str) -> bool {
    (1..=128).contains(&key.len())
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        && !key.starts_with('.')
}

/// The agent the person chose to show the host at `socket` under, as kept beside it: none
/// where nothing is, `Some(None)` where they took it out again or what's there names nothing.
pub fn under_kept(socket: &Path) -> Option<Option<String>> {
    let path = socket.with_extension(UNDER);
    #[cfg(unix)]
    let bytes = host::read_plain(&path, 256).ok()?;
    #[cfg(not(unix))]
    let bytes = std::fs::read(&path).ok()?;
    let said = String::from_utf8(bytes).ok().map(|s| s.trim().to_string());
    Some(said.filter(|s| is_key(s)))
}

/// Keeps beside the host at `socket` the agent the person chose to show it under, by its key,
/// or that they took it out with `None`: written whole, then renamed into place, as a role is.
pub fn set_under(socket: &Path, key: Option<&str>) -> std::io::Result<()> {
    if let Some(key) = key
        && !is_key(key)
    {
        let said = format!("{key} can't name an agent");
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, said));
    }
    write_beside(socket, UNDER, key.unwrap_or("").as_bytes())
}

/// Links the host at `socket` to the harness role `role`, or unlinks it with `None`, for this
/// Cellix and any after it: written whole beside the socket, then renamed into place.
pub fn set_role(socket: &Path, role: Option<&str>) -> std::io::Result<()> {
    if let Some(role) = role
        && !is_role(role)
    {
        let said = format!("{role} can't name a role");
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, said));
    }
    let path = socket.with_extension(ROLE);
    let part = socket.with_extension(format!("{ROLE}-{}", std::process::id()));
    #[cfg(unix)]
    host::write_plain(&part, role.unwrap_or("").as_bytes())?;
    #[cfg(not(unix))]
    std::fs::write(&part, role.unwrap_or(""))?;
    std::fs::rename(&part, &path).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })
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

/// Keep server diagnostics beside this workspace's sessions.
pub(crate) fn append_server_log(folder: &Path, text: &str) {
    let log = folder.join("server.log");
    let mut open = std::fs::OpenOptions::new();
    open.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    // Never through a link, nor waiting on a FIFO there.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut open, libc::O_NOFOLLOW | libc::O_NONBLOCK);
    if let Ok(mut file) = open.open(log)
        && file.metadata().is_ok_and(|m| m.is_file())
    {
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let _ = std::io::Write::write_all(&mut file, format!("{at} {text}\n").as_bytes());
    }
}

/// The standalone server's stderr normally goes nowhere. Preserve the location
/// of a crash, but never its payload (which can include file or agent text).
#[cfg(unix)]
pub fn log_server_panics(root: &Path) {
    let Ok(root) = dunce::canonicalize(root) else {
        return;
    };
    let folder = folder_of(&root);
    let server = std::thread::current().id();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if std::thread::current().id() == server && own_store(&folder) {
            let at = info.location().map_or_else(String::new, |location| {
                let name = Path::new(location.file()).file_name().unwrap_or_default();
                format!(" at {}:{}", name.to_string_lossy(), location.line())
            });
            append_server_log(
                &folder,
                &format!("Cellix {} server panicked{at}", env!("CARGO_PKG_VERSION")),
            );
        }
        previous(info);
    }));
}

/// Only when asked from the stopped workspace. Never follow a link, wait on a
/// pipe, or read a whole long-running server's history into the window.
pub(crate) fn server_log_tail(project: &Path) -> Vec<String> {
    #[cfg(unix)]
    {
        use std::io::{Read, Seek, SeekFrom};
        const LIMIT: u64 = 8192;
        let folder = folder_of(project);
        let tail = || -> std::io::Result<Vec<u8>> {
            let mut file = host::open_plain(&folder.join("server.log"))?;
            let start = file.metadata()?.len().saturating_sub(LIMIT);
            file.seek(SeekFrom::Start(start))?;
            let mut bytes = Vec::new();
            file.take(LIMIT).read_to_end(&mut bytes)?;
            Ok(bytes)
        };
        if host::own_store(&folder)
            && let Ok(bytes) = tail()
        {
            let mut lines: Vec<_> = String::from_utf8_lossy(&bytes)
                .lines()
                .rev()
                .filter(|line| !line.trim().is_empty())
                .take(5)
                .map(|line| {
                    line.chars()
                        .take(160)
                        .map(|c| if c.is_control() { ' ' } else { c })
                        .collect::<String>()
                })
                .collect();
            if !lines.is_empty() {
                lines.reverse();
                for line in &mut lines {
                    if let Some((stamp, entry)) = line.split_once(' ')
                        && stamp.len() == 10
                        && let Ok(seconds) = stamp.parse::<u64>()
                    {
                        let time = cellix_components::agent_task::date_time(seconds * 1000);
                        let today = cellix_components::agent_task::date_time(
                            cellix_wire::review::tasks::now(),
                        );
                        let stamp = match (time.split_once(", "), today.split_once(", ")) {
                            (Some((day, clock)), Some((now, _))) if day == now => {
                                format!("{clock}:{:02}", seconds % 60)
                            }
                            _ => time,
                        };
                        *line = format!("{stamp}  {entry}");
                    }
                }
                return lines;
            }
        }
    }
    #[cfg(not(unix))]
    let _ = project;
    vec!["No server log available for this workspace.".into()]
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

/// A name from another process or its notes, as a command prints it: one with a control
/// character in it could write anything to the person's terminal, and isn't printed.
pub fn shown(name: &str) -> String {
    if name.chars().any(char::is_control) {
        return "one whose name can't be shown".into();
    }
    name.into()
}

/// The project a sessions folder says it's for, in whatever cache that is: read as the marker
/// `mark_project` leaves, never through a link. It's that folder's word, to be checked.
#[cfg(unix)]
pub fn project_of(folder: &Path) -> Option<String> {
    let named = host::read_plain(&folder.join(PROJECT), 16384).ok()?;
    String::from_utf8(named).ok()
}

/// The file in a sessions folder that names its project.
const PROJECT: &str = "project";
/// Beside it from when the project is opened as a workspace until it's closed from its tile,
/// so it opens again with nothing running in it, as an editor brings back the windows it had,
/// however the Cellix that had it open came to an end.
const OPEN: &str = "open";

/// Notes that a project is an open workspace, so the next Cellix opens it: only in a folder
/// that's this user's own all the way down, never through a link (9502151b review, store
/// gaps).
pub fn remember_open(project: &Path) {
    mark_project(project);
    let folder = folder_of(project);
    #[cfg(unix)]
    if host::ensure_private(&folder).is_ok() {
        let _ = host::write_plain(&folder.join(OPEN), b"");
    }
    #[cfg(not(unix))]
    let _ = std::fs::write(folder.join(OPEN), "");
}

/// Forgets that, once its workspace is closed on purpose: only where `remember_open` notes it.
pub fn forget_open(project: &Path) {
    let folder = folder_of(project);
    if own_folder(&folder) {
        let _ = std::fs::remove_file(folder.join(OPEN));
    }
}

/// Whether `folder` is this user's own all the way from the cache (`host::own_store`): the
/// rule every look at the store keeps. Without hosts, there's no such store to check.
fn own_folder(folder: &Path) -> bool {
    #[cfg(unix)]
    {
        host::own_store(folder)
    }
    #[cfg(not(unix))]
    {
        let _ = folder;
        true
    }
}

/// Each project folder in the store, with the project its mark names: only folders that are
/// this user's own all the way from the cache, and named for the project they mark. A link
/// anywhere on the way, at `cellix` as at a project's folder, leads to another's store, whose
/// projects were listed and whose servers `cellix server stop --all` asked (9502151b review,
/// store gaps).
fn marked_projects() -> Vec<(PathBuf, String)> {
    let base = sessions_base();
    if !own_folder(&base) {
        return Vec::new();
    }
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&base).into_iter().flatten().flatten() {
        let folder = entry.path();
        if !own_folder(&folder) {
            continue;
        }
        let marker = folder.join(PROJECT);
        if !marker
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 16384)
        {
            continue;
        }
        let Ok(named) = std::fs::read_to_string(marker) else {
            continue;
        };
        if folder_of(Path::new(&named)) == folder {
            found.push((folder, named));
        }
    }
    found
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
    // Nor did one that may have started on another machine as it moved there.
    let stopped = (stopped(&folder).into_iter())
        .filter(|s| !away(s) && s.moving.is_none() && !s.unsure)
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

/// Every project's sessions folder, with the project its marker names where it can be read:
/// what `cellix server ls` looks through for what runs with no server to answer for it. An
/// error where the folder holding them can't be listed, which is never taken for none.
#[cfg(unix)]
pub fn sessions_folders() -> std::io::Result<Vec<(PathBuf, Option<PathBuf>)>> {
    let base = sessions_base();
    let entries = match std::fs::read_dir(&base) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        other => other?,
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry?;
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let folder = entry.path();
        let project = host::read_plain(&folder.join(PROJECT), 16384)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .map(PathBuf::from)
            .filter(|project| project.is_absolute() && folder_of(project) == folder);
        found.push((folder, project));
    }
    found.sort();
    Ok(found)
}

/// Whether `folder`, a project's in the store, is where the store's projects are looked for: this
/// user's own all the way from the cache, through no link.
#[cfg(unix)]
pub fn stored(folder: &Path) -> bool {
    own_folder(&sessions_base()) && own_folder(folder)
}

/// Whether a marked project can be listed: a real folder, by its own path, with a name that's
/// shown on one line.
#[cfg(unix)]
pub fn listable(project: &Path) -> bool {
    project.is_absolute()
        && !project.to_string_lossy().chars().any(char::is_control)
        && project.is_dir()
        && project
            .canonicalize()
            .is_ok_and(|p| p.as_os_str() == project.as_os_str())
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
    for (_, path) in marked_projects() {
        let project = Path::new(&path);
        if listable(project)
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
    // A folder whose name isn't this project's hash is someone else's, or stale.
    for (_, named) in marked_projects() {
        let project = PathBuf::from(named);
        if !project.is_dir() {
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

    pub(crate) fn ran(error: io::Error) -> io::Error {
        error
    }

    pub fn launched(_error: &io::Error) -> bool {
        false
    }

    pub fn stopped(_folder: &Path) -> Vec<super::Stopped> {
        Vec::new()
    }

    pub fn keep_to_resume(_socket: &Path) -> Result<(), String> {
        Err("sessions that outlive Cellix need Unix".into())
    }

    pub fn bring_back(_socket: &Path) {}

    /// Never made: nothing moves without a host.
    #[derive(Debug)]
    pub enum Moving {}

    pub fn claim_move(_socket: &Path) -> Option<Moving> {
        None
    }

    pub fn mark_moving(_socket: &Path, _machine: &str) -> io::Result<()> {
        Err(unsupported())
    }

    pub fn unmark_moving(_socket: &Path) {}

    pub fn keep_unsure(_socket: &Path) {}

    pub fn unread_stopped(_folder: &Path) -> usize {
        0
    }

    pub fn keep_to_move(_socket: &Path, _machine: &str) -> Result<(), String> {
        Err("sessions that outlive Cellix need Unix".into())
    }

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

        pub fn resize(&self, _size: (u16, u16), _pixels: (u16, u16)) -> bool {
            match *self {}
        }

        pub fn leave(&self) {
            match *self {}
        }

        pub fn kill(&self) {
            match *self {}
        }

        pub fn stop(&self, _name: &str) {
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
