//! The Machine page's readings, sums and words (#381), one for every client that draws it:
//! the terminal's page and Desktop's.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cellix_render::Icon;

use crate::machine::{
    Away, BoxKind, Busy, Ends, Held, Job, LinuxBox, Load, Machine, MemoryIs, ProcId, Stop,
    Unplaced, Why, Workspace,
};

/// What the small graphs go back.
pub const HISTORY: Duration = Duration::from_secs(600);
/// The most workspaces the picture draws each by itself; past that, the rest are one area.
const APART: usize = 6;
const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

/// What a row's button, a press or Enter asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    Pick(Key),
    GoTo(PathBuf, PathBuf),
    AskStop(ProcId),
    /// Brings forward a workspace on another machine, by what tells it from the others.
    Open(String),
}

impl Act {
    /// What its button says.
    pub fn label(&self) -> &'static str {
        match self {
            Act::AskStop(_) => "Stop…",
            Act::Open(_) => "Open",
            _ => "Go to Tab",
        }
    }
}

/// Said, with why, where no reading comes.
pub const UNREAD: &str = "This machine can’t be read";

/// Said until the first reading comes.
pub const LOOKING: &str = "Looking at this machine…";

/// What stands beside the page's name: the machine, how much memory and how many cores.
pub fn what(busy: &Busy, here: &str, narrow: bool) -> String {
    let machine = &busy.machine;
    let total = machine.memory_total.map(size);
    let cores = format!("{} cores", machine.cores);
    let what = [
        Some(here.to_string()).filter(|h| !narrow && !h.is_empty()),
        total,
        Some(cores),
    ];
    what.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// What the page says first.
pub struct Headline {
    pub said: String,
    /// The job holding the most, said while memory is short.
    pub most: Option<String>,
    /// The same in short, for where that doesn't fit: the job, where it is and what it holds.
    pub most_short: Option<String>,
    /// The session that has it: its name, its workspace and its socket.
    pub holder: Option<(String, PathBuf, PathBuf)>,
}

pub fn headline(busy: &Busy, narrow: bool) -> Headline {
    let machine = &busy.machine;
    let free = machine.memory_free.map(size);
    let of = machine.memory_total.map(size);
    let free = match (free, of) {
        (Some(free), Some(of)) if !narrow => Some(format!("{free} free of {of}")),
        (Some(free), _) => Some(format!("{free} free")),
        _ => None,
    };
    let calm_cpu = (machine.cpu).is_some_and(|cpu| cpu < f64::from(machine.cores) / 2.0);
    let lead = match (machine.short, calm_cpu) {
        (true, _) => "Memory is running short",
        (false, true) => "Nothing heavy is running",
        (false, false) => "Memory is not short",
    };
    // With no word of what's free there's nothing to call calm.
    let lead = match machine.memory_free {
        None if !machine.short => "How much memory is free is not known",
        _ => lead,
    };
    let said = match (&free, machine.short) {
        (Some(free), true) => format!("{lead}: {free}"),
        (Some(free), false) => format!("{lead}. {free}."),
        (None, _) => lead.to_string(),
    };
    let said = match (machine.mac_ram, machine.memory_total, machine.memory_free) {
        (Some(ram), Some(total), Some(left)) => {
            let lead = if machine.short {
                "Memory is running short"
            } else {
                "Mac RAM"
            };
            let used = size(total.saturating_sub(left));
            if narrow {
                format!("{lead} · {used} used · {} free or cached", size(left))
            } else {
                format!(
                    "{lead} · {used} used ({} compressed) · {} free or cached",
                    size(ram.compressed),
                    size(left)
                )
            }
        }
        _ => said,
    };
    let found = most(busy).filter(|_| machine.short);
    let folder = |at: usize| &busy.workspaces[at].folder;
    let most_short = found.as_ref().map(|(at, _, job)| {
        format!(
            "{} in {}: {}",
            job.words,
            name_of(folder(*at)),
            memory_said(job.load, false),
        )
    });
    Headline {
        said,
        most_short,
        most: found.as_ref().map(|(at, _, job)| {
            format!(
                "{} is held by {} in {}: {}",
                // Any job with no whole number for its memory might be the larger one.
                match incomplete(busy) || unmeasured(busy) {
                    true => "The most that could be read",
                    false => "The most",
                },
                job.words,
                name_of(folder(*at)),
                footprint(job.load).map_or_else(
                    || memory_said(job.load, false),
                    |now| format!("{}, {now}", memory_said(job.load, false)),
                ),
            )
        }),
        holder: found
            .map(|(at, held, _)| (held.name.clone(), folder(at).clone(), held.socket.clone())),
    }
}

/// macOS btop counts active and wired pages, so its available figure
/// differs from both unused pages and the system-wide estimate above.
pub fn ram_detail(busy: &Busy, narrow: bool) -> Option<String> {
    let ram = busy.machine.mac_ram?;
    let used = size(ram.active_wired);
    let available = size(busy.machine.memory_total?.saturating_sub(ram.active_wired));
    let free = size(ram.free);
    Some(if narrow {
        format!("btop · {used} used · {available} available · {free} free")
    } else {
        format!("btop · {used} used (active + wired) · {available} available · {free} free")
    })
}

/// The title over the picture.
pub fn picture_title(by_cpu: bool) -> &'static str {
    match by_cpu {
        true => "CPU, by who is using it",
        false => "Memory, by who holds it",
    }
}

/// The line under the picture: each figure's name and value, and whether it has a graph, of
/// the CPU or of memory.
pub fn figures(
    page: &Page,
    busy: &Busy,
    narrow: bool,
) -> Vec<(&'static str, String, Option<bool>)> {
    let machine = &busy.machine;
    let not = || "not known".to_string();
    let cpu = (machine.cpu).map_or_else(
        || {
            if page.readings < 2 {
                "…".to_string()
            } else {
                not()
            }
        },
        |cpu| percent(cpu, machine.cores),
    );
    let mut said: Vec<(&str, String, Option<bool>)> = Vec::new();
    match page.by_cpu {
        false => said.push(("CPU", cpu, (!narrow).then_some(true))),
        true => said.push((
            if machine.mac_ram.is_some() {
                "Free or cached"
            } else {
                "Memory free"
            },
            machine.memory_free.map_or_else(not, size),
            None,
        )),
    }
    if !narrow {
        said.push(("Memory, 10 min", String::new(), Some(false)));
        let load =
            (machine.load1).map_or_else(not, |l| format!("{l:.1} on {} cores", machine.cores));
        said.push(("Load", load, None));
    }
    said.push(("Swap", machine.swap_used.map_or_else(not, size), None));
    let disk = (machine.disk_free).map_or_else(not, |d| format!("{} free", size(d)));
    said.push(("Disk", disk, None));
    said
}

/// Said over a list that leaves something out.
pub const INCOMPLETE: &str = "The list may be incomplete: some work couldn’t be read.";

/// Said where the workspaces come to more than the memory in use, with what can make them: what
/// isn't Cellix's is then not known. The two are read apart, so no reason is stated as found.
pub fn over(busy: &Busy, narrow: bool) -> Option<String> {
    let machine = &busy.machine;
    let (total, free) = machine.memory_total.zip(machine.memory_free)?;
    // A part that couldn't be read only makes the sum larger than what's said here.
    let places = busy.workspaces.iter().map(|w| w.load);
    let boxes = busy.boxes.iter().map(|one| one.load);
    let rest = busy.unplaced.iter().map(|u| u.load);
    let loads = places.chain(boxes).chain(rest).chain([busy.elsewhere]);
    if machine.mac_ram.is_some() {
        return Some(if narrow {
            "Resident RAM".into()
        } else {
            "Resident RAM on this Mac · shared pages count in each process".into()
        });
    }
    let held: u64 = loads.filter_map(|load| load.ram()).sum();
    let used = total.saturating_sub(free);
    // Sizes said apart can pass what's in use by a rounding.
    (held > used + used / 100).then(|| {
        let first = format!("These sizes add up to more than the {} in use", size(used));
        if narrow {
            return format!("{first}.");
        }
        let why = match busy.memory_is {
            MemoryIs::Footprint => "they can include compressed or swapped memory",
            MemoryIs::Rss => "memory that programs share can be counted more than once",
        };
        format!("{first}: {why}.")
    })
}

/// Each area's share of the picture's width. What's free keeps its true share of the whole;
/// where the others come to more than the rest, they share the rest in proportion.
pub fn shares(whole: f64, areas: &[Area]) -> Vec<f64> {
    let free = |a: &&Area| a.look == Look::Free;
    let idle: f64 = areas.iter().filter(free).map(|a| a.value).sum();
    let used: f64 = areas.iter().filter(|a| !free(a)).map(|a| a.value).sum();
    let left = (whole - idle).max(0.0);
    let scale = if used > left { left / used } else { 1.0 };
    let whole = whole.max(idle);
    areas
        .iter()
        .map(|a| match a.look {
            Look::Free => a.value / whole,
            _ => a.value * scale / whole,
        })
        .collect()
}

