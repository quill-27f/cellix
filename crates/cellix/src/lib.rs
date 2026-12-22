//! The Cellix application: state, views and the terminal loop.

mod above;
mod acp;
mod agent_task;
mod agents;
pub mod apart;
mod app;
pub mod ask;
mod brackets;
pub mod bridge;
pub mod broker;
#[cfg(unix)]
mod browser_socket;
mod card_page;
mod clash;
mod client;
mod clock;
pub mod compass;
pub mod compass_view;
mod conflicts;
mod context;
mod dock;
mod editor;
mod editorconfig;
mod emoji;
mod exercise;
mod explorer;
mod fanout;
mod field;
mod files;
mod find;
mod fold;
mod folders;
pub mod give;
mod graph;
mod guide;
pub mod handoff;
pub mod harness_discovery;
pub mod harness_setup;
mod ports;
pub use cellix_review::harness;
#[cfg(unix)]
pub mod harness_revisions;
pub mod hold;
mod inbox;
mod install;
pub mod integrations;
mod kernel;
pub(crate) use cellix_components::{keys, vscode_import};
mod kitty;
mod linger;
mod measures;
mod menu;
mod neovim;
mod notes;
mod outbox;
mod outline;
mod pace;
mod palette;
pub mod pane;
mod panels;
pub mod pdf_anchors;
mod pdfview;
pub mod plugin;
mod prof;
mod program;
mod recent;
mod remote;
mod rendered;
mod review;
mod roles;
mod rows;
pub(crate) mod rows_shown;
mod search;
pub mod server;
pub mod server_cli;
mod settings;
mod settings_page;
mod setup_page;
pub mod shell_path;
mod slow;
mod snippets;
mod source;
mod spell;
mod tasks;
mod team_core;
mod terminal;
#[cfg(test)]
pub(crate) mod test_program;
#[cfg(all(test, unix))]
mod test_program_tests;
mod theme;
mod threads;
mod timeline;
mod todos;
mod toolbar;
mod transcript;
mod transfer;
mod wake;
mod wheel;
mod workspaces;
mod zoom;

pub use app::App;
pub use terminal::{Options, run};

/// "1 line" or "N lines", as everything that counts lines says it.
pub(crate) fn lines_word(count: usize) -> String {
    if count == 1 {
        "1 line".to_string()
    } else {
        format!("{count} lines")
    }
}
