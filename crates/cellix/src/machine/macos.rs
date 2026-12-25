//! This machine's processes and totals, as macOS says them.

use std::collections::HashMap;
use std::ffi::CStr;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::{Clues, Cost, MemoryIs, Pressure, Proc, ProcId, Reading, Ticks, Totals};

pub const MEMORY_IS: MemoryIs = MemoryIs::Footprint;

/// How a process stands in the kernel's table (`struct kinfo_proc` in `sys/sysctl.h`), which
/// libc doesn't have: how long it is, and where in it is what's read here.
const ROW: usize = 648;
const STARTED: usize = 0;
const STATE: usize = 36;
const PID: usize = 40;
const NAME: usize = 243;
const NAME_LONG: usize = 17;
const PARENT: usize = 560;
/// Ended, and only waiting for its parent to see it (`SZOMB`).
const ENDED: u8 = 5;

fn number<const N: usize>(row: &[u8], at: usize) -> [u8; N] {
    let mut bytes = [0; N];
    bytes.copy_from_slice(&row[at..at + N]);
    bytes
}

/// What the kernel answers to `name`, with room for `more` than it says there is now.
fn ask(name: &mut [libc::c_int], more: usize) -> Option<Vec<u8>> {
    let count = libc::c_uint::try_from(name.len()).ok()?;
    let none = std::ptr::null_mut();
    let mut size = 0;
    // SAFETY: with nowhere to write, it only says the size.
    let said = unsafe { libc::sysctl(name.as_mut_ptr(), count, none, &raw mut size, none, 0) };
    if said != 0 {
        return None;
    }
    let mut found = vec![0u8; size + more];
    size = found.len();
    // SAFETY: it writes at most `size` bytes, which is what `found` has, and says how many.
    let said = unsafe {
        let into = found.as_mut_ptr().cast();
        libc::sysctl(name.as_mut_ptr(), count, into, &raw mut size, none, 0)
    };
    (said == 0).then(|| {
        found.truncate(size);
        found
    })
}

/// The one value named `name`, a plain number or a struct of them.
fn value<T: Copy>(name: &CStr) -> Option<T> {
    // SAFETY: only types that all zeroes are a value of are asked for here.
    let mut found: T = unsafe { std::mem::zeroed() };
    let mut size = std::mem::size_of::<T>();
    // SAFETY: it writes at most `size` bytes into `found`, and says how many.
    let said = unsafe {
        let into = (&raw mut found).cast();
        libc::sysctlbyname(name.as_ptr(), into, &raw mut size, std::ptr::null_mut(), 0)
    };
    (said == 0 && size == std::mem::size_of::<T>()).then_some(found)
}

/// How many nanoseconds the units of processor time are, as a fraction: 125/3 on Apple silicon,
/// where taken for nanoseconds they said a fortieth.
fn units() -> (u64, u64) {
    static UNITS: OnceLock<(u64, u64)> = OnceLock::new();
    *UNITS.get_or_init(|| {
        let mut base = libc::mach_timebase_info { numer: 0, denom: 0 };
        // SAFETY: it writes the two numbers.
        #[allow(deprecated)]
        let said = unsafe { libc::mach_timebase_info(&raw mut base) };
        if said == 0 && base.denom != 0 {
            (base.numer.into(), base.denom.into())
        } else {
            (1, 1)
        }
    })
}

fn ns(units_used: u64) -> u64 {
    let (numer, denom) = units();
    let ns = u128::from(units_used) * u128::from(numer) / u128::from(denom);
    u64::try_from(ns).unwrap_or(u64::MAX)
}

/// What `pid` has cost: of another user's, macOS doesn't say.
fn cost(pid: libc::c_int) -> Option<Cost> {
    // SAFETY: an all-zero rusage_info_v2 is a valid value of it.
    let mut usage: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
    // SAFETY: with this flavour it writes one rusage_info_v2.
    let said = unsafe {
        let into = (&raw mut usage).cast();
        libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, into)
    };
    (said == 0).then(|| Cost {
        cpu_ns: ns(usage.ri_user_time + usage.ri_system_time),
        ended_ns: ns(usage.ri_child_user_time + usage.ri_child_system_time),
        memory: usage.ri_phys_footprint,
    })
}

