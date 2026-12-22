//! Editing model: text buffers, selections, undo and the workspace tree.

mod buffer;
mod loading;
pub mod pattern;
mod selection;
mod workspace;

pub use buffer::{Buffer, History, content_hash};
pub use ropey::Rope;
pub use selection::{Motion, Selection, Selections, is_word};
pub use workspace::{Entry, Match, Workspace, walk_files};
