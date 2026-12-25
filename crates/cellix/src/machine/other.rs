//! What a system Cellix can't ask says of its processes: nothing.

use std::path::PathBuf;

use super::{Clues, MemoryIs, ProcId, Reading, Totals};

pub const MEMORY_IS: MemoryIs = MemoryIs::Rss;

pub fn reading() -> Option<Reading> {
    None
}

pub fn totals() -> Totals {
    Totals::default()
}

#[derive(Default)]
pub struct Asked;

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
