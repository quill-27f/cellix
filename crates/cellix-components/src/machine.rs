//! How busy a machine is and whose work it is (#381): what Cellix's reader gives, what the
//! Machine page of every client draws from, and the lines Desktop is given it in.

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
    /// What the person agrees to, by a number of this window's own: the order carries it, and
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

/// A workspace open in this window that the reading of this machine doesn't have: one on another
/// machine, or one here that isn't found just now. It's in no sum here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Away {
    /// What tells it from the others, as a name or a machine's label doesn't. Never shown.
    pub key: String,
    pub name: String,
    /// The machine, as the person named it. None is this one.
    pub machine: Option<String>,
    /// The box here it's proven to be in.
    pub within: Option<ProcId>,
    pub why: Untold,
}

/// Why a workspace has no numbers here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Untold {
    NotRead,
    NotConnected,
    /// It's on this machine, and the reading doesn't list it.
    NotListed,
}

impl Untold {
    pub fn says(self) -> &'static str {
        match self {
            Self::NotRead => "This page doesn’t read its numbers yet.",
            Self::NotConnected => "Not connected.",
            Self::NotListed => "This reading has nothing of it.",
        }
    }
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

/// The form of the lines, which goes up with any change an older reader would take wrongly.
pub const FORM: u32 = 2;

/// The line that comes before any reading, and says their form.
#[derive(Serialize, Deserialize)]
struct Form {
    cellix_machine: u32,
}

/// The first line of the readings, with no newline.
pub fn version_line() -> String {
    let form = Form {
        cellix_machine: FORM,
    };
    serde_json::to_string(&form).unwrap_or_default()
}

/// The form `line` says the readings after it have, where it's that line.
pub fn version_of(line: &str) -> Option<u32> {
    let form: Form = serde_json::from_str(line).ok()?;
    Some(form.cellix_machine)
}

/// `busy` as a line, with no newline: what isn't known is left out, a time is in whole seconds,
/// and a path that isn't text has what isn't replaced, so it names nothing then.
pub fn line_of(busy: &Busy) -> String {
    serde_json::to_string(busy).unwrap_or_default()
}

/// The reading `line` is, where it's a whole one.
pub fn busy_of(line: &str) -> Option<Busy> {
    serde_json::from_str(line).ok()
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

#[cfg(test)]
mod tests {
    use super::*;

    fn load(cpu: f64, memory: u64) -> Load {
        Load {
            cpu: Some(cpu),
            memory: Some(memory),
            resident: Some(memory / 3),
            unknown: 1,
            cpu_unknown: 2,
        }
    }

    fn busy() -> Busy {
        let job = Job {
            id: ProcId {
                pid: 7,
                started: u64::MAX,
            },
            words: "cargo test".into(),
            since: Duration::from_secs(240),
            load: load(1.5, 3),
            stops: true,
            stop: Some(Stop::Not(Why::Interpreter("node".into()))),
        };
        let held = Held {
            socket: "/c/1/claude-1.sock".into(),
            name: "claude-1\n\"é\"".into(),
            kind: "claude".into(),
            load: load(2.5, 4),
            jobs: vec![job],
        };
        Busy {
            machine: Machine {
                cores: 10,
                cpu: Some(6.25),
                load1: Some(7.5),
                memory_total: Some(32 << 30),
                memory_free: Some(4 << 30),
                swap_used: Some(0),
                disk_free: Some(44 << 30),
                short: true,
                mac_ram: None,
            },
            memory_is: MemoryIs::Footprint,
            workspaces: vec![Workspace {
                folder: "/w/shop".into(),
                load: load(3.0, 5),
                sessions: vec![held],
                unknown: vec!["codex-1".into()],
                partial: true,
                own: load(0.0, 6),
                folder_other: load(0.25, 7),
            }],
            partial: true,
            gap: true,
            unplaced: Some(Unplaced {
                sessions: 20,
                servers: 1,
                processes: 41,
                untold: 2,
                load: load(0.75, 9),
            }),
            boxes: vec![LinuxBox {
                id: ProcId { pid: 9, started: 1 },
                kind: BoxKind::Vitrine,
                tie: Some("ab12-00aa-bb".into()),
                load: load(1.25, 10),
            }],
            elsewhere: load(0.5, 8),
        }
    }

    /// What comes out of a line is what went in, each of its fields, on one line whatever a name
    /// holds, and with its newline still on it.
    #[test]
    fn a_reading_is_the_same_after_its_line() {
        for busy in [busy(), Busy::default()] {
            let line = line_of(&busy);
            assert!(!line.is_empty() && !line.contains('\n'), "{line}");
            assert_eq!(busy_of(&format!("{line}\n")), Some(busy));
        }
    }

    /// What isn't known is left out, never told as nothing or null.
    #[test]
    fn what_isnt_known_is_left_out_of_a_line() {
        let mut unknown = busy();
        unknown.machine.swap_used = None;
        unknown.elsewhere.memory = None;
        unknown.workspaces[0].load.cpu = None;
        let line = line_of(&unknown);
        assert!(
            !line.contains("swap_used") && !line.contains("null"),
            "{line}"
        );
        assert_eq!(busy_of(&line), Some(unknown));
        assert!(
            line_of(&busy()).contains("\"swap_used\":0"),
            "none used is known"
        );
    }

    /// What's in memory is said only where it's less than half of what's charged, and all of it is
    /// known.
    #[test]
    fn what_is_in_memory_is_said_where_its_far_from_whats_charged() {
        let of = |resident, memory, unknown| {
            let load = Load {
                memory,
                resident,
                unknown,
                ..Load::default()
            };
            load.in_memory()
        };
        assert_eq!(of(Some(3), Some(29), 0), Some(3));
        assert_eq!(of(Some(14), Some(29), 0), Some(14));
        assert_eq!(of(Some(15), Some(29), 0), None, "about half");
        assert_eq!(of(Some(5), Some(10), 0), None, "half");
        assert_eq!(of(Some(12), Some(10), 0), None, "shared, in each");
        assert_eq!(of(Some(3), Some(29), 1), None, "a part");
        assert_eq!(of(None, Some(29), 0), None);
        assert_eq!(of(Some(0), Some(0), 0), None);
    }

    /// Cut anywhere, a line is no reading, nor is the line that says the form.
    #[test]
    fn half_a_line_is_no_reading() {
        let line = line_of(&busy());
        for (cut, _) in line.char_indices() {
            assert_eq!(busy_of(&line[..cut]), None, "{cut}");
        }
        assert_eq!(busy_of(&version_line()), None);
        assert_eq!(busy_of("no reading"), None);
    }

    #[test]
    fn the_first_line_says_the_form() {
        assert_eq!(version_line(), r#"{"cellix_machine":2}"#);
        assert_eq!(version_of("{\"cellix_machine\":2}\n"), Some(FORM));
        assert_eq!(version_of(r#"{"cellix_machine":9}"#), Some(9));
        for other in ["", "{", "{}", "1", &line_of(&busy())] {
            assert_eq!(version_of(other), None, "{other}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_path_that_isnt_text_still_makes_a_line() {
        use std::os::unix::ffi::OsStrExt;
        let mut busy = busy();
        busy.workspaces[0].folder = std::ffi::OsStr::from_bytes(b"/w/\xff").into();
        let read = busy_of(&line_of(&busy)).unwrap();
        assert_eq!(read.workspaces[0].folder, Path::new("/w/\u{fffd}"));
    }
}
