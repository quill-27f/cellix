//! What a system Cellix can't ask says of its processes: nothing.

use std::path::PathBuf;

use super::{Clues, MemoryIs, ProcId, Reading, Totals, found::Still};

pub const MEMORY_IS: MemoryIs = MemoryIs::Rss;

pub fn reading() -> Option<Reading> {
    None
}

#[allow(dead_code)]
pub fn still(_: ProcId) -> Still {
    Still::Unsure
}

/// As the other systems' `whole_args`: here nothing can be told of them, so nothing is stopped.
#[allow(dead_code)]
pub fn whole_args(_: ProcId) -> Option<Vec<u8>> {
    None
}

pub fn totals() -> Totals {
    Totals::default()
}

#[derive(Default)]
pub struct Asked;

#[allow(dead_code)]
pub fn sessions(_: ProcId) -> Option<PathBuf> {
    None
}

impl Clues for Asked {
    fn held(&self, _: ProcId) -> Option<PathBuf> {
        None
    }

    fn folder(&self, _: ProcId) -> Option<PathBuf> {
        None
    }

    fn args(&self, _: ProcId) -> Vec<String> {
        Vec::new()
    }
}
