//! What the Machine page draws from: how busy this machine is and whose work it is (#381).
//! A stand-in for the types the reader gives, until it lands.

use std::path::PathBuf;
use std::time::Duration;

#[cfg(debug_assertions)]
pub mod scene;

/// One process, told from any that has its number after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProcId {
    pub pid: u32,
    pub started: u64,
}

/// What some processes cost together. `cpu` is in cores kept busy. None is unknown, never
/// nothing; with any `unknown`, a number is a part of the whole.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    pub cpu: Option<f64>,
    pub memory: Option<u64>,
    pub unknown: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Machine {
    pub cores: u32,
    pub cpu: Option<f64>,
    pub load1: Option<f64>,
    pub memory_total: Option<u64>,
    /// What a new job can have.
    pub memory_free: Option<u64>,
    pub swap_used: Option<u64>,
    pub disk_free: Option<u64>,
    /// Memory is running short, by the reader's one rule.
    pub short: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub id: ProcId,
    pub words: String,
    pub since: Duration,
    pub load: Load,
    pub stops: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub socket: PathBuf,
    pub name: String,
    pub kind: String,
    pub load: Load,
    pub jobs: Vec<Job>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Workspace {
    pub folder: PathBuf,
    /// All of it.
    pub load: Load,
    pub sessions: Vec<Held>,
    /// Its server's own.
    pub own: Load,
    /// Other in this folder.
    pub folder_other: Load,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Busy {
    pub machine: Machine,
    pub workspaces: Vec<Workspace>,
    /// What isn't Cellix's. Its memory is only about.
    pub elsewhere: Load,
}
