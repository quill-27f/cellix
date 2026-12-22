//! What Settings lists, as values: the person's own agents, the choices a setting can name,
//! and which file each setting is saved in. Reading and writing them is the app's.

pub use cellix_wire::SettingsScope as Scope;
pub use cellix_wire::settings::CustomAgent;

/// The agent choices `ask_agent` can name, in the order Settings shows them.
pub const DEFAULT_AGENTS: [(&str, &str); 4] = [
    ("auto", "Auto"),
    ("claude", "Claude"),
    ("codex", "Codex"),
    ("gemini", "Gemini"),
];

/// The choices `compass_summaries` can name, in the order Settings shows them: how many
/// summaries a day the Default agent may write by itself.
pub const COMPASS_SUMMARIES: [(&str, &str); 4] = [
    ("off", "Off"),
    ("1", "1 a day"),
    ("3", "3 a day"),
    ("6", "6 a day"),
];

/// The owner determines both the listing in Settings and where a change is saved.
pub fn scope_of(key: &str) -> Option<Scope> {
    Some(match key {
        "theme" | "tier" | "keymap" | "keybindings" | "vscode_imported" | "notify" | "browser"
        | "motion" | "smooth_scroll" | "cursor_blink" | "row_height" | "interface_size"
        | "interface_base" | "font_family" | "font_size" => Scope::Window,
        "side_pane"
        | "minimap"
        | "word_wrap"
        | "reading_width"
        | "page_line_numbers"
        | "sticky_scroll"
        | "sticky_scroll_lines"
        | "bracket_pairs"
        | "inlay_hints"
        | "spell_check"
        | "format_on_save"
        | "auto_save"
        | "auto_save_delay"
        | "ask_agent"
        | "default_agent"
        | "compass_summaries"
        | "team_agents"
        | "review_agent" => Scope::Workspace,
        "agents" | "disabled_agents" | "language_servers" | "formatters" | "declined_languages"
        | "latex_engine" | "remote_docs_mcp" | "comment_sort" => Scope::Machine,
        _ => return None,
    })
}
