//! How busy a machine is and whose work it is (#381): what Cellix's reader gives, what the
//! Machine page of every client draws from, and the lines Desktop is given it in.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// One process, told from any that has its number after it: when it started is in the units of
/// `hold::started_of`, which only compare on one machine since it started.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ProcId {
    pub pid: u32,
    pub started: u64,
}

/// What some processes cost together. None is unknown, never nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Load {
    /// In cores, over the time between two readings: 1.0 is one core kept busy. None with one
    /// reading alone, or where none of them says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<u64>,
    /// Resident bytes on macOS, including shared pages. A process footprint
    /// and its resident size are separate measurements, neither bounds the other.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resident: Option<u64>,
    /// How many of them the system didn't say the memory of: with any, `memory` is a part.
    pub unknown: usize,
    /// How many of them it isn't known what they used of the processor since the reading before:
    /// with any, `cpu` is a part. All of them at the first reading.
    pub cpu_unknown: usize,
}

impl Load {
    /// Use the resident count for the whole page, including its ranking.
    /// On Linux memory already holds RSS. Older readings may only have that field.
    pub fn ram(&self) -> Option<u64> {
        self.resident.or(self.memory)
    }

    /// What's in memory now of `memory`, where that's less than half of it: far enough from it
    /// to be said beside it.
    pub fn in_memory(&self) -> Option<u64> {
        let (resident, memory) = self.resident.zip(self.memory)?;
        (self.unknown == 0 && resident < memory.div_ceil(2)).then_some(resident)
    }
}

/// One thing a session does: the top of what it started, with all under it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Job {
    /// What a stop is tied to.
    pub id: ProcId,
    /// What it runs, in words that give away nothing it was given (Cellix's `machine::words`).
    pub words: String,
    #[serde(with = "seconds")]
    pub since: Duration,
    pub load: Load,
    /// Whether it may be offered to be stopped: only where `stop` says what would end.
    pub stops: bool,
    /// What a stop of it would ask to end, or why there's none. None from a reader that doesn't say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<Stop>,
}

/// Whether a job may be stopped: one or the other, never both.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stop {
    Ends(Ends),
    Not(Why),
}

/// What a stop asks to end, all of the job or none of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ends {
    /// What the person agrees to, by a number of this reader's own: the order carries it, and
    /// nothing is sent once the job has another.
    pub offer: u64,
    /// The names of the files that run, each once, the job's top first.
    pub names: Vec<String>,
    /// Those of `names` whose compilers are ended with them, which come and go by themselves. The
    /// question has to say so: a build that isn't here has none that may be ended.
    pub compilers_of: Vec<String>,
    /// How many processes that is now.
    pub processes: usize,
}

/// Why a job has no stop.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Why {
    /// Not all agents can be read just now, or not all of the machine.
    Doubt,
    /// Tests that cargo runs: one can be an agent itself.
    Tests,
    /// This runs a script, which can be an agent.
    Interpreter(String),
    /// A program that's no known tool, or can't be read.
    Unknown,
    /// Something of Cellix's is in it.
    Cellix,
    /// It can't be confirmed now which session holds it.
    Unconfirmed,
    /// The session's agent isn't found by its name.
    AgentUnsure,
    /// This system can't hold on to one process.
    System,
    /// Whoever reads this takes no orders, as Desktop's reader.
    Elsewhere,
}

/// A session, all that's its own, and its jobs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Held {
    #[serde(serialize_with = "shown")]
    pub socket: PathBuf,
    pub name: String,
    pub kind: String,
    pub load: Load,
    pub jobs: Vec<Job>,
}

/// A workspace and what it costs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    #[serde(serialize_with = "shown")]
    pub folder: PathBuf,
    /// All of it: its sessions, those that aren't known, its own and the other in its folder.
    pub load: Load,
    pub sessions: Vec<Held>,
    /// The sessions that run something, by name, where what that is couldn't be told: what's
    /// known to be of one is in `load` alone.
    pub unknown: Vec<String>,
    /// All that's said of it may be a part.
    pub partial: bool,
    /// Its server's own, and what's left of sessions that have ended.
    pub own: Load,
    /// Other in this folder.
    pub folder_other: Load,
}

