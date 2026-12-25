//! The layer's Machine tab (#381): how busy this machine is and whose work it is. A headline
//! that says whether anything is short, a picture of the memory (or the cores) by who holds
//! it, the machine's totals, and a list of the workspaces, their agents and their jobs.
//!
//! Numbers change at every reading, and a row mustn't move from under the pointer: while the
//! pointer is on the list or a row is picked, the rows stand. Their numbers follow each
//! reading, a row whose thing has ended stays where it is and says so, nothing opens by
//! itself, and what's new waits. A press acts only on what the window showed at that place.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cellix_render::{Bounds, Icon, Rect, Rgb, Style};

use super::{Hit, Ink, NOTE, Named, TITLE, filter_chip, font};
use crate::machine::{Busy, Held, Job, Load, ProcId, Workspace};
use crate::theme::mix;

/// What the small graphs go back.
const HISTORY: Duration = Duration::from_secs(600);
/// The most workspaces the picture draws each by itself; past that, the rest are one area.
const APART: usize = 6;
/// Under this many columns the page is narrow.
const NARROW: u16 = 90;
/// The columns of a memory number and of a CPU number, right-aligned.
const MEMORY_COL: u16 = 16;
const CPU_COL: u16 = 12;
/// The columns a row's button stands in.
const ACT_COL: u16 = 14;
/// The fewest columns of a name a narrow row keeps beside its button.
const LEAST_NAME: u16 = 10;
const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

/// A row of the list, and an area of the picture that stands for one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Place(PathBuf),
    Session(PathBuf),
    Job(ProcId),
    Own(PathBuf),
    Folder(PathBuf),
    Elsewhere,
}

/// What the page keeps while the layer is up.
#[derive(Default)]
pub struct Page {
    busy: Option<Busy>,
    /// Readings taken, so a new one is drawn.
    pub(crate) readings: u64,
    pub(crate) by_cpu: bool,
    order: Vec<PathBuf>,
    /// The list as it stands.
    lines: Vec<Line>,
    pub(crate) picked: Option<Key>,
    /// The workspaces the person opened or shut.
    toggled: HashMap<PathBuf, bool>,
    /// The one opened for them: where the most was held when memory was first short.
    opened: Option<PathBuf>,
    /// When each reading came, with the share of the cores busy and of the memory held.
    history: VecDeque<(Instant, Option<f32>, Option<f32>)>,
    /// The job the person asked to stop, while the question is up.
    asking: Option<Asked>,
}

/// Why a stop answered for does nothing.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    Ended,
    /// It's another session's or workspace's now, or no longer one to stop from here.
    Changed,
}

/// A job asked about before it's stopped, as it was when asked.
pub(crate) struct Asked {
    pub id: ProcId,
    pub folder: PathBuf,
    /// The session that had it.
    socket: PathBuf,
    /// Which asking this is, of all there have been: what's seen of one question is no word
    /// of another.
    pub serial: u64,
    words: String,
    by: String,
    since: u64,
    memory: Load,
    /// Whether the keyboard is on Stop, not on Keep Running.
    pub on_stop: bool,
}

