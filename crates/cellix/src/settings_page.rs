//! Settings, as a page in a tab: its sections, cards and switches, drawn by
//! `cellix_components::settings_page` so a state window draws it the same (#115). What's on
//! this machine is looked for here.

pub use cellix_components::settings_page::*;

use crate::install::Machine;
use crate::integrations;
use crate::settings::SERVERS;

/// What's on this machine: the agents and their hooks, the terminal browser, and for each
/// language server whether it's installed and what installing it does. Looking touches the
/// disk, so it's done on opening the page and after an install.
pub fn look(machine: &Machine) -> Found {
    let var = |name: &str| std::env::var(name).ok();
    Found {
        claude: integrations::on_path("claude", var),
        claude_installed: integrations::claude_installed(var),
        codex: integrations::on_path("codex", var),
        codex_installed: integrations::codex_installed(var),
        gemini: integrations::on_path("gemini", var),
        gemini_installed: integrations::gemini_installed(var),
        kiro: integrations::on_path("kiro-cli", var),
        kiro_installed: integrations::kiro_installed(var),
        opencode: integrations::on_path("opencode", var),
        copilot: integrations::on_path("copilot", var),
        cursor: integrations::on_path("cursor-agent", var),
        browser: machine.executable("terminal-browser").is_some(),
        ghostty_keeps_cmd_d: integrations::ghostty_keeps_cmd_d(var),
        // Where installs put them too, which the PATH may lack.
        servers: SERVERS
            .iter()
            .map(|s| machine.find(s.command[0]).is_some())
            .collect(),
        plans: SERVERS
            .iter()
            .map(|s| crate::install::plan(s, machine))
            .collect(),
    }
}
