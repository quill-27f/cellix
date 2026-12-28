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

/// The three built-in runners that can also be started by direct commands.
pub fn disabled(command: cellix_input::Command, off: cellix_wire::state::DisabledStarters) -> bool {
    use cellix_input::Command::*;
    match command {
        OpenClaude => off.claude,
        OpenCodex => off.codex,
        OpenGemini => off.gemini,
        _ => false,
    }
}

/// Both windows draw the same groups and number only installed agents.
/// The app keeps the actual command, while a state window keeps a row index.
pub fn start_items<A: crate::menu::Choice>(
    rows: impl IntoIterator<Item = (cellix_wire::state::Starter, A)>,
    theme: &crate::theme::Theme,
) -> Vec<crate::menu::Item<A>> {
    use crate::menu::Item;
    use cellix_render::Icon;
    use cellix_wire::state::StarterKind::*;
    let mut items = Vec::new();
    let mut digits = "123456789"
        .chars()
        .zip(["1", "2", "3", "4", "5", "6", "7", "8", "9"]);
    let mut agents = false;
    let mut roles = false;
    for (row, action) in rows {
        let mut item = Item::new(row.name, action);
        let (icon, color) = match row.kind {
            Terminal => {
                if !items.is_empty() {
                    item = item.after_rule();
                }
                item = item.key(('t', "T"));
                mark(SHELL.1, theme)
            }
            Agent(like) => {
                if !agents {
                    item = item.after_rule();
                    agents = true;
                }
                if row.available
                    && let Some(key) = digits.next()
                {
                    item = item.key(key);
                }
                mark(&like, theme)
            }
            Role(like) => {
                if !roles {
                    items.push(Item::heading("Roles").after_rule());
                    roles = true;
                }
                if let Some(detail) = row.detail {
                    item = item.detail(detail);
                }
                like.map_or((Icon::File, theme.disabled), |p| mark(&p, theme))
            }
            Worktree => {
                items.push(
                    item.icon(Icon::Git, theme.activity.fg)
                        .after_rule()
                        .when(row.available),
                );
                continue;
            }
            ReviewWaiting => (Icon::Git, theme.attention),
        };
        items.push(if row.available {
            item.icon(icon, color)
        } else {
            item.icon(icon, theme.disabled)
                .note("not installed")
                .when(false)
        });
    }
    items
}