/// Every process there is.
pub fn reading() -> Option<Reading> {
    let mut name = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_ALL];
    let table = ask(&mut name, 32 * ROW)?;
    let at = Instant::now();
    // Rows of another length are of another system: unknown, never misread.
    if table.is_empty() || table.len() % ROW != 0 {
        return None;
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    let mut procs = HashMap::new();
    for row in table.chunks_exact(ROW) {
        let number_of = i32::from_ne_bytes(number(row, PID));
        let (Ok(pid), Ok(parent)) = (
            u32::try_from(number_of),
            u32::try_from(i32::from_ne_bytes(number(row, PARENT))),
        ) else {
            continue;
        };
        if row[STATE] == ENDED {
            continue;
        }
        let seconds = u64::from_ne_bytes(number(row, STARTED));
        let micros = u32::from_ne_bytes(number(row, STARTED + 8));
        // As `hold::started_of` counts it.
        let started = seconds.checked_mul(1_000_000)?.checked_add(micros.into())?;
        let name = &row[NAME..NAME + NAME_LONG];
        let name = name.split(|byte| *byte == 0).next().unwrap_or_default();
        let proc = Proc {
            id: ProcId { pid, started },
            parent,
            name: String::from_utf8_lossy(name).into_owned(),
            age: now.saturating_sub(Duration::from_micros(started)),
            cost: cost(number_of),
        };
        procs.insert(pid, proc);
    }
    // This very process, as it's known otherwise, says whether the rows were read right.
    let own = procs.get(&std::process::id())?;
    let right = Some(own.id.started) == crate::hold::started_of(own.id.pid)
        && own.parent == std::os::unix::process::parent_id();
    right.then_some(Reading { at, procs })
}

/// The port that answers for the machine, asked for once: each asking is one more to give back.
fn host() -> libc::mach_port_t {
    static HOST: OnceLock<libc::mach_port_t> = OnceLock::new();
    #[allow(deprecated)]
    // SAFETY: it takes nothing and gives a number.
    *HOST.get_or_init(|| unsafe { libc::mach_host_self() })
}

/// What the machine's `flavour` of counters says, as a `T`.
fn counters<T: Copy>(flavour: libc::c_int) -> Option<T> {
    // SAFETY: only structs of numbers are asked for here, and all zeroes are a value of those.
    let mut found: T = unsafe { std::mem::zeroed() };
    let ints = std::mem::size_of::<T>() / std::mem::size_of::<libc::integer_t>();
    let mut count = u32::try_from(ints).ok()?;
    // SAFETY: it writes at most `count` integers, which is what `found` has.
    let said = unsafe {
        let into = (&raw mut found).cast();
        libc::host_statistics64(host(), flavour, into, &raw mut count)
    };
    (said == libc::KERN_SUCCESS).then_some(found)
}

