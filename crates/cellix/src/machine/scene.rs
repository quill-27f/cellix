//! A made-up machine, so the Machine page can be seen with no reading of this one: the tour
//! names it in `CELLIX_SCENE_MACHINE` (`short`, `calm`, `many`, `over` or `unknown`). Built into debug
//! programs only; a release never reads the variable.

use std::path::PathBuf;
use std::time::Duration;

use super::{
    BoxKind, Busy, Ends, Held, Job, LinuxBox, Load, Machine, MemoryIs, ProcId, Stop, Unplaced, Why,
    Workspace,
};

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

fn gib(size: f64) -> u64 {
    (size * GIB) as u64
}

/// A load of `memory` GB and `cpu` percent of ten cores.
fn load(memory: f64, cpu: f64) -> Load {
    Load {
        cpu: Some(cpu / 10.0),
        memory: Some(gib(memory)),
        resident: None,
        unknown: 0,
        cpu_unknown: 0,
    }
}

fn job(pid: u32, words: &str, since: u64, memory: f64, cpu: f64) -> Job {
    Job {
        id: ProcId { pid, started: 1 },
        words: words.to_string(),
        since: Duration::from_secs(since),
        load: load(memory, cpu),
        stops: true,
        stop: Some(Stop::Ends(ends(words))),
    }
}

/// What a stop of a made-up job asks to end.
fn ends(words: &str) -> Ends {
    let tool = words.split(' ').next().unwrap_or(words).to_string();
    Ends {
        offer: 1,
        compilers_of: Vec::from_iter((tool == "cargo").then(|| tool.clone())),
        names: vec!["zsh".to_string(), tool],
        processes: 4,
    }
}

fn agent(name: &str, kind: &str, memory: f64, cpu: f64, jobs: Vec<Job>) -> Held {
    Held {
        socket: PathBuf::from(format!("/made-up/{}.sock", name.replace(' ', "-"))),
        name: name.to_string(),
        kind: kind.to_string(),
        load: load(memory, cpu),
        jobs,
    }
}

fn place(name: &str, memory: f64, cpu: f64, sessions: Vec<Held>) -> Workspace {
    Workspace {
        folder: PathBuf::from("/made-up").join(name),
        load: load(memory, cpu),
        sessions,
        own: Load::default(),
        folder_other: Load::default(),
        ..Workspace::default()
    }
}

/// The readings of the machine called `name`: enough of them for ten minutes of graphs.
pub fn readings(name: &str) -> Vec<Busy> {
    let calm = name == "calm";
    let last = busy(name);
    (0..300)
        .map(|n| {
            let mut busy = last.clone();
            // The graphs' past: rising to now where memory is short, level where it's calm.
            if n < 299 && !calm {
                let share = f64::from(n) / 299.0;
                let wave = f64::from(n % 41) / 41.0;
                busy.machine.cpu = Some(2.0 + 4.0 * share + 1.5 * wave);
                busy.machine.memory_free = Some(gib(15.0 - 10.5 * share));
            }
            busy
        })
        .collect()
}