/// The machine as a whole. None is what the system doesn't say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Machine {
    pub cores: u32,
    /// In cores kept busy, since the reading before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub load1: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_total: Option<u64>,
    /// What a new job can have.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_free: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swap_used: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk_free: Option<u64>,
    /// Memory is running short, by the reader's one rule: as two readings in a row say, or the
    /// first a page shows.
    pub short: bool,
    /// Additional host counters sampled together on macOS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mac_ram: Option<MacRam>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacRam {
    pub active_wired: u64,
    pub free: u64,
    pub compressed: u64,
}

/// What a process's memory is a count of, which differs by system.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryIs {
    /// What macOS charges it with, compressed memory too.
    Footprint,
    /// All it has in memory, what's shared counted in each.
    #[default]
    Rss,
}

/// What's in no workspace that's known, and isn't known to be somebody else's: Cellix's, and what
/// may be anybody's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Unplaced {
    /// The hosts of sessions among them, and the servers, without what they run.
    pub sessions: usize,
    pub servers: usize,
    /// How many processes that is in all.
    pub processes: usize,
    /// Those of them that nothing says are Cellix's: what started them couldn't be read.
    pub untold: usize,
    pub load: Load,
}

/// A program that a Linux of its own runs in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BoxKind {
    Vitrine,
    /// One for all of OrbStack's machines and containers.
    OrbStack,
}

/// A Linux box on this machine, as this machine counts it. It's never stopped from here.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LinuxBox {
    pub id: ProcId,
    pub kind: BoxKind,
    /// The box's own ID in lower case: a link that leads to the same one leads to this box, and
    /// nothing else is proof of that. Never shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tie: Option<String>,
    /// All of it, with what runs inside.
    pub load: Load,
}

/// How busy the machine is and whose work it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Busy {
    pub machine: Machine,
    pub memory_is: MemoryIs,
    pub workspaces: Vec<Workspace>,
    /// Some of Cellix's couldn't be told, so what's in no row may still run.
    pub partial: bool,
    /// Something couldn't be read that no row stands for, so any of this may be a part.
    #[serde(default)]
    pub gap: bool,
    /// None where all of Cellix's is in a workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unplaced: Option<Unplaced>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub boxes: Vec<LinuxBox>,
    /// What's neither Cellix's nor a box's. Its memory is its own processes' together, as each
    /// workspace's is, so it's known whatever theirs come to; those whose memory couldn't be read
    /// are in `unknown`. Its CPU isn't those processes': it's an estimate, the machine's less all
    /// the others', with programs in it that came and went between two readings. It isn't known
    /// where some of that isn't, or where the two don't fit.
    pub elsewhere: Load,
}

fn shown<S: Serializer>(path: &Path, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_str(&path.to_string_lossy())
}

mod seconds {
    use super::*;

    pub fn serialize<S: Serializer>(time: &Duration, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_u64(time.as_secs())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Duration, D::Error> {
        u64::deserialize(from).map(Duration::from_secs)
    }
}

/// Why nothing was sent. Only ever said where no signal went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Nothing {
    /// The top had ended already.
    Ended,
    /// It runs something else than what was agreed to.
    Changed,
    /// It can't be told for sure what would end, or the top couldn't be asked.
    Refused,
    /// Its time was over.
    Late,
    /// Another stop of this window's is under way.
    Busy,
}

/// How those that were asked are, some time after: each is in one of these.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct After {
    pub ended: Vec<ProcId>,
    pub runs: Vec<ProcId>,
    pub unknown: Vec<ProcId>,
}

/// What came of a stop.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Came {
    /// No signal went, and why.
    Nothing(Nothing),
    /// How those that were asked are, and which of the job weren't, as they had changed or couldn't
    /// be. Those `gone` had ended before they could be asked.
    Asked {
        after: After,
        skipped: Vec<ProcId>,
        gone: Vec<ProcId>,
    },
    /// A signal went, or may have, and there's no word of to which.
    Unsure,
}

impl From<Nothing> for Came {
    fn from(why: Nothing) -> Self {
        Self::Nothing(why)
    }
}

/// The verdict on a job of which all has ended.
const ENDED: &str = "Ended";

