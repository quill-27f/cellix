//! Editing model: text buffers, selections, undo and the workspace tree.

mod buffer;
mod loading;
pub mod pattern;
mod selection;
mod workspace;

pub use buffer::Buffer;
pub use ropey::Rope;
pub use selection::{Motion, Selection, Selections, is_word};
pub use workspace::{Entry, Match, Workspace, walk_files};

/// The extensions of files a frame's editor opens as a page (`rendered::Dialect::of` reads no
/// other): prose and tables, where brackets and quotes are typed as themselves.
pub const PAGE_EXTENSIONS: [&str; 8] =
    ["md", "markdown", "mdx", "ipynb", "tex", "ltx", "csv", "tsv"];

/// Whether `path` names a file a frame opens as a page, by its extension.
pub fn opens_as_page(path: &std::path::Path) -> bool {
    (path.extension().and_then(|e| e.to_str())).is_some_and(|e| PAGE_EXTENSIONS.contains(&e))
}