/// Only show the additional macOS charge where it differs materially.
fn footprint(load: Load) -> Option<String> {
    load.in_memory()?;
    Some(format!("{} footprint", size(load.memory?)))
}

/// What can stand beside a row's name, the fullest first: the drawing says the first that fits
/// whole.
pub fn notes(line: &Line) -> Vec<String> {
    let base = match line.ended {
        true => "ended".to_string(),
        false => line.note.clone(),
    };
    // A row that may be a part says no exact amount beside its "at least".
    let whole = !line.part && line.load.unknown == 0;
    let memory = (!line.ended && !line.unsure && whole)
        .then(|| footprint(line.load))
        .flatten();
    if let (Key::Box(_), Some(memory)) = (&line.key, &memory) {
        return vec![format!("{base} · {memory}"), memory.clone(), base];
    }
    if line.key == Key::Elsewhere && line.load.unknown > 0 {
        let unread = match line.load.unknown {
            1 => "1 program’s memory couldn’t be read".to_string(),
            many => format!("{many} programs’ memory couldn’t be read"),
        };
        return vec![format!("{base} · {unread}"), base];
    }
    match memory {
        None if base.is_empty() => Vec::new(),
        None => vec![base],
        Some(memory) if base.is_empty() => vec![memory],
        Some(memory) => vec![format!("{memory} · {base}"), memory, base],
    }
}

/// Whether some of the work couldn't be told.
pub fn incomplete(busy: &Busy) -> bool {
    let part = |w: &Workspace| w.partial || !w.unknown.is_empty();
    busy.partial || busy.workspaces.iter().any(part)
}

fn unmeasured(busy: &Busy) -> bool {
    let sessions = busy.workspaces.iter().flat_map(|w| &w.sessions);
    let mut jobs = sessions.flat_map(|s| &s.jobs);
    jobs.any(|job| job.load.ram().is_none() || job.load.unknown > 0)
}

fn at_least(said: String, part: bool) -> String {
    match part {
        true => format!("at least {said}"),
        false => said,
    }
}

/// A load's memory as said: unknown is said so, and a part is "at least".
fn memory_said(load: Load, part: bool) -> String {
    match load.ram() {
        None => "not known".to_string(),
        Some(bytes) => at_least(size(bytes), part || load.unknown > 0),
    }
}

/// A load's CPU as said, where there is a number: a part is "at least".
fn cpu_said(load: Load, cores: u32, part: bool) -> Option<String> {
    let said = load.cpu.map(|cpu| percent(cpu, cores))?;
    Some(at_least(said, part || load.cpu_unknown > 0))
}

/// A row's memory and CPU, as said. `first`, before there are two readings to tell CPU by.
pub fn cells(line: &Line, cores: u32, first: bool) -> (String, String) {
    if line.ended {
        return (String::new(), String::new());
    }
    if line.unsure {
        return ("not known".to_string(), String::new());
    }
    if matches!(line.key, Key::Away(_)) {
        return ("–".to_string(), "–".to_string());
    }
    if matches!(line.key, Key::Unknown(..)) {
        return ("partial".to_string(), String::new());
    }
    let load = line.load;
    let memory = memory_said(load, line.part);
    // What isn't Cellix's has no CPU of its own to add up: it's what's left of the machine's.
    let said = match line.key {
        Key::Elsewhere => load.cpu.map(|cpu| format!("about {}", percent(cpu, cores))),
        _ => cpu_said(load, cores, line.part),
    };
    let cpu = said.unwrap_or_else(|| match first {
        true => "…".to_string(),
        false => "not known".to_string(),
    });
    (memory, cpu)
}

/// A row of the list, and an area of the picture that stands for one.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Place(PathBuf),
    Session(PathBuf),
    Job(ProcId),
    Own(PathBuf),
    Folder(PathBuf),
    /// A session whose work couldn't be told, by its workspace and name.
    Unknown(PathBuf, String),
    /// A Linux box of this machine, by its own process.
    Box(ProcId),
    /// An open workspace on another machine, by what tells it from the others.
    Away(String),
    /// What's Cellix's, or may be, and in no workspace that's known.
    Unplaced,
    Elsewhere,
}

/// What the page keeps while the layer is up.
#[derive(Default)]
pub struct Page {
    busy: Option<Busy>,
    /// Why no reading comes, while none does.
    failed: Option<String>,
    /// Readings taken, so a new one is drawn.
    pub readings: u64,
    pub by_cpu: bool,
    order: Vec<PathBuf>,
    /// The list as it stands.
    lines: Vec<Line>,
    pub picked: Option<Key>,
    /// The workspaces the person opened or shut.
    toggled: HashMap<PathBuf, bool>,
    /// The one opened for them: where the most was held when memory was first short.
    opened: Option<PathBuf>,
    /// When each reading came, with the share of the cores busy and of the memory held.
    history: VecDeque<(Instant, Option<f32>, Option<f32>)>,
    /// The job the person asked to stop, while the question is up.
    asking: Option<Asked>,
    /// The open workspaces on other machines, which no reading has.
    away: Vec<Away>,
    /// The boxes the person shut.
    shut: HashSet<ProcId>,
}

/// Why a stop answered for does nothing.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    Ended,
    /// It's another session's or workspace's now, or no longer one to stop from here.
    Changed,
}

/// A job asked about before it's stopped, as it was when asked.
pub struct Asked {
    pub id: ProcId,
    pub folder: PathBuf,
    /// The session that had it.
    pub socket: PathBuf,
    /// Which asking this is, of all there have been: what's seen of one question is no word
    /// of another.
    pub serial: u64,
    pub words: String,
    pub by: String,
    pub since: u64,
    pub memory: Load,
    /// What it was said a stop would ask to end.
    pub ends: Ends,
    /// Whether every name of that is said, not the first few.
    pub all: bool,
    /// Whether the keyboard is on Stop, not on Keep Running.
    pub on_stop: bool,
}

impl Page {
    /// The list as it stands.
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// The last reading.
    pub fn busy(&self) -> Option<&Busy> {
        self.busy.as_ref()
    }

    /// When each reading of the last ten minutes came, with the share of the cores busy and
    /// of the memory held.
    pub fn history(&self) -> &VecDeque<(Instant, Option<f32>, Option<f32>)> {
        &self.history
    }

    /// No reading comes: the numbers read before go, since they'd pass for new ones, and what
    /// the person chose stays for the next.
    pub fn fail(&mut self, why: &str) {
        self.failed = Some(why.to_string());
        self.busy = None;
        self.lines.clear();
        self.picked = None;
        self.asking = None;
    }

    /// The open workspaces that are on other machines. While the rows are `held`, one that's
    /// new waits for them.
    pub fn open_elsewhere(&mut self, away: Vec<Away>, held: bool) {
        if self.away == away {
            return;
        }
        self.away = away;
        if !(held || self.picked.is_some()) {
            self.relist();
        }
    }

