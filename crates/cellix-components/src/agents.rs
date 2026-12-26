//! The agents Cellix knows, as the panel and Settings name them: what each is called and the
//! program it runs. Starting and watching them is the app's (`agents`).

/// Agents that can be started from here, as what the panel calls them and their programs.
pub const AGENTS: [(&str, &str); 7] = [
    ("Claude Code", "claude"),
    ("Codex", "codex"),
    ("Gemini CLI", "gemini"),
    ("OpenCode", "opencode"),
    ("Copilot CLI", "copilot"),
    ("Cursor CLI", "cursor-agent"),
    ("Kiro CLI", "kiro-cli"),
];

/// What the person's own agent works like when it speaks the Agent Client Protocol, and the
/// word kept for that in its `like`: Cellix talks to it over the protocol in a tab of its
/// own (`acp.rs`) rather than running it in a terminal.
pub const ACP: (&str, &str) = ("ACP agent", "acp");

/// What an agent the person added can work like, in the order the Add Agent dialog lists
/// them: Cellix's own agents, then any that speaks the Agent Client Protocol.
pub fn likes() -> impl Iterator<Item = (&'static str, &'static str)> {
    AGENTS.iter().copied().chain([ACP])
}

/// What the panel calls a plain shell, and what stands for it in `Hit::Start`.
pub const SHELL: (&str, &str) = ("Terminal", "shell");

/// What the panel calls a program.
pub fn display_name(program: &str) -> &'static str {
    if program == ACP.1 {
        return ACP.0;
    }
    let named = AGENTS.iter().find(|(_, p)| *p == program);
    named.map_or(SHELL.0, |(name, _)| name)
}

/// The mark an agent's rows carry, and its colour: the one its tab has in the side pane,
/// Cellix's own and never a vendor's logo. A terminal is its prompt.
pub fn mark(
    program: &str,
    theme: &crate::theme::Theme,
) -> (cellix_render::Icon, cellix_render::Rgb) {
    let shell = program == SHELL.1;
    let icon = crate::icons::program_icon(display_name(program), shell, false);
    (icon, crate::icons::icon_colour(icon, theme))
}
