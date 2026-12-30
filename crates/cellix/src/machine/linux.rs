//! This machine's processes and totals, as Linux says them.

use std::collections::{HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::{Clues, Cost, MemoryIs, Proc, ProcId, Reading, Totals, found::Still, proc_text};

pub const MEMORY_IS: MemoryIs = MemoryIs::Rss;

/// How many of `what` there are, as `sysconf` says.
fn system(what: libc::c_int) -> Option<u64> {
    // SAFETY: it takes a number and gives one.
    let said = unsafe { libc::sysconf(what) };
    u64::try_from(said).ok().filter(|said| *said > 0)
}

/// Whether reading of a process failed since it has ended.
fn ended(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::NotFound || error.raw_os_error() == Some(libc::ESRCH)
}

/// Every process there is, or that `/proc` shows: it can be mounted to hide other users'.
pub fn reading() -> Option<Reading> {
    let ticks = system(libc::_SC_CLK_TCK)?;
    let page = system(libc::_SC_PAGESIZE)?;
    let up = std::fs::read_to_string("/proc/uptime").ok()?;
    let up: f64 = up.split_whitespace().next()?.parse().ok()?;
    let ns = |count: u64| count.saturating_mul(1_000_000_000 / ticks);
    let at = Instant::now();
    let mut procs = HashMap::new();
    let (mut unread, mut whole, mut listed) = (HashSet::new(), true, true);
    // SAFETY: it only reads this process's user.
    let me = unsafe { libc::geteuid() };
    for entry in std::fs::read_dir("/proc").ok()? {
        let Ok(entry) = entry else {
            (whole, listed) = (false, false);
            continue;
        };
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let text = match std::fs::read(entry.path().join("stat")) {
            Ok(text) => text,
            // One that ended since the folder was listed.
            Err(e) if ended(&e) => continue,
            Err(_) => Vec::new(),
        };
        // Its name can be any bytes.
        let Some(stat) = proc_text::stat(&String::from_utf8_lossy(&text)) else {
            // It's there, and can't be read: what it started mustn't be lost with it. Another
            // user's may be hidden, and isn't missed unless something of ours is under it.
            match std::fs::metadata(entry.path()) {
                Err(e) if ended(&e) => continue,
                Ok(about) => whole &= about.uid() != me,
                Err(_) => whole = false,
            }
            unread.insert(pid);
            continue;
        };
        // Ended, and only waiting for its parent to see it.
        if matches!(stat.state, 'Z' | 'X') {
            continue;
        }
        let age = up - stat.started as f64 / ticks as f64;
        let proc = Proc {
            id: ProcId {
                pid,
                started: stat.started,
            },
            parent: stat.parent,
            name: stat.name,
            age: Duration::try_from_secs_f64(age).unwrap_or_default(),
            cost: Some(Cost {
                cpu_ns: ns(stat.used),
                memory: stat.pages.saturating_mul(page),
                // `memory` is that already.
                resident: None,
            }),
        };
        procs.insert(pid, proc);
    }
    // Without this very process, it's no table of these processes.
    procs.contains_key(&std::process::id()).then_some(Reading {
        at,
        procs,
        unread,
        whole,
        listed,
    })
}

/// What became of the process `id`.
pub fn still(id: ProcId) -> Still {
    let at = PathBuf::from(format!("/proc/{}", id.pid));
    let read = || -> std::io::Result<(u32, Vec<u8>)> {
        let user = std::fs::metadata(&at)?.uid();
        Ok((user, std::fs::read(at.join("stat"))?))
    };
    let (user, text) = match read() {
        Ok(read) => read,
        Err(e) if ended(&e) => return Still::Ended,
        Err(_) => return Still::Unsure,
    };
    match proc_text::stat(&String::from_utf8_lossy(&text)) {
        Some(stat) if stat.started != id.started || matches!(stat.state, 'Z' | 'X') => Still::Ended,
        Some(_) => Still::Runs(user),
        None => Still::Unsure,
    }
}

pub fn totals() -> Totals {
    let read = |path: &str| std::fs::read_to_string(path).ok();
    let memory = read("/proc/meminfo").unwrap_or_default();
    let of = |name: &str| proc_text::memory(&memory, name);
    let group = |name: &str| read(&format!("/sys/fs/cgroup/{name}"));
    let (memory_total, memory_free) = proc_text::within(
        (of("MemTotal"), of("MemAvailable")),
        group("memory.max").as_deref(),
        group("memory.current").as_deref(),
        group("memory.stat").as_deref(),
    );
    let (ticks, cores) = proc_text::ticks(&read("/proc/stat").unwrap_or_default());
    let load = read("/proc/loadavg");
    Totals {
        cores,
        ticks,
        load1: load.and_then(|text| text.split_whitespace().next()?.parse().ok()),
        memory_total,
        memory_free,
        swap_used: (of("SwapTotal").zip(of("SwapFree")))
            .map(|(all, free)| all.saturating_sub(free)),
        mac_ram: None,
        pressure: None,
    }
}

/// What a process says when it's asked.
#[derive(Default)]
pub struct Asked;

/// Where the process `id` keeps its sessions, if it's Cellix's, by its environment.
pub fn sessions(id: ProcId) -> Option<PathBuf> {
    let all = std::fs::read(format!("/proc/{}/environ", id.pid)).ok()?;
    super::sessions_in(all.split(|byte| *byte == 0))
}

/// All the process `id` was started with, as the system has it, for telling whether it's still the
/// same: never to be shown or kept. None where it says nothing.
pub fn whole_args(id: ProcId) -> Option<Vec<u8>> {
    let all = std::fs::read(format!("/proc/{}/cmdline", id.pid)).ok()?;
    (!all.is_empty()).then_some(all)
}

impl Clues for Asked {
    fn held(&self, id: ProcId) -> Option<PathBuf> {
        use std::os::unix::ffi::OsStrExt;
        let all = std::fs::read(format!("/proc/{}/environ", id.pid)).ok()?;
        let wanted = format!("{}=", crate::hold::HELD_VAR);
        let mut each = all.split(|byte| *byte == 0);
        let said = each.find_map(|one| one.strip_prefix(wanted.as_bytes()))?;
        Some(PathBuf::from(std::ffi::OsStr::from_bytes(said)))
    }

    fn folder(&self, id: ProcId) -> Option<PathBuf> {
        crate::hold::folder_of_process(id.pid)
    }

    fn args(&self, id: ProcId) -> Vec<String> {
        let all = std::fs::read(format!("/proc/{}/cmdline", id.pid)).unwrap_or_default();
        let all = all.strip_suffix(&[0]).unwrap_or(&all);
        // It says nothing, which isn't one empty argument.
        if all.is_empty() {
            return Vec::new();
        }
        let each = all.split(|byte| *byte == 0);
        each.map(|one| String::from_utf8_lossy(one).into_owned())
            .collect()
    }
}
