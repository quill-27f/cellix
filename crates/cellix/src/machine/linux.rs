//! This machine's processes and totals, as Linux says them.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::{Clues, Cost, MemoryIs, Proc, ProcId, Reading, Totals, proc_text};

pub const MEMORY_IS: MemoryIs = MemoryIs::Rss;

/// How many of `what` there are, as `sysconf` says.
fn system(what: libc::c_int) -> Option<u64> {
    // SAFETY: it takes a number and gives one.
    let said = unsafe { libc::sysconf(what) };
    u64::try_from(said).ok().filter(|said| *said > 0)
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
    for entry in std::fs::read_dir("/proc").ok()?.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        // One that ended since the folder was listed. Its name can be any bytes.
        let Ok(text) = std::fs::read(entry.path().join("stat")) else {
            continue;
        };
        let Some(stat) = proc_text::stat(&String::from_utf8_lossy(&text)) else {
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
                ended_ns: ns(stat.ended),
                memory: stat.pages.saturating_mul(page),
            }),
        };
        procs.insert(pid, proc);
    }
    // Without this very process, it's no table of these processes.
    procs
        .contains_key(&std::process::id())
        .then_some(Reading { at, procs })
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
        pressure: None,
    }
}

/// What a process says when it's asked.
#[derive(Default)]
pub struct Asked;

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
        let each = all.split(|byte| *byte == 0);
        each.map(|one| String::from_utf8_lossy(one).into_owned())
            .collect()
    }
}