impl Came {
    /// The word or two it comes down to. It's said first, as a narrow row cuts the end.
    fn verdict(&self) -> &'static str {
        match self {
            Self::Nothing(_) => "Not sent",
            Self::Unsure => "Not known",
            Self::Asked { after, .. } if !after.runs.is_empty() => "Still runs",
            Self::Asked { after, .. } if !after.unknown.is_empty() => "Not known",
            Self::Asked { skipped, .. } if !skipped.is_empty() => "Not all asked",
            Self::Asked { .. } => ENDED,
        }
    }

    /// Whether all of it ended, as far as Cellix can tell: nothing is left for the person to know.
    pub fn plain(&self, containers: bool) -> bool {
        self.verdict() == ENDED && !containers
    }

    /// Those it proved to have ended, asked or not.
    pub fn ended(&self) -> Vec<ProcId> {
        match self {
            Self::Asked { after, gone, .. } => [&after.ended[..], gone].concat(),
            _ => Vec::new(),
        }
    }

    /// Goes by what's known since: a process that has ended stays so, whoever proved it.
    pub fn know(&mut self, ended: &HashSet<ProcId>) {
        if let Self::Asked { after, skipped, .. } = self {
            for left in [&mut after.runs, &mut after.unknown] {
                let (gone, open): (Vec<_>, Vec<_>) = left.iter().partition(|id| ended.contains(id));
                after.ended.extend(gone);
                *left = open;
            }
            skipped.retain(|id| !ended.contains(id));
        }
    }

    /// Whether this says how every process is that `earlier` left open. Nothing does where it isn't
    /// known which those are.
    pub fn covers(&self, earlier: &Self) -> bool {
        match (self, earlier) {
            (Self::Asked { .. }, Self::Asked { .. }) => {
                let left = self.left();
                earlier.left().iter().all(|id| left.contains(id))
            }
            (Self::Unsure, Self::Unsure) => true,
            _ => false,
        }
    }

    /// Those of the job that aren't known to have ended.
    fn left(&self) -> Vec<ProcId> {
        match self {
            Self::Asked { after, skipped, .. } => {
                [&after.runs[..], &after.unknown, skipped].concat()
            }
            _ => Vec::new(),
        }
    }

    /// What it came to, of the job called `words` in the workspace `at`.
    pub fn title(&self, words: &str, at: &str) -> String {
        format!("{}: {words}, {at}", self.verdict())
    }

    /// What was seen of it, and no more. `containers` is whether docker or podman was in it.
    pub fn detail(&self, containers: bool) -> String {
        let said = match self {
            Self::Nothing(why) => {
                return match why {
                    Nothing::Ended => {
                        "It had already ended, so nothing was sent. What it started may still run."
                    }
                    Nothing::Changed => "It runs something else now. Press Stop again.",
                    Nothing::Refused => "It can't be told for sure what would end.",
                    Nothing::Late => "This machine couldn't be read in time.",
                    Nothing::Busy => "Another stop is under way.",
                }
                .to_string();
            }
            Self::Unsure => {
                "It may have been asked to stop. What came of it can't be told.".to_string()
            }
            Self::Asked { after, skipped, .. } => {
                let [ended, runs, unknown] =
                    [&after.ended, &after.runs, &after.unknown].map(Vec::len);
                let asked = ended + runs + unknown;
                let mut said = if ended == asked {
                    match asked {
                        1 => "The process asked has ended.".to_string(),
                        many => format!("The {many} processes asked have ended."),
                    }
                } else {
                    let mut parts = Vec::new();
                    if ended > 0 {
                        parts.push(format!("{ended} ended"));
                    }
                    if runs > 0 {
                        let run = if runs == 1 { "runs" } else { "run" };
                        parts.push(format!("{runs} still {run}"));
                    }
                    if unknown > 0 {
                        parts.push(format!("{unknown} can't be told"));
                    }
                    format!("{asked} asked to end: {}.", parts.join(", "))
                };
                match skipped.len() {
                    0 => {}
                    1 => said += " 1 wasn't asked, as it had changed or couldn't be.",
                    many => {
                        said +=
                            &format!(" {many} weren't asked, as they had changed or couldn't be.");
                    }
                }
                said
            }
        };
        if containers {
            said + " A container it started can still run."
        } else {
            said
        }
    }
}