    /// Why no reading comes.
    pub fn failed(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    /// A new reading, come at `now`. With `held`, the pointer on the list, the rows stand.
    pub fn take(&mut self, busy: Busy, held: bool, now: Instant) {
        // With no list yet there's nothing to hold, wherever the pointer rests.
        let held = (held || self.picked.is_some()) && !self.lines.is_empty();
        let machine = &busy.machine;
        let cpu = (machine.cpu)
            .filter(|_| machine.cores > 0)
            .map(|cpu| (cpu / f64::from(machine.cores)) as f32);
        let memory = machine.memory_total.zip(machine.memory_free);
        let memory = memory.map(|(total, free)| 1.0 - (free as f64 / total.max(1) as f64) as f32);
        self.history.push_back((now, cpu, memory));
        while (self.history.front())
            .is_some_and(|(then, ..)| now.saturating_duration_since(*then) >= HISTORY)
        {
            self.history.pop_front();
        }
        self.failed = None;
        self.busy = Some(busy);
        self.readings += 1;
        self.sort(held);
        if !held
            && self.opened.is_none()
            && let Some(busy) = &self.busy
            && busy.machine.short
        {
            self.opened = most(busy).map(|(at, ..)| busy.workspaces[at].folder.clone());
        }
        if !held {
            self.relist();
            return;
        }
        let fresh = self.listed();
        for line in &mut self.lines {
            if let Some(now) = fresh.iter().find(|now| now.key == line.key) {
                // One that's in another group by now stays as it was, where it was, till the
                // rows are let go: moved in place it would stand under the wrong heading.
                if now.under == line.under && now.depth == line.depth {
                    let room = line.room.take();
                    *line = now.clone();
                    line.room = room;
                }
                continue;
            }
            line.act = None;
            // What's gone from these three isn't known to have ended: a tab may have been
            // closed here or its link changed, sessions may have found their workspace, and a
            // box's marks may not have been read just then.
            let gone = match line.key {
                // Every way one of these goes: closed, linked anew, or found by the reading.
                Key::Away(_) => Some("has changed"),
                Key::Unplaced => Some("has changed"),
                Key::Box(_) => Some("can’t be read now"),
                _ => None,
            };
            if let Some(gone) = gone {
                line.ended = false;
                line.unsure = true;
                line.note = gone.to_string();
                line.why = None;
                continue;
            }
            // Gone from a reading that couldn't tell all, it isn't known to have ended.
            let unsure = (self.busy.as_ref()).is_some_and(|busy| {
                let of = busy.workspaces.iter().find(|w| w.folder == line.folder);
                busy.partial || of.is_some_and(|w| w.partial || !w.unknown.is_empty())
            });
            // Nor is a session that becomes known proof that one of the unknown has ended.
            let unknown = matches!(line.key, Key::Unknown(..));
            line.ended = !unsure && !unknown;
            line.unsure = !line.ended;
            if line.unsure {
                line.note = match unsure {
                    true => "can’t be read now",
                    false => "has changed",
                }
                .to_string();
            }
        }
    }

    /// Lists the rows anew, as at a press that opens or shuts, or once nothing holds them.
    fn relist(&mut self) {
        self.lines = self.listed();
        if (self.picked.as_ref()).is_some_and(|key| !self.lines.iter().any(|l| l.key == *key)) {
            self.picked = None;
        }
    }

    /// Orders the workspaces: the largest first, or, while the order is `held`, as they stood
    /// with new ones after them.
    fn sort(&mut self, held: bool) {
        let Some(busy) = &self.busy else {
            return;
        };
        let by_cpu = self.by_cpu;
        let size = |w: &Workspace| match by_cpu {
            true => w.load.cpu,
            false => w.load.ram().map(|m| m as f64),
        };
        let mut largest: Vec<&Workspace> = busy.workspaces.iter().collect();
        // Unknown last. Alike, as they're given.
        largest.sort_by(|a, b| {
            let (a, b) = (size(a).unwrap_or(-1.0), size(b).unwrap_or(-1.0));
            b.total_cmp(&a)
        });
        let largest = largest.into_iter().map(|w| w.folder.clone());
        if !held {
            self.order = largest.collect();
            return;
        }
        self.order
            .retain(|folder| busy.workspaces.iter().any(|w| w.folder == *folder));
        for folder in largest {
            if !self.order.contains(&folder) {
                self.order.push(folder);
            }
        }
    }

    pub fn order_by(&mut self, cpu: bool) {
        // Asked for: it's sorted anew, whatever holds it otherwise.
        self.by_cpu = cpu;
        self.sort(false);
        self.relist();
    }

    fn places(&self) -> impl Iterator<Item = &Workspace> {
        self.order.iter().filter_map(|folder| {
            let busy = self.busy.as_ref()?;
            busy.workspaces.iter().find(|w| w.folder == *folder)
        })
    }

    fn open(&self, folder: &Path) -> bool {
        let chosen = self.toggled.get(folder).copied();
        chosen.unwrap_or_else(|| self.opened.as_deref() == Some(folder))
    }

    /// The rows the last reading makes, top down.
    fn listed(&self) -> Vec<Line> {
        let Some(busy) = &self.busy else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        for place in self.places() {
            let folder = &place.folder;
            let open = self.open(folder);
            rows.push(Line {
                key: Key::Place(folder.clone()),
                folder: folder.clone(),
                unsure: false,
                depth: 0,
                name: name_of(folder),
                note: String::new(),
                icon: match open {
                    true => (Icon::ChevronDown, "▾"),
                    false => (Icon::ChevronRight, "▸"),
                },
                load: place.load,
                part: place.partial,
                ended: false,
                act: None,
                why: None,
                under: None,
                room: None,
            });
            if !open {
                continue;
            }
            for held in &place.sessions {
                rows.push(Line {
                    key: Key::Session(held.socket.clone()),
                    folder: folder.clone(),
                    unsure: false,
                    depth: 1,
                    name: held.name.clone(),
                    note: String::new(),
                    icon: match held.kind.as_str() {
                        "command" => (Icon::Terminal, "$"),
                        _ => (Icon::Agents, "◇"),
                    },
                    load: held.load,
                    part: false,
                    ended: false,
                    act: Some(Act::GoTo(folder.clone(), held.socket.clone())),
                    why: None,
                    under: None,
                    room: None,
                });
                rows.extend(held.jobs.iter().map(|job| Line {
                    key: Key::Job(job.id),
                    folder: folder.clone(),
                    unsure: false,
                    depth: 2,
                    name: job.words.clone(),
                    note: lasted(job.since.as_secs()),
                    icon: (Icon::Terminal, "$"),
                    load: job.load,
                    part: false,
                    ended: false,
                    act: ends_of(job).map(|_| Act::AskStop(job.id)),
                    why: why_of(job),
                    under: None,
                    room: None,
                }));
            }
            // What runs in these couldn't be told: they're named, with no figure of their own.
            let mut names: Vec<(&String, usize)> = Vec::new();
            for name in &place.unknown {
                match names.iter_mut().find(|(n, _)| *n == name) {
                    Some((_, count)) => *count += 1,
                    None => names.push((name, 1)),
                }
            }
            rows.extend(names.into_iter().map(|(name, count)| {
                Line {
                    key: Key::Unknown(folder.clone(), name.clone()),
                    folder: folder.clone(),
                    unsure: false,
                    depth: 1,
                    name: match count {
                        1 => name.clone(),
                        _ => format!("{name}, {count} of them"),
                    },
                    note: match count {
                        1 => "its work isn’t known",
                        _ => "their work isn’t known",
                    }
                    .to_string(),
                    icon: (Icon::Agents, "◇"),
                    load: Load::default(),
                    part: true,
                    ended: false,
                    act: None,
                    why: None,
                    under: None,
                    room: None,
                }
            }));
            let others = [
                (
                    Key::Own(folder.clone()),
                    "Cellix and its helpers",
                    place.own,
                ),
                (
                    Key::Folder(folder.clone()),
                    "Other in this folder",
                    place.folder_other,
                ),
            ];
            for (key, name, load) in others {
                if load.ram().unwrap_or(0) > 0 || load.unknown > 0 {
                    rows.push(Line {
                        key,
                        folder: folder.clone(),
                        unsure: false,
                        depth: 1,
                        name: name.to_string(),
                        note: String::new(),
                        icon: (Icon::More, "…"),
                        load,
                        part: false,
                        ended: false,
                        act: None,
                        why: None,
                        under: None,
                        room: None,
                    });
                }
            }
        }
        // Open here on this machine, and the reading has nothing of them: with the workspaces.
        let unlisted = (self.away.iter()).filter(|away| away.machine.is_none());
        rows.extend(unlisted.map(|a| away_line(a, 0, String::new())));
        for one in &busy.boxes {
            let inside: Vec<&Away> = (self.away.iter())
                .filter(|away| away.within == Some(one.id))
                .collect();
            let open = !self.shut.contains(&one.id);
            let icon = match (inside.is_empty(), open) {
                (true, _) => (Icon::More, "…"),
                (false, true) => (Icon::ChevronDown, "▾"),
                (false, false) => (Icon::ChevronRight, "▸"),
            };
            rows.push(Line {
                note: if one.load.resident.is_some() {
                    "Linux box · host RAM".into()
                } else {
                    "Linux box".into()
                },
                load: one.load,
                ..line(Key::Box(one.id), 0, box_name(one), icon)
            });
            if open {
                let note = format!("in {}", box_name(one));
                rows.extend(inside.into_iter().map(|a| Line {
                    under: Some(one.id),
                    ..away_line(a, 1, note.clone())
                }));
            }
        }
        if let Some(rest) = &busy.unplaced {
            rows.push(Line {
                load: rest.load,
                ..line(Key::Unplaced, 0, unplaced_name(rest), (Icon::More, "…"))
            });
        }
        rows.push(Line {
            note: "not Cellix’s".to_string(),
            load: busy.elsewhere,
            ..line(
                Key::Elsewhere,
                0,
                "Everything else".to_string(),
                (Icon::More, "…"),
            )
        });
        // Last, under a heading of their own: nothing of theirs is in any number above. One
        // whose box has gone from the reading is here too, and never missing.
        let here = |id: ProcId| busy.boxes.iter().any(|one| one.id == id);
        rows.extend(self.away.iter().filter_map(|away| {
            let machine = away.machine.as_ref()?;
            (!away.within.is_some_and(here)).then(|| away_line(away, 0, format!("on {machine}")))
        }));
        for line in &mut rows {
            line.room = line.why.clone().map(|why| (why, line.name.clone()));
        }
        rows
    }

    /// Picks the row `by` rows from the one picked, or the first; gives its place in the list.
    pub fn step(&mut self, by: isize) -> Option<usize> {
        let rows = &self.lines;
        let at = (self.picked.as_ref()).and_then(|k| rows.iter().position(|r| r.key == *k));
        let next = match at {
            Some(at) => at.saturating_add_signed(by).min(rows.len().checked_sub(1)?),
            None => 0,
        };
        let key = rows.get(next)?.key.clone();
        self.picked = Some(key);
        Some(next)
    }

    pub fn asked(&self) -> Option<&Asked> {
        self.asking.as_ref()
    }

    /// Puts up the question for the job `id`, where it may be stopped.
    pub fn ask_stop(&mut self, id: ProcId, serial: u64) {
        self.asking = self
            .find_job(id)
            .and_then(|(w, held, job)| Some((w, held, job, ends_of(job)?.clone())))
            .map(|(w, held, job, ends)| Asked {
                id,
                folder: w.folder.clone(),
                socket: held.socket.clone(),
                serial,
                words: job.words.clone(),
                by: held.name.clone(),
                since: job.since.as_secs(),
                memory: job.load,
                ends,
                all: false,
                on_stop: false,
            });
    }

    /// With no Stop on the screen, the keyboard is Keep Running's again.
    pub fn keep_answer(&mut self) {
        if let Some(asked) = &mut self.asking {
            asked.on_stop = false;
        }
    }

    /// Says every name in the question, where it left some out.
    pub fn say_all(&mut self) {
        if let Some(asked) = &mut self.asking {
            asked.all = true;
        }
    }

    /// Moves the keyboard between the question's buttons.
    pub fn other_answer(&mut self) {
        if let Some(asked) = &mut self.asking {
            asked.on_stop = !asked.on_stop;
        }
    }

    /// Takes the question down: the job to stop, where it was answered so and it's still the
    /// one asked about, in the same session of the same workspace, and may be stopped. With it
    /// goes what the question offered, never a later reading's: the order refuses another.
    pub fn answer(
        &mut self,
        stop: bool,
    ) -> Option<Result<(PathBuf, PathBuf, ProcId, u64), Refused>> {
        let asked = self.asking.take()?;
        stop.then(|| match self.find_job(asked.id) {
            None if self.busy.as_ref().is_some_and(incomplete) => Err(Refused::Changed),
            None => Err(Refused::Ended),
            Some((w, held, job))
                if w.folder == asked.folder
                    && held.socket == asked.socket
                    && ends_of(job).is_some() =>
            {
                Ok((asked.folder, asked.socket, asked.id, asked.ends.offer))
            }
            Some(_) => Err(Refused::Changed),
        })
    }

    fn find_job(&self, id: ProcId) -> Option<(&Workspace, &Held, &Job)> {
        let busy = self.busy.as_ref()?;
        busy.workspaces.iter().find_map(|w| {
            w.sessions.iter().find_map(|held| {
                let job = held.jobs.iter().find(|job| job.id == id)?;
                Some((w, held, job))
            })
        })
    }

    /// What Enter does on the row picked: a workspace opens or shuts, a session's tab comes
    /// forward, a job is asked about.
    pub fn entered(&self) -> Option<Act> {
        let key = self.picked.as_ref()?;
        match key {
            Key::Place(_) | Key::Box(_) => Some(Act::Pick(key.clone())),
            _ => (self.lines.iter())
                .find(|line| line.key == *key)
                .and_then(|line| line.act.clone()),
        }
    }

    /// A press on a row or on its area: picks it, and a workspace's opens or shuts it.
    pub fn press(&mut self, key: Key) {
        match &key {
            Key::Place(folder) => self.toggle(folder.clone()),
            Key::Box(id) => {
                if !self.shut.remove(id) {
                    self.shut.insert(*id);
                }
                self.relist();
            }
            _ => {}
        }
        self.picked = Some(key);
    }

    pub fn toggle(&mut self, folder: PathBuf) {
        let open = self.open(&folder);
        self.toggled.insert(folder, !open);
        self.relist();
    }
}

/// A row of the list.
#[derive(Clone)]
pub struct Line {
    pub key: Key,
    pub depth: u16,
    pub name: String,
    pub note: String,
    pub icon: (Icon, &'static str),
    pub load: Load,
    /// All that's said of it may be a part.
    pub part: bool,
    /// Its workspace; none for what isn't Cellix's.
    pub folder: PathBuf,
    /// Missing from a reading that couldn't tell all: it isn't known to have ended.
    pub unsure: bool,
    /// What it stood for has ended while the rows were held.
    pub ended: bool,
    /// What its button does, where it has one.
    pub act: Option<Act>,
    /// Why a job that runs has no Stop, said where it's pointed at or picked.
    pub why: Option<String>,
    /// The box it stands under.
    pub under: Option<ProcId>,
    /// What a terminal made room for: `why` and `name` as they were when the row was listed.
    /// Held rows keep it, so none under them moves as a reason comes and goes.
    pub room: Option<(String, String)>,
}

/// A row with nothing said of it but its name.
fn line(key: Key, depth: u16, name: String, icon: (Icon, &'static str)) -> Line {
    Line {
        key,
        depth,
        name,
        note: String::new(),
        icon,
        load: Load::default(),
        part: false,
        folder: PathBuf::new(),
        unsure: false,
        ended: false,
        act: None,
        why: None,
        under: None,
        room: None,
    }
}

/// The row of a workspace on another machine: its name, where it is and why it has no number.
fn away_line(away: &Away, depth: u16, note: String) -> Line {
    let key = Key::Away(away.key.clone());
    Line {
        note,
        act: Some(Act::Open(away.key.clone())),
        why: Some(away.why.says().to_string()),
        ..line(key, depth, away.name.clone(), (Icon::Globe, "○"))
    }
}

pub fn box_name(one: &LinuxBox) -> String {
    match one.kind {
        BoxKind::Vitrine => "Vitrine",
        BoxKind::OrbStack => "OrbStack",
    }
    .to_string()
}

/// What the row for what's in no workspace is called. "Not placed", not "in no workspace": one
/// may be a listed workspace's that can't be told for sure.
fn unplaced_name(rest: &Unplaced) -> String {
    let (what, many) = match (rest.sessions, rest.servers) {
        (0, 0) => ("processes", rest.processes),
        (0, servers) => ("servers", servers),
        (sessions, _) => ("sessions", sessions),
    };
    match rest.untold {
        0 => format!("Cellix {what} not placed · {many}"),
        // Not all of them are known to be Cellix's: the row says it of none.
        _ => format!("Processes not placed · {}", rest.processes),
    }
}

pub fn name_of(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or(folder.as_os_str());
    name.to_string_lossy().into_owned()
}

/// How long a job has run.
pub fn lasted(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{} min", seconds / 60),
        _ => format!("{} h", seconds / 3600),
    }
}

/// A size of memory or disk, as the system's own tools count a GB.
pub fn size(bytes: u64) -> String {
    let gib = bytes as f64 / GIB;
    if gib < 0.095 {
        return format!("{:.0} MB", bytes as f64 / (1024.0 * 1024.0));
    }
    let said = match gib < 10.0 {
        true => format!("{gib:.1}"),
        false if (gib - gib.round()).abs() < 0.05 => format!("{gib:.0}"),
        false => format!("{gib:.1}"),
    };
    format!("{said} GB")
}

/// A load's memory: unknown is said so, and a part is "at least".
pub fn memory_of(load: Load) -> String {
    match load.ram() {
        None => "not known".to_string(),
        Some(bytes) if load.unknown > 0 => format!("at least {}", size(bytes)),
        Some(bytes) => size(bytes),
    }
}

pub fn percent(cpu: f64, cores: u32) -> String {
    format!("{:.0}%", cpu / f64::from(cores.max(1)) * 100.0)
}

/// The job holding the most memory: its workspace's place, its session and itself.
pub fn most(busy: &Busy) -> Option<(usize, &Held, &Job)> {
    let jobs = busy.workspaces.iter().enumerate().flat_map(|(at, w)| {
        let sessions = w.sessions.iter();
        sessions.flat_map(move |s| s.jobs.iter().map(move |j| (at, s, j)))
    });
    jobs.filter(|(.., job)| job.load.ram().is_some())
        .max_by_key(|(.., job)| job.load.ram())
}

/// One area of the picture.
pub struct Area {
    pub name: String,
    pub value: f64,
    pub said: String,
    /// What a press on it picks.
    pub key: Option<Key>,
    pub look: Look,
    pub parts: Vec<Part>,
    /// How many workspaces and boxes it stands for.
    pub count: usize,
    /// Its number, of what the picture is by, may be a part of what there is.
    pub part: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Workspace,
    /// A Linux box of this machine.
    Box,
    Else,
    Free,
    /// What no number accounts for.
    Unknown,
}

#[derive(Clone)]
pub struct Part {
    /// Its number may be a part of what there is.
    pub part: bool,
    pub name: String,
    pub note: String,
    pub value: f64,
    pub hot: bool,
}

/// Whether what's said of a workspace's memory, or its CPU, leaves something out.
fn is_part(w: &Workspace, by_cpu: bool) -> bool {
    w.partial || lacks(w.load, by_cpu)
}

/// Whether some of a load's memory, or of its CPU, wasn't read.
fn lacks(load: Load, by_cpu: bool) -> bool {
    match by_cpu {
        true => load.cpu_unknown > 0,
        false => load.unknown > 0,
    }
}

/// The picture's areas, by memory or by cores, and what they are of; none where the machine
/// doesn't say the whole.
pub fn areas(page: &Page, busy: &Busy) -> Option<(f64, Vec<Area>)> {
    let machine = &busy.machine;
    let by_cpu = page.by_cpu;
    let whole = match by_cpu {
        true => machine.cpu.map(|_| f64::from(machine.cores.max(1)))?,
        false => machine.memory_total? as f64,
    };
    let value = |load: Load| match by_cpu {
        true => load.cpu,
        false => load.ram().map(|m| m as f64),
    };
    let part = |said: String, partial: bool| match partial {
        true => format!("at least {said}"),
        false => said,
    };
    let said = |value: f64| match by_cpu {
        true => percent(value, machine.cores),
        false => size(value as u64),
    };
    let biggest = most(busy);
    let area = |w: &Workspace, value: f64| {
        let parts = match &biggest {
            Some((at, _, job)) if busy.workspaces[*at].folder == w.folder => {
                parts(w, job.id, value, by_cpu, machine)
            }
            _ => Vec::new(),
        };
        Area {
            name: name_of(&w.folder),
            value,
            said: part(said(value), is_part(w, by_cpu)),
            key: Some(Key::Place(w.folder.clone())),
            look: Look::Workspace,
            parts,
            count: 1,
            part: is_part(w, by_cpu),
        }
    };
    let drawn: Vec<(&Workspace, f64)> = (page.places())
        .filter_map(|w| Some((w, value(w.load).filter(|v| *v > 0.0)?)))
        .collect();
    let apart = match drawn.len() > APART {
        true => APART - 1,
        false => drawn.len(),
    };
    let mut areas: Vec<Area> = drawn[..apart].iter().map(|(w, v)| area(w, *v)).collect();
    if apart < drawn.len() {
        let rest: f64 = drawn[apart..].iter().map(|(_, v)| v).sum();
        let some = drawn[apart..].iter().any(|(w, _)| is_part(w, by_cpu));
        areas.push(Area {
            part: some,
            name: format!("{} more", drawn.len() - apart),
            value: rest,
            said: part(said(rest), some),
            key: None,
            look: Look::Workspace,
            parts: Vec::new(),
            count: drawn.len() - apart,
        });
    }
    let mut held: f64 = drawn.iter().map(|(_, v)| v).sum();
    for one in &busy.boxes {
        let Some(v) = value(one.load).filter(|v| *v > 0.0) else {
            continue;
        };
        held += v;
        areas.push(Area {
            name: box_name(one),
            value: v,
            part: lacks(one.load, by_cpu),
            said: part(said(v), lacks(one.load, by_cpu)),
            key: Some(Key::Box(one.id)),
            look: Look::Box,
            parts: Vec::new(),
            count: 1,
        });
    }
    if let Some(rest) = &busy.unplaced
        && let Some(v) = value(rest.load).filter(|v| *v > 0.0)
    {
        held += v;
        areas.push(Area {
            name: "Not placed".to_string(),
            value: v,
            part: lacks(rest.load, by_cpu),
            said: part(said(v), lacks(rest.load, by_cpu)),
            key: Some(Key::Unplaced),
            look: Look::Workspace,
            parts: Vec::new(),
            count: 1,
        });
    }
    // A Mac process's RSS can include shared and cached pages. Show
    // shares of observed RSS alone, never stack them with free RAM.
    let rss = !by_cpu && machine.mac_ram.is_some();
    let free = match by_cpu {
        false if rss => None,
        true => machine.cpu.map(|cpu| (whole - cpu).max(0.0)),
        false => machine.memory_free.map(|m| m as f64),
    };
    // With nothing of it there is no area: none is drawn for a zero.
    let other = value(busy.elsewhere);
    if let Some(other) = other.filter(|other| *other > 0.0) {
        // Its CPU isn't added up: it's what's left of the machine's, and said so.
        let some = lacks(busy.elsewhere, by_cpu);
        let said = match by_cpu {
            true => format!("about {}", said(other)),
            false => part(said(other), some),
        };
        areas.push(Area {
            part: some,
            name: "Everything else".to_string(),
            value: other,
            said,
            key: Some(Key::Elsewhere),
            look: Look::Else,
            parts: Vec::new(),
            count: 1,
        });
    }
    if rss {
        let measured = held + other.unwrap_or_default();
        return (measured > 0.0).then_some((measured, areas));
    }
    // What's left of the whole is nobody's: it's drawn as not known.
    let left = whole - held - other.unwrap_or(0.0) - free.unwrap_or(0.0);
    if left > whole / 100.0 {
        areas.push(Area {
            name: "Not known".to_string(),
            part: false,
            value: left,
            said: said(left),
            key: None,
            look: Look::Unknown,
            parts: Vec::new(),
            count: 1,
        });
    }
    if let Some(free) = free {
        areas.push(Area {
            name: if by_cpu { "Idle" } else { "Free" }.to_string(),
            part: false,
            value: free,
            said: said(free),
            key: None,
            look: Look::Free,
            parts: Vec::new(),
            count: 1,
        });
    }
    Some((whole, areas))
}

/// What a workspace's area is made of, each piece with its name, the largest first: its
/// largest job, that job's agent itself and its other jobs, each other session, Cellix's own,
/// what else runs in the folder, and what couldn't be told.
fn parts(w: &Workspace, biggest: ProcId, whole: f64, by_cpu: bool, machine: &Machine) -> Vec<Part> {
    let value = |load: Load| match by_cpu {
        true => load.cpu.unwrap_or(0.0),
        false => load.ram().unwrap_or(0) as f64,
    };
    let amount = |value: f64| match by_cpu {
        true => percent(value, machine.cores),
        false => size(value as u64),
    };
    let mut parts = Vec::new();
    let push = |parts: &mut Vec<Part>, name: String, note: String, value: f64, hot, part| {
        if value > 0.0 {
            parts.push(Part {
                part,
                name,
                note,
                value,
                hot,
            });
        }
    };
    let plain = |parts: &mut Vec<Part>, name: String, value: f64, load: Load| {
        let some = lacks(load, by_cpu);
        let note = match some {
            true => format!("at least {}", amount(value)),
            false => amount(value),
        };
        push(parts, name, note, value, false, some);
    };
    for held in &w.sessions {
        match held.jobs.iter().find(|j| j.id == biggest) {
            Some(job) => {
                let v = value(job.load);
                let said = match by_cpu {
                    true => cpu_said(job.load, machine.cores, false).unwrap_or_default(),
                    false => memory_said(job.load, false),
                };
                let note = format!("{} · {said}", held.name);
                let hot = machine.short && !by_cpu;
                let some = lacks(job.load, by_cpu);
                push(&mut parts, job.words.clone(), note, v, hot, some);
                // What's left of the session holds its other jobs too.
                let itself = match held.jobs.len() {
                    1 => format!("{} itself", held.name),
                    _ => format!("{} and its other jobs", held.name),
                };
                plain(&mut parts, itself, value(held.load) - v, held.load);
            }
            None => plain(&mut parts, held.name.clone(), value(held.load), held.load),
        }
    }
    let own = "Cellix and its helpers".to_string();
    plain(&mut parts, own, value(w.own), w.own);
    let folder = "Other in this folder".to_string();
    plain(&mut parts, folder, value(w.folder_other), w.folder_other);
    let counted: f64 = parts.iter().map(|p| p.value).sum();
    // Under a hundredth of the area is rounding, not work nobody could tell.
    if whole - counted > whole / 100.0 {
        // Of a workspace that's a part of itself, what's left over is a part too.
        let some = is_part(w, by_cpu);
        let note = match some {
            true => format!("at least {}", amount(whole - counted)),
            false => amount(whole - counted),
        };
        let rest = "Not told".to_string();
        push(&mut parts, rest, note, whole - counted, false, some);
    }
    parts.sort_by(|a, b| b.value.total_cmp(&a.value));
    parts
}

/// Items drawn side by side, the largest first: two or more that can't say their name (`fits`)
/// go into one, made by `merged`, which stands after the rest. A lone one stays itself.
pub fn fold<T>(
    mut items: Vec<T>,
    value: impl Fn(&T) -> f64,
    fits: impl Fn(&T) -> bool,
    merged: impl FnOnce(&[T]) -> T,
) -> Vec<T> {
    items.sort_by(|a, b| value(b).total_cmp(&value(a)));
    if items.iter().filter(|item| !fits(item)).count() < 2 {
        return items;
    }
    let (mut out, small): (Vec<T>, Vec<T>) = items.into_iter().partition(|item| fits(item));
    out.push(merged(&small));
    out
}

/// The parts that stand for several.
pub fn more_parts(small: &[Part], by_cpu: bool, cores: u32) -> Part {
    let value: f64 = small.iter().map(|p| p.value).sum();
    let part = small.iter().any(|p| p.part);
    let amount = match by_cpu {
        true => percent(value, cores),
        false => size(value as u64),
    };
    Part {
        part,
        name: format!("{} more", small.len()),
        note: match part {
            true => format!("at least {amount}"),
            false => amount,
        },
        value,
        hot: small.iter().any(|p| p.hot),
    }
}

/// The areas that stand for several.
pub fn more_areas(small: &[Area], by_cpu: bool, cores: u32) -> Area {
    let value: f64 = small.iter().map(|a| a.value).sum();
    let count = small.iter().map(|a| a.count).sum();
    let part = small.iter().any(|a| a.part);
    let amount = match by_cpu {
        true => percent(value, cores),
        false => size(value as u64),
    };
    Area {
        count,
        part,
        name: format!("{count} more"),
        value,
        said: match part {
            true => format!("at least {amount}"),
            false => amount,
        },
        key: None,
        look: Look::Workspace,
        parts: Vec::new(),
    }
}

// No piece is drawn wider than one that holds more (#390): an area is as wide as its share and
// no wider for what it says, so its words stand where they fit and nowhere else.

/// A piece's figure as the rows it takes: whole, or where two are free with "about" or "at
/// least" over the size, or none. It never stands without that word. A piece says its name and
/// figure, its name, its figure or nothing, each where it fits.
pub fn figure_rows(said: &str, two: bool, fits: impl Fn(&str) -> bool) -> Vec<&str> {
    if fits(said) {
        return vec![said];
    }
    match split_size(said) {
        Some((how, size)) if two && fits(how) && fits(size) => vec![how, size],
        _ => Vec::new(),
    }
}

/// A size that's only about or at least one, as how sure it is and the size.
fn split_size(said: &str) -> Option<(&str, &str)> {
    (["about", "at least"].into_iter())
        .find_map(|how| Some((how, said.strip_prefix(how)?.strip_prefix(' ')?)))
}

/// The widths in whole cells, for the cell tier: each its floor, and the cells left over to the
/// largest remainders, an equal one to the wider. Rounding each end apart could give a piece more
/// cells than one that holds more, and a word judged by a fraction could be cut.
pub fn whole_cells(wides: &mut [f32]) {
    // A whole number that arithmetic left a hair under is that number.
    const HAIR: f32 = 1e-3;
    let total = wides.iter().sum::<f32>().round();
    let floors: Vec<f32> = wides.iter().map(|wide| (wide + HAIR).floor()).collect();
    let mut order: Vec<usize> = (0..wides.len()).collect();
    order.sort_by(|a, b| {
        let rest = |at: &usize| wides[*at] - floors[*at];
        rest(b)
            .total_cmp(&rest(a))
            .then(wides[*b].total_cmp(&wides[*a]))
    });
    let left = (total - floors.iter().sum::<f32>()).max(0.0) as usize;
    wides.copy_from_slice(&floors);
    for at in order.into_iter().take(left) {
        wides[at] += 1.0;
    }
}

/// A workspace's parts as its area draws them: none that holds nothing, the small ones in one,
/// and the one the headline is about kept out of those while its name fits the area.
pub fn drawn_parts(
    parts: &[Part],
    holds_name: impl Fn(&Part) -> bool,
    shows: impl Fn(&Part) -> bool,
    (by_cpu, cores): (bool, u32),
) -> Vec<Part> {
    let (hot, others): (Vec<Part>, Vec<Part>) = (parts.iter())
        .filter(|part| part.value > 0.0)
        .cloned()
        .partition(|part| part.hot && holds_name(part));
    let mut parts = fold(
        others,
        |part| part.value,
        shows,
        |small| more_parts(small, by_cpu, cores),
    );
    parts.extend(hot);
    parts.sort_by(|a, b| b.value.total_cmp(&a.value));
    parts
}

/// Each part's share of `across`. The hot one alone is made as wide as `needs` says, and only
/// where none holds more than it, so no part is ever wider than one that does.
pub fn part_widths(
    parts: &[Part],
    whole: f64,
    across: f32,
    needs: impl Fn(&Part) -> f32,
) -> Vec<f32> {
    // A partial workspace or an older reading can report a smaller
    // total than its children. Keep their paint and hits inside the group.
    let whole = whole.max(parts.iter().map(|p| p.value).sum());
    if whole <= 0.0 || across <= 0.0 {
        return vec![0.0; parts.len()];
    }
    let wides: Vec<f32> = (parts.iter())
        .map(|part| across * (part.value / whole) as f32)
        .collect();
    let most = parts.iter().map(|part| part.value).fold(0.0, f64::max);
    let room: f32 = wides.iter().sum();
    let least: Vec<f32> = (parts.iter())
        .map(
            |part| match part.hot && part.value >= most && needs(part) <= room {
                true => needs(part),
                false => 0.0,
            },
        )
        .collect();
    widths(&wides, &least)
}

/// `widths`, none under its `least`: the others give the room, each in proportion, and they
/// come to no more than they did. A zero stays zero. Where the minimums don't all fit, the
/// smallest go without, one by one.
pub fn widths(widths: &[f32], least: &[f32]) -> Vec<f32> {
    let across: f32 = widths.iter().sum();
    let mut least: Vec<f32> = (widths.iter().zip(least))
        .map(|(wide, least)| if *wide > 0.0 { *least } else { 0.0 })
        .collect();
    loop {
        let taken: f32 = least.iter().sum();
        // Each that shows and asks for no minimum keeps a column.
        let free = (widths.iter().zip(&least))
            .filter(|(wide, least)| **wide > 0.0 && **least == 0.0)
            .count();
        if taken + free as f32 <= across {
            break;
        }
        let smallest = (0..widths.len())
            .filter(|at| least[*at] > 0.0)
            .min_by(|a, b| widths[*a].total_cmp(&widths[*b]));
        match smallest {
            Some(at) => least[at] = 0.0,
            None => break,
        }
    }
    let mut held = vec![false; widths.len()];
    loop {
        let taken: f32 = (held.iter().zip(&least))
            .filter_map(|(held, least)| held.then_some(*least))
            .sum();
        let free: f32 = (held.iter().zip(widths))
            .filter_map(|(held, wide)| (!held).then_some(*wide))
            .sum();
        let scale = if free > 0.0 {
            (across - taken).max(0.0) / free
        } else {
            0.0
        };
        let mut again = false;
        for (at, wide) in widths.iter().enumerate() {
            if !held[at] && wide * scale < least[at] {
                held[at] = true;
                again = true;
            }
        }
        if !again {
            return (widths.iter().zip(&least).zip(&held))
                .map(|((wide, least), held)| if *held { *least } else { wide * scale })
                .collect();
        }
    }
}

impl Asked {
    /// The question's title.
    pub fn title(&self) -> String {
        format!("Stop {} in {}?", self.words, name_of(&self.folder))
    }