pub fn totals() -> Totals {
    let ticks = counters::<libc::host_cpu_load_info>(libc::HOST_CPU_LOAD_INFO).map(|load| {
        let of = |state: libc::c_int| u64::from(load.cpu_ticks[state as usize]);
        let busy = of(libc::CPU_STATE_USER) + of(libc::CPU_STATE_SYSTEM) + of(libc::CPU_STATE_NICE);
        Ticks {
            busy,
            all: busy + of(libc::CPU_STATE_IDLE),
        }
    });
    let total = value::<u64>(c"hw.memsize");
    let page = value::<u64>(c"hw.pagesize");
    // As Activity Monitor counts what's used: what programs hold and can't be let go of, what's
    // the system's own and what's compressed. All else is free or a cache of files.
    let used = counters::<libc::vm_statistics64>(libc::HOST_VM_INFO64)
        .zip(page)
        .map(|(vm, page)| {
            let held = vm.internal_page_count.saturating_sub(vm.purgeable_count);
            let pages = [held, vm.wire_count, vm.compressor_page_count];
            pages.into_iter().map(u64::from).sum::<u64>() * page
        });
    let mut loads = [0f64; 3];
    // SAFETY: it writes at most the three it's told there's room for.
    let said = unsafe { libc::getloadavg(loads.as_mut_ptr(), 3) };
    Totals {
        cores: value::<u32>(c"hw.logicalcpu").unwrap_or_default(),
        ticks,
        load1: (said >= 1).then_some(loads[0]),
        memory_total: total,
        memory_free: total.zip(used).map(|(all, used)| all.saturating_sub(used)),
        swap_used: value::<libc::xsw_usage>(c"vm.swapusage").map(|swap| swap.xsu_used),
        pressure: match value::<u32>(c"kern.memorystatus_vm_pressure_level") {
            Some(1) => Some(Pressure::Normal),
            Some(2) => Some(Pressure::Warned),
            Some(4) => Some(Pressure::Critical),
            _ => None,
        },
    }
}

/// What a process says when it's asked. What it was started with and its environment come as
/// one: only what's asked for is taken out of it, and the rest is gone with it.
#[derive(Default)]
pub struct Asked;

/// What the kernel keeps of a process's start: how many arguments, its program's path, then the
/// arguments and the environment, each ended by a zero.
fn start(pid: u32) -> Option<Vec<u8>> {
    let mut name = [
        libc::CTL_KERN,
        libc::KERN_PROCARGS2,
        libc::c_int::try_from(pid).ok()?,
    ];
    // The most there can be of it. The kernel is told that much room, and says how much it used.
    let mut size = usize::try_from(value::<libc::c_int>(c"kern.argmax")?).ok()?;
    let mut found = vec![0u8; size];
    // SAFETY: it writes at most `size` bytes, which is what `found` has, and says how many.
    let said = unsafe {
        let into = found.as_mut_ptr().cast();
        libc::sysctl(
            name.as_mut_ptr(),
            3,
            into,
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (said == 0).then(|| {
        found.truncate(size);
        found
    })
}

/// The arguments in what `start` gives, and what comes after them.
fn arguments(start: &[u8]) -> Option<(Vec<&[u8]>, impl Iterator<Item = &[u8]>)> {
    let (count, rest) = start.split_first_chunk::<4>()?;
    let count = usize::try_from(i32::from_ne_bytes(*count)).ok()?;
    let path = rest.iter().position(|byte| *byte == 0)?;
    let rest = &rest[path..];
    let rest = &rest[rest.iter().position(|byte| *byte != 0)?..];
    let mut each = rest.split(|byte| *byte == 0);
    let args: Vec<&[u8]> = each.by_ref().take(count).collect();
    (args.len() == count).then_some((args, each))
}

impl Clues for Asked {
    fn held(&self, id: ProcId) -> Option<PathBuf> {
        use std::os::unix::ffi::OsStrExt;
        let start = start(id.pid)?;
        let (_, mut environment) = arguments(&start)?;
        let wanted = format!("{}=", crate::hold::HELD_VAR);
        let said = environment.find_map(|one| one.strip_prefix(wanted.as_bytes()))?;
        Some(PathBuf::from(std::ffi::OsStr::from_bytes(said)))
    }

    fn folder(&self, id: ProcId) -> Option<PathBuf> {
        crate::hold::folder_of_process(id.pid)
    }

    fn args(&self, id: ProcId) -> Vec<String> {
        let start = start(id.pid).unwrap_or_default();
        arguments(&start).map_or_else(Vec::new, |(args, _)| {
            let args = args.into_iter();
            args.map(|one| String::from_utf8_lossy(one).into_owned())
                .collect()
        })
    }
}
