//! What the Machine page draws from: how busy this machine is and whose work it is (#381).
//! A stand-in for the types the reader gives, until it lands.

pub use cellix_components::machine::{Busy, Held, Job, Load, Machine, ProcId, Workspace};

#[cfg(debug_assertions)]
pub mod scene;
