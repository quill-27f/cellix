//! How busy a machine is and whose work it is (#381): what Cellix's reader gives, what the
//! Machine page of every client draws from, and the lines Desktop is given it in.

pub use cellix_wire::machine::*;
use serde::{Deserialize, Serialize};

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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::time::Duration;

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