fn busy(name: &str) -> Busy {
    let test = job(10, "cargo test", 240, 6.1, 31.0);
    // One that may not be stopped from here, as many may not: its row has no Stop.
    let server = Job {
        stop: Some(Stop::Not(Why::Interpreter("node".to_string()))),
        ..job(11, "npm run dev", 7200, 1.1, 0.0)
    };
    let mut harbor = place(
        "harbor",
        11.2,
        41.0,
        vec![
            agent("Claude 1", "claude", 7.6, 33.0, vec![test, server]),
            agent(
                "Codex 1",
                "codex",
                2.4,
                8.0,
                vec![job(12, "npm run build", 40, 1.9, 7.0)],
            ),
        ],
    );
    harbor.own = load(1.2, 0.0);
    let mut busy = Busy {
        machine: Machine {
            cores: 10,
            cpu: Some(6.4),
            load1: Some(7.1),
            memory_total: Some(gib(32.0)),
            memory_free: Some(gib(4.5)),
            swap_used: Some(gib(3.2)),
            disk_free: Some(gib(44.0)),
            mac_ram: None,
            short: true,
        },
        workspaces: vec![
            harbor,
            place("lantern", 6.4, 14.0, Vec::new()),
            place("kite", 2.1, 3.0, Vec::new()),
            place("paper-mill", 0.9, 0.0, Vec::new()),
        ],
        elsewhere: load(6.9, 6.0),
        ..Busy::default()
    };
    match name {
        "calm" => {
            busy.machine = Machine {
                cpu: Some(0.9),
                load1: Some(1.2),
                memory_free: Some(gib(21.0)),
                swap_used: Some(gib(0.2)),
                short: false,
                ..busy.machine
            };
            busy.workspaces = vec![
                place(
                    "harbor",
                    3.1,
                    5.0,
                    vec![agent("Claude 1", "claude", 1.6, 4.0, Vec::new())],
                ),
                place("lantern", 1.8, 2.0, Vec::new()),
                place("kite", 0.8, 1.0, Vec::new()),
                place("paper-mill", 0.4, 0.0, Vec::new()),
            ];
            busy.elsewhere = load(4.9, 1.0);
        }
        "many" => {
            let more = [
                "atlas", "quarry", "meadow", "beacon", "copper", "tundra", "sparrow", "delta",
                "ember", "willow",
            ];
            let sizes = [3.0, 1.6, 0.6, 0.5, 0.4, 0.4, 0.3, 0.3, 0.2, 0.2];
            let more = more.into_iter().zip(sizes);
            busy.workspaces
                .extend(more.map(|(name, size)| place(name, size, 1.0, Vec::new())));
            // The ten take 8 GB and a core: the sums stay the machine's 32 GB and its cores.
            busy.workspaces[1] = place("lantern", 3.0, 14.0, Vec::new());
            busy.elsewhere = load(3.4, 6.0);
            busy.machine.memory_free = Some(gib(3.4));
            busy.machine.cpu = Some(7.4);
        }
        // A stop that would end more names than the question says at once.
        "tools" => {
            let job = &mut busy.workspaces[0].sessions[0].jobs[0];
            if let Some(Stop::Ends(ends)) = &mut job.stop {
                let names = [
                    "zsh", "cargo", "make", "git", "protoc", "tail", "grep", "sort",
                ];
                ends.names = names.map(String::from).to_vec();
                ends.processes = 14;
            }
        }
        // As it first comes out: it shows, and stops nothing.
        "seeing" => {
            for held in busy.workspaces.iter_mut().flat_map(|w| &mut w.sessions) {
                held.jobs.iter_mut().for_each(|job| job.stops = false);
            }
        }
        // The charges come to more than the machine: much of harbor's is compressed or swapped.
        "over" => {
            let harbor = &mut busy.workspaces[0];
            harbor.load = load(29.0, 41.0);
            harbor.load.resident = Some(gib(3.4));
            let claude = &mut harbor.sessions[0];
            claude.load = load(25.4, 33.0);
            claude.load.resident = Some(gib(2.9));
            claude.jobs[0].load = load(23.9, 31.0);
            claude.jobs[0].load.resident = Some(gib(2.7));
            busy.elsewhere.memory = None;
            busy.memory_is = MemoryIs::Footprint;
            busy.machine.mac_ram = Some(super::MacRam {
                active_wired: gib(16.0),
                free: gib(1.0),
                compressed: gib(9.0),
            });
        }
        // All of the machine (#390): a Linux box large enough to say its name and one that
        // isn't, sessions in no workspace, and programs whose memory wasn't read.
        "whole" => {
            let linux = |pid, kind, memory, cpu| LinuxBox {
                id: ProcId { pid, started: 1 },
                kind,
                tie: None,
                load: load(memory, cpu),
            };
            // The Vitrine box's ID is made up, as `CELLIX_SCENE_BOX` gives a scene's machine.
            let tied = LinuxBox {
                tie: Some("00c0ffee-0000-4000-8000-000000000390".to_string()),
                ..linux(40, BoxKind::Vitrine, 5.1, 4.0)
            };
            busy.boxes = vec![tied, linux(41, BoxKind::OrbStack, 0.3, 0.0)];
            busy.unplaced = Some(Unplaced {
                sessions: 2,
                processes: 7,
                load: load(0.4, 0.0),
                ..Unplaced::default()
            });
            // The Linux box's macOS charge can exceed even the
            // machine's used RAM. Its process is much smaller in RSS.
            busy.memory_is = MemoryIs::Footprint;
            busy.machine.mac_ram = Some(super::MacRam {
                active_wired: gib(13.4),
                free: gib(2.6),
                compressed: gib(6.5),
            });
            busy.boxes[0].load.memory = Some(gib(26.5));
            busy.boxes[0].load.resident = Some(gib(6.7));
            busy.elsewhere = Load {
                unknown: 198,
                // 58% the workspaces', 4% the boxes', and the rest of the machine's 64%.
                ..load(1.1, 2.0)
            };
        }
        "unknown" => {
            busy.machine.swap_used = None;
            busy.workspaces[3].load = Load {
                cpu: None,
                memory: None,
                resident: None,
                unknown: 3,
                cpu_unknown: 3,
            };
            busy.workspaces[1].load.unknown = 1;
        }
        _ => {}
    }
    busy
}