    /// Who started it and what it holds.
    pub fn started(&self) -> String {
        format!(
            "{} started it {} ago. It holds {}.",
            self.by,
            lasted(self.since),
            memory_of(self.memory)
        )
    }

    /// What's asked to end: the files that run, the first few of many, the compilers of the
    /// builds among them, and how many processes that is now.
    pub fn asks(&self) -> String {
        let ends = &self.ends;
        let hidden = self.hidden();
        let mut said: Vec<String> = ends.names[..ends.names.len() - hidden].to_vec();
        if hidden > 0 {
            said.push(format!("{hidden} more"));
        }
        said.extend((ends.compilers_of.iter()).map(|build| format!("{build}’s compilers")));
        let said = match said.as_slice() {
            [] => "it".to_string(),
            [one] => one.clone(),
            [one, other] => format!("{one} and {other}"),
            [first @ .., last] => format!("{}, and {last}", first.join(", ")),
        };
        let processes = match ends.processes {
            1 => "1 process".to_string(),
            many => format!("{many} processes"),
        };
        format!("Asks {said} to end: {processes} now.")
    }

    /// How many names the question leaves out till it's asked for them.
    pub fn hidden(&self) -> usize {
        match self.all {
            true => 0,
            false => self.ends.names.len().saturating_sub(NAMES),
        }
    }
}

/// The most names the question says before "and N more".
const NAMES: usize = 5;

/// What a stop of `job` would ask to end, where it's offered one.
fn ends_of(job: &Job) -> Option<&Ends> {
    match &job.stop {
        Some(Stop::Ends(ends)) if job.stops => Some(ends),
        _ => None,
    }
}

/// Why `job` has no Stop, where its reading says.
fn why_of(job: &Job) -> Option<String> {
    let Some(Stop::Not(why)) = &job.stop else {
        return None;
    };
    Some(match why {
        Why::Doubt => "Can’t be stopped just now: not all of this machine can be read".into(),
        Why::Tests => "Can’t be stopped here: its tests run programs Cellix doesn’t know. \
                       Go to its tab."
            .into(),
        Why::Interpreter(name) => format!("Runs in {name}: stop it from its agent’s tab"),
        Why::Unknown => "Runs a program Cellix doesn’t know: stop it from its agent’s tab".into(),
        Why::Cellix => "Runs Cellix itself: stop it there".into(),
        Why::Unconfirmed => "Can’t confirm which session holds it".into(),
        Why::AgentUnsure => "Its agent can’t be told from its work".into(),
        Why::System => "This Linux can’t stop one process for sure".into(),
        Why::Elsewhere => "Stop it from Cellix in the terminal, or from its agent’s tab".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_free_keeps_its_share_of_a_picture_that_comes_to_more() {
        let area = |value: f64, look| Area {
            name: String::new(),
            value,
            said: String::new(),
            key: None,
            look,
            parts: Vec::new(),
            count: 1,
            part: false,
        };
        let areas = [
            area(30.0, Look::Workspace),
            area(10.0, Look::Workspace),
            area(8.0, Look::Free),
        ];
        assert_eq!(shares(32.0, &areas), [0.5625, 0.1875, 0.25]);
        // With room for all, each is its own share.
        assert_eq!(shares(80.0, &areas), [0.375, 0.125, 0.1]);
    }

    #[test]
    fn a_workspace_elsewhere_stands_under_its_box_or_apart_and_is_in_no_sum() {
        let id = ProcId { pid: 9, started: 1 };
        let busy = Busy {
            boxes: vec![LinuxBox {
                id,
                kind: BoxKind::Vitrine,
                tie: None,
                load: Load::default(),
            }],
            unplaced: Some(Unplaced {
                sessions: 20,
                ..Unplaced::default()
            }),
            ..Busy::default()
        };
        let away = |name: &str, within| Away {
            key: name.to_string(),
            name: name.to_string(),
            machine: Some("lab".to_string()),
            within,
            why: crate::machine::Untold::NotRead,
        };
        let mut page = Page::default();
        page.take(busy, false, Instant::now());
        let gone = ProcId { pid: 8, started: 1 };
        let open = vec![
            away("maven", Some(id)),
            away("atlas", None),
            away("kite", Some(gone)),
        ];
        page.open_elsewhere(open, false);
        let rows: Vec<(&str, u16)> = (page.lines().iter())
            .map(|line| (line.name.as_str(), line.depth))
            .collect();
        assert_eq!(
            rows,
            [
                ("Vitrine", 0),
                ("maven", 1),
                ("Cellix sessions not placed · 20", 0),
                ("Everything else", 0),
                ("atlas", 0),
                ("kite", 0),
            ]
        );
        let maven = &page.lines()[1];
        assert_eq!(cells(maven, 10, false), ("–".into(), "–".into()));
        assert_eq!(maven.note, "in Vitrine");
        page.press(Key::Box(id));
        assert!(page.lines().iter().all(|line| line.name != "maven"));
    }

    #[test]
    fn a_held_row_of_a_box_or_of_what_is_elsewhere_or_unplaced_is_not_said_to_have_ended() {
        let id = ProcId { pid: 9, started: 1 };
        let busy = Busy {
            boxes: vec![LinuxBox {
                id,
                kind: BoxKind::Vitrine,
                tie: None,
                load: Load::default(),
            }],
            unplaced: Some(Unplaced {
                sessions: 1,
                ..Unplaced::default()
            }),
            ..Busy::default()
        };
        let atlas = Away {
            key: "atlas".to_string(),
            name: "atlas".to_string(),
            machine: Some("lab".to_string()),
            within: None,
            why: crate::machine::Untold::NotRead,
        };
        let mut page = Page::default();
        page.take(busy, false, Instant::now());
        page.open_elsewhere(vec![atlas], false);
        page.picked = Some(Key::Box(id));
        page.open_elsewhere(Vec::new(), true);
        page.take(Busy::default(), true, Instant::now());
        for (key, note) in [
            (Key::Box(id), "can’t be read now"),
            (Key::Unplaced, "has changed"),
            (Key::Away("atlas".to_string()), "has changed"),
        ] {
            let line = page.lines().iter().find(|line| line.key == key);
            let line = line.expect("held");
            assert!(!line.ended && line.unsure, "{note}");
            assert_eq!(line.note, note);
            assert!(line.act.is_none() && line.why.is_none(), "{note}");
        }
    }

    #[test]
    fn an_agent_is_itself_only_with_one_job_in_its_session() {
        let job = |pid| Job {
            id: ProcId { pid, started: 1 },
            words: "test".to_string(),
            since: Duration::ZERO,
            load: Load {
                memory: Some(100),
                ..Load::default()
            },
            stops: false,
            stop: None,
        };
        for (jobs, name) in [
            (vec![job(1)], "Claude 1 itself"),
            (vec![job(1), job(2)], "Claude 1 and its other jobs"),
        ] {
            let w = Workspace {
                sessions: vec![Held {
                    socket: PathBuf::new(),
                    name: "Claude 1".to_string(),
                    kind: "claude".to_string(),
                    load: Load {
                        memory: Some(1000),
                        ..Load::default()
                    },
                    jobs,
                }],
                ..Workspace::default()
            };
            let parts = parts(&w, job(1).id, 1000.0, false, &Machine::default());
            let names: Vec<&str> = parts.iter().map(|part| part.name.as_str()).collect();
            assert_eq!(names, [name, "test"]);
        }
    }

    fn read(memory: u64, cpu: f64, unknown: usize, cpu_unknown: usize) -> Load {
        Load {
            cpu: Some(cpu),
            memory: Some(memory << 30),
            resident: None,
            unknown,
            cpu_unknown,
        }
    }

    #[test]
    fn a_part_is_said_to_be_one_in_the_list_and_in_the_picture() {
        for (unknown, cpu_unknown) in [(1, 0), (0, 1)] {
            let id = ProcId { pid: 9, started: 1 };
            let mut busy = Busy {
                boxes: vec![LinuxBox {
                    id,
                    kind: BoxKind::Vitrine,
                    tie: None,
                    load: read(2, 1.0, unknown, cpu_unknown),
                }],
                elsewhere: read(4, 1.0, unknown, cpu_unknown),
                ..Busy::default()
            };
            busy.machine.cores = 8;
            busy.machine.cpu = Some(4.0);
            busy.machine.memory_total = Some(32 << 30);
            busy.machine.memory_free = Some(8 << 30);
            for by_cpu in [false, true] {
                let some = if by_cpu { cpu_unknown } else { unknown } > 0;
                let mut page = Page::default();
                page.take(busy.clone(), false, Instant::now());
                page.order_by(by_cpu);
                let (_, areas) = areas(&page, &busy).expect("drawn");
                let boxed = areas.iter().find(|a| a.look == Look::Box).expect("box");
                assert_eq!(boxed.said.starts_with("at least"), some, "{by_cpu}");
                let row = page.lines().iter().find(|l| l.key == Key::Box(id));
                let (memory, cpu) = cells(row.expect("row"), 8, false);
                let listed = if by_cpu { cpu } else { memory };
                assert_eq!(listed.starts_with("at least"), some, "{listed}");
                let rest = areas.iter().find(|a| a.look == Look::Else).expect("else");
                let starts = match by_cpu {
                    true => "about",
                    false if some => "at least",
                    false => "4",
                };
                assert!(rest.said.starts_with(starts), "{}", rest.said);
                let folded: Vec<Area> = areas.into_iter().filter(|a| a.look == Look::Box).collect();
                let more = more_areas(&folded, by_cpu, 8);
                assert_eq!(more.said.starts_with("at least"), some, "{}", more.said);
            }
        }
    }

    #[test]
    fn widths_give_out_no_more_than_there_is_and_keep_what_is_free() {
        let out = widths(&[5.0, 5.0, 5.0], &[7.0, 8.0, 10.0]);
        assert!(out.iter().sum::<f32>() <= 15.0, "{out:?}");
        assert_eq!(widths(&[10.0, 0.0], &[0.0, 8.0]), [10.0, 0.0]);
        let area = |look, value| Area {
            count: 1,
            part: false,
            name: String::new(),
            value,
            said: String::new(),
            key: None,
            look,
            parts: Vec::new(),
        };
        // What's free keeps its true share, also where the pieces come to more than there is.
        for held in [10.0, 30.0] {
            let areas = [area(Look::Free, 90.0), area(Look::Else, held)];
            assert_eq!(shares(100.0, &areas), [0.9, 0.1], "{held}");
        }
    }

    #[test]
    fn whole_cells_keep_the_order_and_the_total() {
        for step in 1..400 {
            let across = 20.0 + step as f32 * 0.37;
            let shares = [0.35, 0.2, 0.197, 0.11, 0.1, 0.043];
            let mut wides: Vec<f32> = shares.iter().map(|share| across * share).collect();
            let total = wides.iter().sum::<f32>().round();
            whole_cells(&mut wides);
            assert_eq!(wides.iter().sum::<f32>(), total);
            assert!(wides.iter().all(|wide| wide.fract() == 0.0), "{wides:?}");
            assert!(wides.windows(2).all(|two| two[0] >= two[1]), "{wides:?}");
        }
    }

    #[test]
    fn a_size_at_least_or_about_never_stands_bare() {
        let room = |wide: usize| move |words: &str| words.len() <= wide;
        for said in ["at least 1.1 GB", "about 6.9 GB"] {
            let (how, size) = split_size(said).unwrap();
            for wide in 0..20 {
                for two in [false, true] {
                    let rows = figure_rows(said, two, room(wide));
                    assert!(
                        rows.is_empty() || rows == [said] || rows == [how, size],
                        "{wide}: {rows:?}"
                    );
                }
            }
        }
        assert_eq!(figure_rows("3.7 GB", false, room(6)), ["3.7 GB"]);
    }

    #[test]
    fn no_part_is_drawn_wider_than_one_that_holds_more() {
        let part = |name: &str, value: f64, hot: bool| Part {
            part: false,
            name: name.into(),
            note: String::new(),
            value,
            hot,
        };
        let ordered = |parts: &[Part], wides: &[f32]| {
            for (a, wa) in parts.iter().zip(wides) {
                for (b, wb) in parts.iter().zip(wides) {
                    assert!(a.value <= b.value || wa >= wb, "{wides:?}");
                }
            }
        };
        for hot in 0..4 {
            let parts: Vec<Part> = [6.1, 2.4, 1.5, 0.1]
                .into_iter()
                .enumerate()
                .map(|(at, value)| part("p", value, at == hot))
                .collect();
            for needs in [1.0, 40.0, 70.0, 200.0] {
                for total in [10.1, 3.4, 0.0] {
                    let widths = part_widths(&parts, total, 101.0, |_| needs);
                    ordered(&parts, &widths);
                    assert!(widths.iter().sum::<f32>() <= 101.001, "{widths:?}");
                }
            }
        }
    }

    #[test]
    fn the_hot_part_keeps_its_name_and_a_part_with_nothing_has_no_piece() {
        let part = |name: &str, value: f64, hot: bool| Part {
            part: false,
            name: name.into(),
            note: String::new(),
            value,
            hot,
        };
        let parts = [
            part("cargo test", 6.1, true),
            part("Codex 1", 2.4, false),
            part("rest", 1.5, false),
            part("idle", 0.0, false),
        ];
        let drawn = drawn_parts(&parts, |_| true, |_| false, (false, 10));
        let names: Vec<&str> = drawn.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["cargo test", "2 more"]);
    }

    #[test]
    fn an_idle_cpu_draws_no_area_for_what_uses_none() {
        let mut busy = Busy {
            elsewhere: read(4, 0.0, 0, 0),
            ..Busy::default()
        };
        busy.machine.cores = 8;
        busy.machine.cpu = Some(0.0);
        let mut page = Page::default();
        page.take(busy.clone(), false, Instant::now());
        page.order_by(true);
        let (_, areas) = areas(&page, &busy).expect("drawn");
        assert!(areas.iter().all(|a| a.look != Look::Else));
    }

    #[test]
    fn held_rows_keep_their_groups_as_a_box_comes_and_goes() {
        let id = ProcId { pid: 9, started: 1 };
        let boxed = Busy {
            boxes: vec![LinuxBox {
                id,
                kind: BoxKind::Vitrine,
                tie: None,
                load: Load::default(),
            }],
            ..Busy::default()
        };
        let maven = |within| Away {
            key: "maven".to_string(),
            name: "maven".to_string(),
            machine: Some("lab".to_string()),
            within,
            why: crate::machine::Untold::NotRead,
        };
        let shown = |page: &Page| -> Vec<(String, u16)> {
            (page.lines().iter())
                .map(|line| (line.name.clone(), line.depth))
                .collect()
        };
        // Its box's ID comes late.
        let mut page = Page::default();
        page.take(boxed.clone(), false, Instant::now());
        page.open_elsewhere(vec![maven(None)], false);
        let outside = shown(&page);
        page.picked = Some(Key::Away("maven".to_string()));
        page.open_elsewhere(vec![maven(Some(id))], true);
        page.take(boxed.clone(), true, Instant::now());
        assert_eq!(shown(&page), outside);
        // And the box goes from under the pointer: what stood in it stays under its row.
        let mut page = Page::default();
        page.take(boxed, false, Instant::now());
        page.open_elsewhere(vec![maven(Some(id))], false);
        let inside = shown(&page);
        page.picked = Some(Key::Away("maven".to_string()));
        page.take(Busy::default(), true, Instant::now());
        assert_eq!(shown(&page), inside);
    }

    #[test]
    fn a_workspace_the_reading_lacks_stands_with_the_workspaces_and_untold_names_nobody() {
        let busy = Busy {
            unplaced: Some(Unplaced {
                sessions: 2,
                processes: 9,
                untold: 1,
                ..Unplaced::default()
            }),
            ..Busy::default()
        };
        let quill = Away {
            key: "quill".to_string(),
            name: "quill".to_string(),
            machine: None,
            within: None,
            why: crate::machine::Untold::NotListed,
        };
        let mut page = Page::default();
        page.take(busy, false, Instant::now());
        page.open_elsewhere(vec![quill], false);
        let names: Vec<&str> = (page.lines().iter())
            .map(|line| line.name.as_str())
            .collect();
        assert_eq!(
            names,
            ["quill", "Processes not placed · 9", "Everything else"]
        );
    }

    #[test]
    fn a_local_workspace_stands_above_those_elsewhere_and_found_is_not_said_closed() {
        let away = |name: &str, machine: Option<&str>| Away {
            key: name.to_string(),
            name: name.to_string(),
            machine: machine.map(str::to_string),
            within: None,
            why: crate::machine::Untold::NotListed,
        };
        let mut page = Page::default();
        page.take(Busy::default(), false, Instant::now());
        let open = vec![away("atlas", Some("lab")), away("quill", None)];
        page.open_elsewhere(open, false);
        let names = |page: &Page| -> Vec<String> {
            page.lines().iter().map(|line| line.name.clone()).collect()
        };
        assert_eq!(names(&page), ["quill", "Everything else", "atlas"]);
        // The reading finds it while its row is picked: it leaves what's open elsewhere.
        page.picked = Some(Key::Away("quill".to_string()));
        page.open_elsewhere(vec![away("atlas", Some("lab"))], true);
        for _ in 0..2 {
            page.take(Busy::default(), true, Instant::now());
            let key = Key::Away("quill".to_string());
            let line = page.lines().iter().find(|line| line.key == key);
            assert_eq!(line.expect("held").note, "has changed");
        }
    }

    #[test]
    fn what_is_not_told_of_a_partial_workspace_is_said_to_be_a_part() {
        for (unknown, cpu_unknown) in [(1, 0), (0, 1)] {
            let w = Workspace {
                load: read(10, 2.0, unknown, cpu_unknown),
                sessions: vec![Held {
                    socket: PathBuf::new(),
                    name: "Claude 1".to_string(),
                    kind: "claude".to_string(),
                    load: read(1, 0.5, 0, 0),
                    jobs: Vec::new(),
                }],
                ..Workspace::default()
            };
            let id = ProcId { pid: 1, started: 1 };
            for by_cpu in [false, true] {
                let whole = if by_cpu { 2.0 } else { (10u64 << 30) as f64 };
                let some = if by_cpu { cpu_unknown } else { unknown } > 0;
                let parts = parts(&w, id, whole, by_cpu, &Machine::default());
                let rest = parts.iter().find(|p| p.name == "Not told").expect("left");
                assert_eq!(rest.note.starts_with("at least"), some, "{}", rest.note);
                let more = more_parts(&parts, by_cpu, 8);
                assert_eq!(more.note.starts_with("at least"), some, "{}", more.note);
            }
        }
    }

    #[test]
    fn two_or_more_that_cannot_say_their_names_stand_as_one() {
        let folded = |items: &[u32]| {
            fold(
                items.to_vec(),
                |v| f64::from(*v),
                |v| *v >= 10,
                |small| 100 + small.len() as u32,
            )
        };
        assert_eq!(folded(&[3, 30, 2, 20]), [30, 20, 102]);
        assert_eq!(folded(&[3, 30, 20]), [30, 20, 3]);
    }

    #[test]
    fn a_narrow_one_is_widened_and_the_others_give_the_room() {
        assert_eq!(
            widths(&[60.0, 30.0, 10.0], &[0.0, 0.0, 40.0]),
            [40.0, 20.0, 40.0]
        );
        assert_eq!(widths(&[60.0, 40.0], &[0.0, 0.0]), [60.0, 40.0]);
    }

    #[test]
    fn the_workspaces_are_said_to_pass_what_is_in_use_only_when_they_do() {
        const G: u64 = 1024 * 1024 * 1024;
        let mut busy = Busy::default();
        busy.machine.memory_total = Some(32 * G);
        busy.machine.memory_free = Some(8 * G);
        busy.memory_is = MemoryIs::Footprint;
        assert_eq!(busy.machine.swap_used, None);
        let mut at = |gib: u64| {
            let mut one = Workspace::default();
            one.load.memory = Some(gib * G);
            busy.workspaces = vec![one];
            over(&busy, false)
        };
        assert_eq!(at(24), None);
        for held in [25, 33] {
            let said = at(held).expect("said");
            assert!(said.contains("more than the 24 GB in use"), "{said}");
            assert!(said.contains("can include"), "{said}");
        }
    }
}