/// A terminal subscribes to one complete reading, or none. Never truncate a
/// session or job to fit: that can change what its question offers.
pub const MOST_ROWS: usize = 4096;
pub const MOST_BYTES: usize = 384 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub generation: u64,
    pub revision: u64,
    pub reading: Result<Busy, String>,
}

impl Sample {
    pub fn cost(&self) -> Option<usize> {
        if self.generation == 0 || self.revision == 0 {
            return None;
        }
        if let Ok(busy) = &self.reading {
            let mut rows = busy.boxes.len() + busy.workspaces.len();
            let mut folders = HashSet::new();
            let mut sockets = HashSet::new();
            let mut ids = HashSet::new();
            if rows > MOST_ROWS {
                return None;
            }
            for w in &busy.workspaces {
                rows += w.sessions.len() + w.unknown.len();
                if rows > MOST_ROWS || w.folder.to_str().is_none() || !folders.insert(&w.folder) {
                    return None;
                }
                for held in &w.sessions {
                    rows += held.jobs.len();
                    if rows > MOST_ROWS
                        || held.socket.to_str().is_none()
                        || !sockets.insert(&held.socket)
                    {
                        return None;
                    }
                    for job in &held.jobs {
                        if !ids.insert(job.id) {
                            return None;
                        }
                        if let Some(Stop::Ends(ends)) = &job.stop {
                            rows += ends.names.len() + ends.compilers_of.len();
                            if rows > MOST_ROWS || ends.names.is_empty() || ends.processes == 0 {
                                return None;
                            }
                        }
                    }
                }
            }
        }
        let cost = crate::encode(self).ok()?.len() + 64;
        (cost <= MOST_BYTES).then_some(cost)
    }
}

/// No path, signal or stop offer is ever chosen by a client.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Press {
    /// Zero rows gives up this opening and any question in it.
    Watch {
        generation: u64,
        rows: u32,
    },
    Go {
        revision: u64,
        session: u32,
    },
    Ask {
        revision: u64,
        id: ProcId,
    },
    Answer {
        question: u64,
        stop: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Notice {
    Go {
        generation: u64,
        revision: u64,
        session: u32,
    },
    Asked {
        generation: u64,
        revision: u64,
        id: ProcId,
        question: u64,
    },
    Stopped {
        question: u64,
        came: Came,
    },
}

impl Notice {
    pub fn cost(&self) -> Option<usize> {
        match self {
            Self::Go {
                generation,
                revision,
                ..
            }
            | Self::Asked {
                generation,
                revision,
                ..
            } if *generation == 0 || *revision == 0 => return None,
            Self::Asked { question: 0, .. } | Self::Stopped { question: 0, .. } => return None,
            _ => {}
        }
        let cost = crate::encode(self).ok()?.len() + 64;
        (cost <= MOST_BYTES).then_some(cost)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_machine_reading_keeps_the_whole_process_identity_and_has_one_budget() {
        let id = ProcId {
            pid: 7,
            started: u64::MAX,
        };
        let session = Held {
            socket: "/test/job.sock".into(),
            name: "test".into(),
            kind: "shell".into(),
            load: Load::default(),
            jobs: vec![Job {
                id,
                words: "cargo".into(),
                since: Duration::from_secs(5),
                load: Load::default(),
                stops: true,
                stop: Some(Stop::Ends(Ends {
                    offer: u64::MAX,
                    names: vec!["cargo".into()],
                    compilers_of: vec![],
                    processes: 1,
                })),
            }],
        };
        let mut sample = Sample {
            revision: 1,
            generation: 1,
            reading: Ok(Busy {
                workspaces: vec![Workspace {
                    folder: "/test".into(),
                    sessions: vec![session],
                    ..Default::default()
                }],
                ..Default::default()
            }),
        };
        let bytes = crate::encode(&sample).unwrap();
        assert_eq!(rmp_serde::from_slice::<Sample>(&bytes).unwrap(), sample);
        assert!(sample.cost().unwrap() >= bytes.len());
        sample.reading.as_mut().unwrap().workspaces[0].unknown = vec![String::new(); MOST_ROWS];
        assert_eq!(sample.cost(), None);
        sample.reading.as_mut().unwrap().workspaces[0].unknown = vec!["z".repeat(MOST_BYTES)];
        assert_eq!(sample.cost(), None);
    }
}