impl Page {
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
            match fresh.iter().find(|now| now.key == line.key) {
                Some(now) => *line = now.clone(),
                None => {
                    line.ended = true;
                    line.act = None;
                }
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
            false => w.load.memory.map(|m| m as f64),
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

    pub(crate) fn order_by(&mut self, cpu: bool) {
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
                depth: 0,
                name: name_of(folder),
                note: String::new(),
                icon: match open {
                    true => (Icon::ChevronDown, "▾"),
                    false => (Icon::ChevronRight, "▸"),
                },
                load: place.load,
                ended: false,
                act: None,
            });
            if !open {
                continue;
            }
            for held in &place.sessions {
                rows.push(Line {
                    key: Key::Session(held.socket.clone()),
                    depth: 1,
                    name: held.name.clone(),
                    note: String::new(),
                    icon: match held.kind.as_str() {
                        "command" => (Icon::Terminal, "$"),
                        _ => (Icon::Agents, "◇"),
                    },
                    load: held.load,
                    ended: false,
                    act: Some(Hit::GoTo(folder.clone(), held.socket.clone())),
                });
                rows.extend(held.jobs.iter().map(|job| Line {
                    key: Key::Job(job.id),
                    depth: 2,
                    name: job.words.clone(),
                    note: lasted(job.since.as_secs()),
                    icon: (Icon::Terminal, "$"),
                    load: job.load,
                    ended: false,
                    act: job.stops.then_some(Hit::AskStop(job.id)),
                }));
            }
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
                if load.memory.unwrap_or(0) > 0 || load.unknown > 0 {
                    rows.push(Line {
                        key,
                        depth: 1,
                        name: name.to_string(),
                        note: String::new(),
                        icon: (Icon::More, "…"),
                        load,
                        ended: false,
                        act: None,
                    });
                }
            }
        }
        // A program that starts and ends between two readings is counted in nothing of
        // Cellix's, so its CPU is here. Memory is what's held at the reading.
        let note = match busy.elsewhere.cpu {
            Some(_) => "not Cellix’s, and programs that ran only a moment",
            None => "not Cellix’s",
        };
        rows.push(Line {
            key: Key::Elsewhere,
            depth: 0,
            name: "Everything else".to_string(),
            note: note.to_string(),
            icon: (Icon::More, "…"),
            load: busy.elsewhere,
            ended: false,
            act: None,
        });
        rows
    }

    /// Picks the row `by` rows from the one picked, or the first; gives its place in the list.
    pub(crate) fn step(&mut self, by: isize) -> Option<usize> {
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

    pub(crate) fn asked(&self) -> Option<&Asked> {
        self.asking.as_ref()
    }

    /// Puts up the question for the job `id`, where it may be stopped.
    pub(crate) fn ask_stop(&mut self, id: ProcId, serial: u64) {
        self.asking = self
            .find_job(id)
            .filter(|(.., job)| job.stops)
            .map(|(w, held, job)| Asked {
                id,
                folder: w.folder.clone(),
                socket: held.socket.clone(),
                serial,
                words: job.words.clone(),
                by: held.name.clone(),
                since: job.since.as_secs(),
                memory: job.load,
                on_stop: false,
            });
    }

    /// With no Stop on the screen, the keyboard is Keep Running's again.
    pub(crate) fn keep_answer(&mut self) {
        if let Some(asked) = &mut self.asking {
            asked.on_stop = false;
        }
    }

    /// Moves the keyboard between the question's buttons.
    pub(crate) fn other_answer(&mut self) {
        if let Some(asked) = &mut self.asking {
            asked.on_stop = !asked.on_stop;
        }
    }

    /// Takes the question down: the job to stop, where it was answered so and it's still the
    /// one asked about, in the same session of the same workspace, and may be stopped.
    pub(crate) fn answer(
        &mut self,
        stop: bool,
    ) -> Option<Result<(PathBuf, PathBuf, ProcId), Refused>> {
        let asked = self.asking.take()?;
        stop.then(|| match self.find_job(asked.id) {
            None => Err(Refused::Ended),
            Some((w, held, job))
                if w.folder == asked.folder && held.socket == asked.socket && job.stops =>
            {
                Ok((asked.folder, asked.socket, asked.id))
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
    pub(crate) fn entered(&self) -> Option<Hit> {
        let key = self.picked.as_ref()?;
        match key {
            Key::Place(_) => Some(Hit::Machine(key.clone())),
            _ => (self.lines.iter())
                .find(|line| line.key == *key)
                .and_then(|line| line.act.clone()),
        }
    }

    /// A press on a row or on its area: picks it, and a workspace's opens or shuts it.
    pub(crate) fn press(&mut self, key: Key) {
        if let Key::Place(folder) = &key {
            self.toggle(folder.clone());
        }
        self.picked = Some(key);
    }

    pub(crate) fn toggle(&mut self, folder: PathBuf) {
        let open = self.open(&folder);
        self.toggled.insert(folder, !open);
        self.relist();
    }
}

/// A row of the list.
#[derive(Clone)]
pub(crate) struct Line {
    pub key: Key,
    depth: u16,
    name: String,
    note: String,
    icon: (Icon, &'static str),
    load: Load,
    /// What it stood for has ended while the rows were held.
    ended: bool,
    /// What its button does, where it has one.
    act: Option<Hit>,
}

fn name_of(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or(folder.as_os_str());
    name.to_string_lossy().into_owned()
}

/// How long a job has run.
fn lasted(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{} min", seconds / 60),
        _ => format!("{} h", seconds / 3600),
    }
}

/// A size of memory or disk, as the system's own tools count a GB.
pub(crate) fn size(bytes: u64) -> String {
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
fn memory_of(load: Load) -> String {
    match load.memory {
        None => "not known".to_string(),
        Some(bytes) if load.unknown > 0 => format!("at least {}", size(bytes)),
        Some(bytes) => size(bytes),
    }
}

fn percent(cpu: f64, cores: u32) -> String {
    format!("{:.0}%", cpu / f64::from(cores.max(1)) * 100.0)
}

/// The job holding the most memory: its workspace's place, its session and itself.
fn most(busy: &Busy) -> Option<(usize, &Held, &crate::machine::Job)> {
    let jobs = busy.workspaces.iter().enumerate().flat_map(|(at, w)| {
        let sessions = w.sessions.iter();
        sessions.flat_map(move |s| s.jobs.iter().map(move |j| (at, s, j)))
    });
    jobs.filter(|(.., job)| job.load.memory.is_some())
        .max_by_key(|(.., job)| job.load.memory)
}

/// One area of the picture.
struct Area {
    name: String,
    value: f64,
    said: String,
    /// What a press on it picks.
    key: Option<Key>,
    look: Look,
    parts: Vec<Part>,
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Workspace,
    Else,
    Free,
    /// What no number accounts for.
    Unknown,
}

struct Part {
    name: String,
    note: String,
    value: f64,
    hot: bool,
}

/// The picture's areas, by memory or by cores, and what they are of; none where the machine
/// doesn't say the whole.
fn areas(page: &Page, busy: &Busy, narrow: bool) -> Option<(f64, Vec<Area>)> {
    let machine = &busy.machine;
    let by_cpu = page.by_cpu;
    let whole = match by_cpu {
        true => machine.cpu.map(|_| f64::from(machine.cores.max(1)))?,
        false => machine.memory_total? as f64,
    };
    let value = |load: Load| match by_cpu {
        true => load.cpu,
        false => load.memory.map(|m| m as f64),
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
            said: part(said(value), w.load.unknown > 0),
            key: Some(Key::Place(w.folder.clone())),
            look: Look::Workspace,
            parts,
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
        areas.push(Area {
            name: format!("{} more", drawn.len() - apart),
            value: rest,
            said: part(
                said(rest),
                drawn[apart..].iter().any(|(w, _)| w.load.unknown > 0),
            ),
            key: None,
            look: Look::Workspace,
            parts: Vec::new(),
        });
    }
    let held: f64 = drawn.iter().map(|(_, v)| v).sum();
    let free = match by_cpu {
        true => machine.cpu.map(|cpu| (whole - cpu).max(0.0)),
        false => machine.memory_free.map(|m| m as f64),
    };
    let other = value(busy.elsewhere);
    if let Some(other) = other {
        areas.push(Area {
            name: if narrow { "Else" } else { "Everything else" }.to_string(),
            value: other,
            said: match by_cpu {
                true => said(other),
                false => format!("about {}", said(other)),
            },
            key: Some(Key::Elsewhere),
            look: Look::Else,
            parts: Vec::new(),
        });
    }
    // What's left of the whole is nobody's: it's drawn as not known.
    let left = whole - held - other.unwrap_or(0.0) - free.unwrap_or(0.0);
    if left > whole / 100.0 {
        areas.push(Area {
            name: "Not known".to_string(),
            value: left,
            said: said(left),
            key: None,
            look: Look::Unknown,
            parts: Vec::new(),
        });
    }
    if let Some(free) = free {
        areas.push(Area {
            name: if by_cpu { "Idle" } else { "Free" }.to_string(),
            value: free,
            said: said(free),
            key: None,
            look: Look::Free,
            parts: Vec::new(),
        });
    }
    Some((whole, areas))
}

/// What a workspace's area is made of: its largest job, the rest of that job's session, each
/// other session, and the rest of the workspace.
fn parts(
    w: &Workspace,
    biggest: ProcId,
    whole: f64,
    by_cpu: bool,
    machine: &crate::machine::Machine,
) -> Vec<Part> {
    let value = |load: Load| match by_cpu {
        true => load.cpu.unwrap_or(0.0),
        false => load.memory.unwrap_or(0) as f64,
    };
    let mut parts = Vec::new();
    let push = |parts: &mut Vec<Part>, name: &str, note: &str, value: f64, hot| {
        if value > 0.0 {
            parts.push(Part {
                name: name.to_string(),
                note: note.to_string(),
                value,
                hot,
            });
        }
    };
    let holds = |held: &&Held| held.jobs.iter().any(|j| j.id == biggest);
    for held in w.sessions.iter().filter(holds) {
        let job = held.jobs.iter().find(|j| j.id == biggest);
        if let Some(job) = job {
            let v = value(job.load);
            let amount = match by_cpu {
                true => percent(v, machine.cores),
                false => memory_of(job.load),
            };
            let note = format!("{} · {amount}", held.name);
            push(&mut parts, &job.words, &note, v, machine.short && !by_cpu);
            push(&mut parts, "", "", value(held.load) - v, false);
        }
    }
    for held in w.sessions.iter().filter(|h| !holds(h)) {
        push(&mut parts, &held.name, "", value(held.load), false);
    }
    let counted: f64 = parts.iter().map(|p| p.value).sum();
    push(&mut parts, "", "", whole - counted, false);
    parts
}

/// Draws the page from row 0 of `ink`'s area between `x` and `right`: how many rows it has,
/// and on which of them the list starts.
pub(super) fn draw(ink: &mut Ink, (x, right): (u16, u16), page: &Page, here: &str) -> (u16, u16) {
    let theme = ink.theme;
    let quiet = theme.secondary_words();
    let narrow = right.saturating_sub(x) < NARROW;
    let end = ink.words((x, 0), "Machine", (theme.heading, true, TITLE), right);
    let after = (end + 2.0).ceil() as u16;
    let Some(busy) = &page.busy else {
        ink.words(
            (x, 2),
            "Looking at this machine…",
            (quiet, false, 100),
            right,
        );
        return (3, 3);
    };
    let machine = &busy.machine;
    let total = machine.memory_total.map(size);
    let cores = format!("{} cores", machine.cores);
    let what = [
        Some(here.to_string()).filter(|_| !narrow),
        total,
        Some(cores),
    ];
    let what = what.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    ink.words((after, 0), &what, (quiet, false, 100), right);
    let mut r = 2;
    r = headline(ink, (x, r, right), busy, narrow);
    r += 1;
    // Narrow, the switch stands alone: the chart needs no title of its own there.
    if !narrow {
        let title = match page.by_cpu {
            true => "CPU, by who is using it",
            false => "Memory, by who holds it",
        };
        ink.words((x, r), title, (quiet, true, NOTE), right);
    }
    let wide = |w: &str| ink.measure.width(w, font(NOTE, false)) + 2.0;
    let start = f32::from(right) - wide("Memory") - wide("CPU") - 1.0;
    for (at, name, cpu) in [
        (start, "Memory", false),
        (start + wide("Memory") + 1.0, "CPU", true),
    ] {
        let picked = page.by_cpu == cpu;
        let color = if picked { theme.text.fg } else { quiet };
        filter_chip(ink, (at, r), name, (color, picked), Hit::MachineBy(cpu));
    }
    r += 2;
    // The chart's rows are kept whether it can be drawn or not, so the list under it stays.
    if let Some((whole, areas)) = areas(page, busy, narrow) {
        let shown = (page.picked.as_ref(), page.by_cpu);
        picture(ink, (x, r, right), (whole, &areas), narrow, shown);
    } else {
        ink.words((x, r), "Not known yet", (quiet, false, 100), right);
    }
    r += chart_rows(narrow) + 1;
    r = figures(ink, (x, r, right), page, busy, narrow);
    r += 1;
    let list = r;
    (self::list(ink, (x, r, right), page, busy, narrow), list)
}

fn headline(ink: &mut Ink, (x, r, right): (u16, u16, u16), busy: &Busy, narrow: bool) -> u16 {
    let theme = ink.theme;
    let quiet = theme.secondary_words();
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
    let color = if machine.short {
        theme.attention
    } else {
        theme.heading
    };
    let size_of = if narrow { 100 } else { TITLE };
    let holder = most(busy).filter(|_| machine.short);
    let mut end = right;
    if let Some((at, held, _)) = &holder
        && !narrow
    {
        let label = format!("Go to {}", held.name);
        end = right.saturating_sub(ink.button_width(&label));
        let go = Hit::GoTo(busy.workspaces[*at].folder.clone(), held.socket.clone());
        let key = Named::Machine(Key::Session(held.socket.clone()));
        ink.mark((end, r), (right - end, 1), &key);
        ink.button((end, r), &label, false, go);
        end = end.saturating_sub(2);
    }
    ink.words((x, r), &said, (color, true, size_of), end);
    let Some((at, _, job)) = holder else {
        // Two rows whatever it says, so the list under it stays where it is.
        return r + 2;
    };
    let most = format!(
        "The most is held by {} in {}: {}",
        job.words,
        name_of(&busy.workspaces[at].folder),
        memory_of(job.load),
    );
    let wide = ink.measure.width(&said, font(size_of, true));
    let after = x + (wide + 2.0).ceil() as u16;
    let room = f32::from(end.saturating_sub(after));
    if !narrow && ink.measure.width(&most, font(100, false)) <= room {
        ink.words((after, r), &most, (quiet, false, 100), end);
    } else {
        ink.words((x, r + 1), &most, (quiet, false, 100), right);
    }
    r + 2
}

/// The rows the chart stands in.
fn chart_rows(narrow: bool) -> u16 {
    if narrow { 4 } else { 5 }
}

/// The areas side by side, each as wide as its share of the whole, a little apart.
fn picture(
    ink: &mut Ink,
    (x, r, right): (u16, u16, u16),
    (whole, areas): (f64, &[Area]),
    narrow: bool,
    (picked, by_cpu): (Option<&Key>, bool),
) {
    let theme = ink.theme;
    let cells = ink.measure.in_cells();
    let rows = chart_rows(narrow);
    // 8 px of air between one area's edge and the next.
    let gap = if cells { 1.0 } else { 0.6 };
    // Sizes that don't add up to the whole are still drawn across all of it.
    let sum: f64 = areas.iter().map(|a| a.value).sum();
    let whole = whole.max(sum);
    let across = f32::from(right - x) - gap * (areas.len().saturating_sub(1)) as f32;
    let mut at = f32::from(x);
    let quiet = theme.secondary_words();
    let ground = theme.text.bg;
    let mut under: Option<(f32, String)> = None;
    for area in areas {
        let wide = (across * (area.value / whole) as f32).max(0.0);
        let (first, last) = (at.round() as u16, (at + wide).round() as u16);
        let on = match &area.key {
            Some(key) => ink.spot(
                (first, r),
                ((last - first).max(1), rows),
                Hit::Machine(key.clone()),
            ),
            None => {
                let y = ink.y(r);
                y.is_some_and(|y| {
                    ink.hover.is_some_and(|(hx, hy)| {
                        hx >= first && hx < last && hy >= y && hy < y + rows
                    })
                })
            }
        };
        let fill = match area.look {
            Look::Workspace => Some(theme.quiet_button(ground)),
            Look::Else | Look::Free | Look::Unknown => None,
        };
        let chosen = area.key.is_some() && area.key.as_ref() == picked;
        if let Some(key) = &area.key {
            ink.mark(
                (first, r),
                ((last - first).max(1), rows),
                &Named::Machine(key.clone()),
            );
        }
        let border = match () {
            () if chosen => Some(theme.accent),
            () if on => Some(theme.text.fg),
            () if area.look == Look::Workspace => None,
            () => Some(theme.border),
        };
        let (from, to) = (f32::from(r) - 0.25, f32::from(r + rows));
        if cells {
            if let Some(fill) = fill.or(chosen.then_some(theme.tint)) {
                block(ink, (first, last), (r, r + rows), fill);
            }
        } else if matches!(area.look, Look::Free | Look::Unknown) && border == Some(theme.border) {
            if let Some((from, to)) = ink.rows(from, to)
                && let Some(grid) = ink.grid.as_deref_mut()
            {
                let bounds = Bounds::cells(at, from, wide, to - from);
                grid.dashed_panel(bounds, 22, None, mix(theme.border, quiet, 0.5));
            }
        } else {
            ink.panel((at, wide), (from, to), (22, fill, border));
        }
        // The name and size stand in it where the name fits whole; where it doesn't, they're
        // said under the pointer, and the list names it.
        let inset = if cells { 0.0 } else { 1.1 };
        let room = wide - inset * 2.0;
        let named = ink.measure.width(&area.name, font(100, true)) <= room
            && ink.measure.width(&area.said, font(NOTE, false)) <= room;
        let back = ink.ground;
        ink.ground = fill
            .filter(|_| area.look == Look::Workspace)
            .unwrap_or(ground);
        let start = at + inset;
        let cell = start.ceil() as u16;
        if named {
            let color = match area.look {
                Look::Workspace => theme.text.fg,
                _ => quiet,
            };
            ink.words_at((start, cell, r), &area.name, (color, true, 100), last);
            ink.words_at((start, cell, r + 1), &area.said, (quiet, false, NOTE), last);
        } else {
            if on {
                under = Some((at, format!("{} · {}", area.name, area.said)));
            }
            if area.look == Look::Unknown && wide >= 2.0 {
                let mid = at + (wide - ink.measure.width("?", font(100, true))) / 2.0;
                let cell = mid.ceil() as u16;
                ink.words_at((mid, cell, r), "?", (quiet, true, 100), last);
            }
        }
        if area.look == Look::Unknown && on {
            let words = format!("Not known, {}: no reading accounts for it", area.said);
            under = Some((at, words));
        }
        parts_of(ink, (at, wide), (r + 2, rows - 2), area, narrow);
        ink.ground = back;
        if area.look == Look::Else && on && by_cpu {
            let words = "Everything else, and programs that ran only a moment";
            under = Some((at, format!("{words} · {}", area.said)));
        }
        if area.look == Look::Free && on && !narrow {
            let means = match by_cpu {
                true => "Idle: cores with nothing to do",
                false => "Free: memory available to a new job",
            };
            under = Some((at, format!("{means}, {}", area.said)));
        }
        at += wide + gap;
    }
    if let Some((at, words)) = under {
        tip(ink, (at, r, right), &words);
    }
}

/// The parts of a workspace's area, along its foot.
fn parts_of(
    ink: &mut Ink,
    (at, wide): (f32, f32),
    (r, rows): (u16, u16),
    area: &Area,
    narrow: bool,
) {
    let theme = ink.theme;
    let quiet = theme.secondary_words();
    let cells = ink.measure.in_cells();
    if area.parts.is_empty() || wide < 4.0 {
        return;
    }
    let gap = if cells { 1.0 } else { 0.25 };
    let across = wide - gap * (area.parts.len() + 1) as f32;
    let mut at = at + gap;
    let plain = theme.quiet_button(theme.quiet_button(theme.text.bg));
    for part in &area.parts {
        let wide = (across * (part.value / area.value) as f32).max(0.0);
        let fill = match part.hot {
            true => mix(theme.text.bg, theme.attention, 0.24),
            false => plain,
        };
        let (first, last) = (at.round() as u16, (at + wide).round() as u16);
        if cells {
            block(ink, (first, last), (r, r + rows), fill);
        } else {
            let border = part.hot.then_some(theme.attention);
            let to = f32::from(r + rows) - 0.15;
            ink.panel((at, wide), (f32::from(r), to), (14, Some(fill), border));
        }
        let inset = if cells { 0.0 } else { 1.0 };
        let room = wide - inset * 2.0;
        let start = at + inset;
        let cell = start.ceil() as u16;
        let back = ink.ground;
        ink.ground = fill;
        if !part.name.is_empty() && ink.measure.width(&part.name, font(NOTE, false)) <= room {
            let strong = part.hot;
            ink.words_at(
                (start, cell, r),
                &part.name,
                (theme.text.fg, strong, NOTE),
                last,
            );
            // With no room for the size too, whose job it is.
            let whose = part.note.split(" · ").next().unwrap_or_default();
            let note = [part.note.as_str(), whose]
                .into_iter()
                .find(|note| ink.measure.width(note, font(NOTE, false)) <= room);
            if let Some(note) = note.filter(|note| !narrow && !note.is_empty()) {
                let color = if part.hot { theme.text.fg } else { quiet };
                ink.words_at((start, cell, r + 1), note, (color, false, NOTE), last);
            }
        }
        ink.ground = back;
        at += wide + gap;
    }
}

/// Whole cells of `fill`, on the cell tier.
fn block(ink: &mut Ink, (first, last): (u16, u16), (from, to): (u16, u16), fill: Rgb) {
    let style = Style {
        bg: fill,
        ..ink.theme.text
    };
    for r in from..to {
        if let (Some(y), true) = (ink.y(r), last > first)
            && let Some(grid) = ink.grid.as_deref_mut()
        {
            grid.fill(Rect::new(first, y, last - first, 1), style);
        }
    }
}

/// What the pointer's area says, in a box over the picture's second row.
fn tip(ink: &mut Ink, (at, r, right): (f32, u16, u16), words: &str) {
    let theme = ink.theme;
    let wide = ink.measure.width(words, font(100, false)) + 2.0;
    let left = at.min(f32::from(right) - wide).max(0.0);
    let cell = (left + 1.0).ceil() as u16;
    let back = ink.ground;
    ink.ground = theme.popup;
    if ink.measure.in_cells() {
        block(
            ink,
            (left as u16, (left + wide).ceil() as u16),
            (r + 1, r + 2),
            theme.popup,
        );
    } else {
        let rows = (f32::from(r) + 0.9, f32::from(r) + 2.1);
        ink.panel(
            (left, wide),
            rows,
            (22, Some(theme.popup), Some(theme.popup_border)),
        );
    }
    ink.words_at(
        (left + 1.0, cell, r + 1),
        words,
        (theme.text.fg, false, 100),
        right,
    );
    ink.ground = back;
}

/// The machine's totals: the cores busy and the memory held over the last ten minutes, load,
/// swap and disk. What the machine doesn't say is said so.
fn figures(
    ink: &mut Ink,
    (x, r, right): (u16, u16, u16),
    page: &Page,
    busy: &Busy,
    narrow: bool,
) -> u16 {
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
            "Memory free",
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
    let theme = ink.theme;
    let quiet = theme.secondary_words();
    let gap = if narrow { 2.0 } else { 4.0 };
    let mut at = f32::from(x);
    for (name, value, graph) in said {
        let cell = at.ceil() as u16;
        if cell >= right {
            break;
        }
        at = ink.words_at((at, cell, r), name, (quiet, false, 100), right) + 1.0;
        if !value.is_empty() {
            let cell = at.ceil() as u16;
            at = ink.words_at((at, cell, r), &value, (theme.text.fg, false, 100), right) + 1.0;
        }
        if let Some(of_cpu) = graph {
            at = spark(ink, (at, r, right), page, of_cpu);
        }
        at += gap;
    }
    r + 1
}

/// The last ten minutes as small bars, the newest at the right; gives where it ends.
fn spark(ink: &mut Ink, (at, r, right): (f32, u16, u16), page: &Page, of_cpu: bool) -> f32 {
    const BARS: usize = 12;
    let end = at + BARS as f32;
    let Some(y) = ink.y(r) else {
        return end;
    };
    if end > f32::from(right) {
        return end;
    }
    let Some((now, ..)) = page.history.back() else {
        return end;
    };
    let span = HISTORY / BARS as u32;
    let color = ink.theme.secondary_words();
    let style = ink.style(color, false);
    let cells = ink.measure.in_cells();
    for bar in 0..BARS {
        // Each bar is its own stretch of time, counted back from the last reading; one with
        // no reading in it stands empty.
        let back = (BARS - 1 - bar) as u32;
        let known: Vec<f32> = (page.history.iter())
            .filter(|(then, ..)| {
                let age = now.saturating_duration_since(*then);
                age >= span * back && age < span * (back + 1)
            })
            .filter_map(|(_, cpu, memory)| if of_cpu { *cpu } else { *memory })
            .collect();
        if known.is_empty() {
            continue;
        }
        let share = (known.iter().sum::<f32>() / known.len() as f32).clamp(0.0, 1.0);
        let Some(grid) = ink.grid.as_deref_mut() else {
            continue;
        };
        if cells {
            let step = (share * 7.0).round() as usize;
            let glyph = ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"][step];
            grid.put_str(at as u16 + bar as u16, y, glyph, style, right);
        } else {
            let high = 0.08 + share * 0.5;
            let bounds = Bounds::cells(at + bar as f32, f32::from(y) + 0.8 - high, 0.7, high);
            grid.panel(bounds, 6, Some(color), None);
        }
    }
    end
}

/// The question before a job is stopped, in the middle of the page: every word of it whole,
/// wrapped, with the workspace's folder on a line of its own. Where the window has no room
/// for all of it, there's no Stop.
pub(super) fn question(ink: &mut Ink, asked: &Asked) {
    let theme = ink.theme;
    let quiet = theme.secondary_words();
    let area = ink.area;
    let wide = 62.min(area.w.saturating_sub(2));
    // Too little room for a box: nothing is drawn, and Esc still takes it down.
    if wide < 6 {
        return;
    }
    let inner = wide.saturating_sub(4).max(4);
    let measure = ink.measure;
    let wrapped = |words: &str, bold: bool| {
        crate::threads::wrap_in(words, f32::from(inner), font(100, bold), measure)
    };
    let title = format!("Stop {} in {}?", asked.words, name_of(&asked.folder));
    let title = wrapped(&title, true);
    let folder = wrapped(&super::tilde(&asked.folder, None), false);
    let started = format!(
        "{} started it {} ago. It holds {}.",
        asked.by,
        lasted(asked.since),
        memory_of(asked.memory)
    );
    let told = format!(
        "{} sees that it was stopped. Nothing else is stopped.",
        asked.by
    );
    let body = [wrapped(&started, false), wrapped(&told, false)].concat();
    let (stop, keep) = ("Stop the Job", "Keep Running");
    let buttons = ink.button_width(stop) + ink.button_width(keep) + 1;
    // A row of air above, between the three parts, and below.
    let needed = (title.len() + folder.len() + body.len() + 5) as u16;
    let whole = needed <= area.h && buttons <= inner;
    let lines: Vec<(String, bool)> = if whole {
        let title = title.into_iter().map(|words| (words, true));
        let folder = folder.into_iter().map(|words| (words, false));
        (title.chain(folder))
            .chain([(String::new(), false)])
            .chain(body.into_iter().map(|words| (words, false)))
            .collect()
    } else {
        let small = wrapped("Make the window larger to stop this job.", false);
        small.into_iter().map(|words| (words, false)).collect()
    };
    let high = (lines.len() as u16 + 4).min(area.h);
    let x = area.x + area.w.saturating_sub(wide) / 2;
    let top = area.h.saturating_sub(high) / 2;
    if ink.measure.in_cells() {
        block(ink, (x, x + wide), (top, top + high), theme.popup);
    } else {
        let rows = (f32::from(top), f32::from(top + high));
        ink.panel(
            (f32::from(x), f32::from(wide)),
            rows,
            (22, Some(theme.popup), Some(theme.popup_border)),
        );
    }
    let (left, right) = (x + 2, x + wide - 2);
    let mut r = top + 1;
    for (words, bold) in &lines {
        let color = if *bold { theme.text.fg } else { quiet };
        ink.words((left, r), words, (color, *bold, 100), right);
        r += 1;
    }
    let r = (r + 1).min(top + high.saturating_sub(2));
    let at_stop = right.saturating_sub(ink.button_width(stop));
    let at_keep = match whole {
        true => at_stop.saturating_sub(ink.button_width(keep) + 1),
        false => right.saturating_sub(ink.button_width(keep)).max(x),
    };
    let on_keep = !whole || !asked.on_stop;
    ink.button((at_keep, r), keep, on_keep, Hit::KeepRunning);
    if whole {
        ink.button((at_stop, r), stop, asked.on_stop, Hit::StopJob);
    }
}

/// The workspaces, their agents and their jobs; gives the row after it.
fn list(
    ink: &mut Ink,
    (x, r, right): (u16, u16, u16),
    page: &Page,
    busy: &Busy,
    narrow: bool,
) -> u16 {
    let theme = ink.theme;
    let quiet = theme.secondary_words();
    // Narrow, the figures stand closer, so a job's name and age keep their room.
    // There it keeps no column for buttons either: the row pointed at or picked has its own
    // beside the figures.
    let (act, cpu, memory) = match narrow {
        // By the widest words a size takes, so none runs under a button.
        true => {
            let widest = ink.measure.width("at least 99.9 GB", font(100, false));
            (0, CPU_COL - 2, widest.ceil() as u16 + 1)
        }
        false => (ACT_COL, CPU_COL, MEMORY_COL),
    };
    // A name goes before figures that leave it no room: CPU goes first, then memory.
    let needed = x + 2 + 3 + LEAST_NAME;
    let show_cpu = !narrow || right.saturating_sub(act + cpu + memory) >= needed;
    let show_memory = !narrow || show_cpu || right.saturating_sub(act + memory) >= needed;
    let cpu = if show_cpu { cpu } else { 0 };
    let memory = if show_memory { memory } else { 0 };
    let cpu_at = right.saturating_sub(act);
    let memory_at = cpu_at.saturating_sub(cpu);
    let name_end = memory_at.saturating_sub(memory);
    ink.words((x, r), "Workspaces", (quiet, true, NOTE), name_end);
    if show_memory {
        ink.words_right((memory_at, r), "Memory", (quiet, NOTE));
    }
    if show_cpu {
        ink.words_right((cpu_at, r), "CPU", (quiet, NOTE));
    }
    let mut r = r + 1;
    let cores = busy.machine.cores;
    let first = page.readings < 2;
    for line in &page.lines {
        let step = if narrow { 2 } else { 3 };
        let at = x + line.depth * step;
        let on = ink.spot(
            (x.saturating_sub(1), r),
            (right.saturating_sub(x) + 2, 1),
            Hit::Machine(line.key.clone()),
        );
        ink.mark(
            (x.saturating_sub(1), r),
            (right.saturating_sub(x) + 2, 1),
            &Named::Machine(line.key.clone()),
        );
        let chosen = page.picked.as_ref() == Some(&line.key);
        let ground = match () {
            () if chosen => theme.tint,
            () if on => theme.row_hover,
            () => theme.text.bg,
        };
        ink.ground = ground;
        if chosen || on {
            let wide = right.saturating_sub(x) + 2;
            if ink.measure.in_cells() {
                block(
                    ink,
                    (x.saturating_sub(1), x.saturating_sub(1) + wide),
                    (r, r + 1),
                    ground,
                );
            } else {
                let rows = (f32::from(r), f32::from(r + 1));
                ink.panel(
                    (f32::from(x) - 1.0, f32::from(wide)),
                    rows,
                    (14, Some(ground), None),
                );
            }
        }
        if let Some(y) = ink.y(r) {
            let style = ink.style(quiet, false);
            if let Some(grid) = ink.grid.as_deref_mut() {
                grid.glyph(f32::from(at), y, line.icon.0, quiet, line.icon.1, style);
            }
        }
        let strong = line.depth == 0 && line.key != Key::Elsewhere;
        let color = match line.key {
            _ if line.ended => quiet,
            Key::Own(_) | Key::Folder(_) | Key::Elsewhere => quiet,
            _ => theme.text.fg,
        };
        // Narrow, its button stands before the figures, and the name gives it the room.
        let button = (line.act.clone())
            .filter(|_| !narrow || chosen || on)
            .map(|act| {
                let label = match act {
                    Hit::AskStop(_) => "Stop…",
                    _ => "Go to Tab",
                };
                (ink.button_width(label), label, act)
            })
            // Narrow, none where it would leave no name to read: Enter does it.
            .filter(|(wide, ..)| !narrow || name_end >= at + 3 + LEAST_NAME + wide + 1);
        let name_right = match &button {
            Some((wide, ..)) if narrow => name_end.saturating_sub(wide + 1),
            _ => name_end,
        };
        let end = ink.words((at + 3, r), &line.name, (color, strong, 100), name_right);
        let said = if line.ended { "ended" } else { &line.note };
        if !said.is_empty() {
            let after = end + 1.0;
            let note = format!("· {said}");
            let room = f32::from(name_right) - after;
            // Whole or not at all: a cut age says nothing.
            if (!narrow || line.ended || matches!(line.key, Key::Job(_)))
                && ink.measure.width(&note, font(NOTE, false)) <= room
            {
                let cell = after.ceil() as u16;
                ink.words_at((after, cell, r), &note, (quiet, false, NOTE), name_right);
            }
        }
        let memory = match line.key {
            _ if line.ended => String::new(),
            Key::Elsewhere if line.load.memory.is_some() => {
                format!("about {}", size(line.load.memory.unwrap_or(0)))
            }
            _ => memory_of(line.load),
        };
        let cpu = match line.load.cpu {
            _ if line.ended => String::new(),
            Some(cpu) => percent(cpu, cores),
            None if first => "…".to_string(),
            None => "not known".to_string(),
        };
        let dim = |said: &str| if said == "not known" { quiet } else { color };
        if show_memory {
            ink.words_right((memory_at, r), &memory, (dim(&memory), 100));
        }
        if show_cpu {
            ink.words_right((cpu_at, r), &cpu, (dim(&cpu), 100));
        }
        if let Some((wide, label, act)) = button {
            let edge = if narrow { name_end } else { right };
            let start = edge.saturating_sub(wide);
            ink.button((start, r), label, false, act);
            ink.mark((start, r), (wide, 1), &Named::MachineAct(line.key.clone()));
        }
        ink.ground = theme.text.bg;
        r += 1;
    }
    r
}
