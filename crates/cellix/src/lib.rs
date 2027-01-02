//! The Cellix application: state, views and the terminal loop.

mod above;
mod acp;
mod agent_task;
mod agents;
pub mod apart;
mod app;
pub mod ask;
mod asked;
mod brackets;
pub mod bridge;
pub mod broker;
#[cfg(unix)]
mod browser_socket;
mod card_page;
#[cfg(unix)]
mod cargo_copy;
mod clash;
mod client;
mod clock;
pub mod compass;
pub mod compass_view;
mod conflicts;
mod context;
mod dock;
mod durable;
mod editor;
mod editorconfig;
pub(crate) use cellix_components::emoji;
mod exercise;
mod explorer;
mod fanout;
mod field;
mod files;
mod find;
mod fold;
mod folders;
pub mod give;
mod guide;
pub mod handoff;
pub mod harness_discovery;
pub mod harness_setup;
mod held_page;
pub mod input_trace;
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
pub use kernel::settle as settle_kernels;
mod kitty;
#[cfg(unix)]
mod last_words;
#[cfg(unix)]
mod ledger;
mod linger;
pub mod machine;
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
pub mod private;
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
mod shown;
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
pub(crate) use cellix_components::toolbar;
mod transcript;
mod transfer;
mod wake;
pub(crate) use cellix_components::wheel;
mod workspaces;
pub(crate) use cellix_components::zoom;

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

/// Fails a test build that would keep `path` outside a temporary folder, where the person's own
/// Cellix and Claude Code read it: a leak shows as a failed test the first time, rather than as
/// their recent folders, routes or plugin rewritten (#166). Nothing outside tests.
#[track_caller]
pub(crate) fn kept_apart_in_tests(path: &std::path::Path) {
    #[cfg(test)]
    test_env::assert_temporary(path);
    let _ = path;
}

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../test_env.rs"]
mod test_env;

#[cfg(test)]
mod every_test_build {
    use std::path::{Path, PathBuf};

    /// Each test binary of the workspace and Desktop includes `crates/test_env.rs`, so none
    /// runs with the person's own home, cache or data folder: one that leaves it out would
    /// start Cellix, hosts and brokers that reach theirs (#166).
    #[test]
    fn every_test_build_stands_in_a_home_of_its_own() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut roots: Vec<PathBuf> = Vec::new();
        let listed = |dir: PathBuf| -> Vec<PathBuf> {
            std::fs::read_dir(dir)
                .map(|entries| entries.flatten().map(|e| e.path()).collect())
                .unwrap_or_default()
        };
        let mut packages = listed(root.join("crates"));
        packages.push(root.join("desktop"));
        for package in packages {
            if !package.join("Cargo.toml").is_file() {
                continue;
            }
            roots.extend(
                ["src/lib.rs", "src/main.rs"]
                    .map(|file| package.join(file))
                    .into_iter()
                    .filter(|file| file.is_file()),
            );
            for dir in ["tests", "src/bin", "benches"] {
                roots.extend(
                    listed(package.join(dir))
                        .into_iter()
                        .filter(|file| file.extension().is_some_and(|e| e == "rs")),
                );
            }
        }
        assert!(roots.len() > 20, "found only {roots:?}");
        let missing: Vec<_> = roots
            .iter()
            .filter(|file| {
                let text = std::fs::read_to_string(file).unwrap();
                !(text.contains("test_env.rs\"]") && text.contains("mod test_env;"))
            })
            .collect();
        assert!(missing.is_empty(), "no stand-in home in {missing:?}");
    }
}
