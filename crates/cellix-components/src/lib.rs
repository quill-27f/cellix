//! Layout, drawing and interaction shared by Cellix windows.
pub mod agent_form;
pub mod agent_task;
pub mod agents;
pub mod cdp;
pub mod code_rows;
pub mod commands;
pub mod compass;
pub mod console;
pub mod diagnostics;
pub mod dialog;
pub mod emoji;
pub mod field;
pub mod find;
pub mod foot;
pub mod give;
pub mod icons;
pub mod keys;
pub mod links;
pub mod look;
pub mod machine;
pub mod machine_page;
pub mod markdown;
pub mod measures;
pub mod menu;
pub mod page;
pub mod palette;
pub mod panels;
pub mod ports;
pub mod private;
pub mod remote;
pub mod review;
pub mod search;
pub mod servers;
pub mod settings;
pub mod settings_page;
pub mod setup_page;
pub mod sidebar;
pub mod state;
pub mod suggest;
pub mod support;
pub mod tabs;
pub mod terminal;
pub mod theme;
pub mod threads;
pub mod todos;
pub mod toolbar;
pub mod tree;
pub mod vscode_import;
pub mod want;
pub mod whole;
pub mod worktree;
pub mod wrap;

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../test_env.rs"]
mod test_env;
