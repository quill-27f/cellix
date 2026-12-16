use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::install::{Release, Way};

/// Account defaults with the workspace's choices overlaid. Legacy project
/// overrides survive until the owner explicitly chooses another value.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    /// `auto` (the default) follows the terminal. `dark` and `light` choose.
    pub theme: Option<String>,
    /// `simple` (the default), `vim`, or `neovim`, which needs `nvim` on the host.
    pub keymap: Option<String>,
    /// `direct`, `placeholder` or `cells`.
    pub tier: Option<String>,
    /// `false` makes the wheel jump by lines, for a slow link.
    pub smooth_scroll: Option<bool>,
    /// `false` keeps what shows something under way still: a dot where a spinner would turn.
    pub motion: Option<bool>,
    /// `false` keeps the caret still, in files, pages, text boxes and terminals. It blinks
    /// otherwise, as VS Code's does.
    pub cursor_blink: Option<bool>,
    /// How tall a row is where Cellix can set it: `airy` (the default), `comfortable`, or
    /// `terminal` for the terminal's own line, which is what a row is everywhere else.
    pub row_height: Option<String>,
    /// How large Cellix draws everything, words, icons, code and rows, in per cent of the
    /// new base size: one of `INTERFACE_SIZES`, 100 unless set. Where Cellix can't lay
    /// out a cell of its own (tmux, the cell tier) it changes nothing, and the terminal's zoom
    /// is the one.
    pub interface_size: Option<u16>,
    pub interface_base: Option<u16>,
    pub font_family: Option<String>,
    pub font_size: Option<u16>,
    /// Where the side pane stands beside the file: `right` (the default) or `left`, where it
    /// comes first, before the sidebar, for someone used to the chat on the left.
    pub side_pane: Option<String>,
    /// `false` hides the minimap, however wide the window.
    pub minimap: Option<bool>,
    /// `true` wraps long lines of code at the pane's width. Alt+Z changes one file.
    pub word_wrap: Option<bool>,
    /// `false` lets a page's text run the width of its pane, however wide. Otherwise it
    /// keeps to 88 columns, in the middle of a pane wider than that.
    pub reading_width: Option<bool>,
    /// `true` numbers a typeset page's source lines in a column at the pane's left edge, as
    /// code's are. Off unless set.
    pub page_line_numbers: Option<bool>,
    /// `false` lets the headers of the scopes scrolled into go by with the rest.
    pub sticky_scroll: Option<bool>,
    /// How many of those headers may stay at the top: 5 unless set, 0 for none.
    pub sticky_scroll_lines: Option<usize>,
    /// `false` leaves code's brackets in the text colour.
    pub bracket_pairs: Option<bool>,
    /// `false` leaves out the types and parameter names the language server would show
    /// inside the lines.
    pub inlay_hints: Option<bool>,
    /// `false` turns off spelling and grammar on pages.
    pub spell_check: Option<bool>,
    /// `false` keeps Cellix from telling the terminal when something needs the person.
    pub notify: Option<bool>,
    /// What opens web pages, before the system's own browser. `terminal-browser` works here.
    pub browser: Option<Vec<String>>,
    /// Language name to server command, overriding the built-in table.
    pub language_servers: HashMap<String, Vec<String>>,
    /// Language name to a formatter that reads the file on stdin and writes it to stdout,
    /// overriding the built-in one.
    pub formatters: HashMap<String, Vec<String>>,
    /// Keys set in place of a command's own, by the command's name in the palette. An empty
    /// list takes its keys away.
    pub keybindings: HashMap<String, Vec<String>>,
    /// Languages whose support the user said not to offer again.
    pub declined_languages: Vec<String>,
    /// What builds a paper, taking the file last. Without it, the first engine found.
    pub latex_engine: Option<Vec<String>>,
    /// Formats a file as it's saved, with its language server or formatter.
    pub format_on_save: Option<bool>,
    /// `off` (the default), `after_delay`, or `on_focus_change`, which saves a file as its
    /// editor loses the keys and as the terminal loses focus.
    pub auto_save: Option<String>,
    /// How long after the last change `after_delay` saves, in milliseconds.
    pub auto_save_delay: Option<u64>,
    /// The order the Comments pane lists in: `document` (the default), `newest` or `oldest`.
    /// Picked from the pane's menu, it's kept here for every session on the machine.
    pub comment_sort: Option<String>,
    /// Which agent's command line answers Ask's side questions, Polish and Validate:
    /// `claude`, `codex` or `gemini`. Unset or `auto`, the kind of agent in the side pane,
    /// else the first installed. Settings › Integrations calls it the Default agent, and
    /// `default_agent` names it too. Remote docs are read and posted through Claude Code
    /// whatever it says.
    #[serde(alias = "default_agent")]
    pub ask_agent: Option<String>,
    /// How many times a day the Default agent may update the summary of a tracked project
    /// open here by itself, as its evidence moves (a run ends, a review lands, a release
    /// ships): `off` (the default), `1`, `3` or `6`. Off, a summary is written only when
    /// the person asks, as it always was.
    pub compass_summaries: Option<String>,
    /// The MCP server, among those Claude Code knows, that a remote doc is read and posted
    /// through: its tools are the only ones the agent is allowed. Unset, the first review asks.
    pub remote_docs_mcp: Option<String>,
    /// The person's own agent runners: a command like `claude-ds` that wraps an agent's CLI,
    /// treated everywhere as the agent `like` names.
    pub agents: Vec<CustomAgent>,
    /// Agents turned off, so they're offered nowhere: a built-in's by its command, a custom
    /// one's by the name given it.
    pub disabled_agents: Vec<String>,
    /// The agent each role opens in from Manage harness's Team, by the role's file name:
    /// `claude` or `codex`. Picked there, it's kept here for every session on the machine.
    pub team_agents: HashMap<String, String>,
    /// `true` once VS Code's settings and keybindings were brought across, so the welcome
    /// page stops offering to.
    pub vscode_imported: Option<bool>,
    /// The agent last picked in Review with…, by its program: the one Source Control's Review
    /// starts on what a commit or a push would take. Kept for every session on the machine.
    pub review_agent: Option<String>,
}

/// One of the person's own agent runners, from the `agents` setting: `command` runs the
/// agent, and `like` says which of Cellix's agents it works like, so it gets that one's
/// marks, flags and treatment. The command is a name on the PATH or a path; Cellix never
/// reads the runner itself, only runs it.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct CustomAgent {
    pub name: String,
    pub command: String,
    pub like: String,
}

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

/// Which `compass_summaries` choice a setting names, whatever was written in it: off unless
/// it's one of the others.
pub fn compass_summaries_name(setting: Option<&str>) -> &'static str {
    COMPASS_SUMMARIES
        .iter()
        .map(|c| c.0)
        .find(|name| Some(*name) == setting.map(str::trim))
        .unwrap_or("off")
}

/// How many summaries a day a `compass_summaries` setting allows: none when off.
pub fn summaries_a_day(setting: Option<&str>) -> usize {
    compass_summaries_name(setting).parse().unwrap_or(0)
}

/// Which default agent choice `ask_agent` names, whatever was written in it.
pub fn default_agent_name(setting: Option<&str>) -> &'static str {
    match setting.and_then(crate::ask::Cli::from_setting) {
        Some(crate::ask::Cli::Claude) => "claude",
        Some(crate::ask::Cli::Codex) => "codex",
        Some(crate::ask::Cli::Gemini) => "gemini",
        None => "auto",
    }
}

/// The row heights `row_height` can name, with how many of the terminal's lines each is
/// tall. The first is what an unset one means.
pub const ROW_HEIGHTS: [(&str, f32); 3] = [("airy", 1.4), ("comfortable", 1.2), ("terminal", 1.0)];

/// The row height a `row_height` setting names, whatever was written in it.
pub fn row_height_name(setting: Option<&str>) -> &'static str {
    let named = ROW_HEIGHTS.iter().find(|(name, _)| Some(*name) == setting);
    named.unwrap_or(&ROW_HEIGHTS[0]).0
}

/// How many of the terminal's lines a row is tall under that setting.
pub fn row_height_times(setting: Option<&str>) -> f32 {
    let name = row_height_name(setting);
    let named = ROW_HEIGHTS.iter().find(|(known, _)| *known == name);
    named.map_or(1.0, |(_, times)| *times)
}

/// The sides `side_pane` can name, the first what an unset one means.
pub const SIDE_PANES: [&str; 2] = ["right", "left"];

/// The side a `side_pane` setting names, whatever was written in it.
pub fn side_pane_name(setting: Option<&str>) -> &'static str {
    SIDE_PANES
        .iter()
        .find(|side| Some(**side) == setting)
        .copied()
        .unwrap_or(SIDE_PANES[0])
}

/// The sizes Settings' Interface size offers, in per cent of the terminal's: steps a browser
/// and VS Code also take, from a little smaller to twice as large.
pub use cellix_render::typeface::INTERFACE_SIZES;

/// The size an `interface_size` setting asks for, as the nearest of `INTERFACE_SIZES`:
/// 100 unless set.
pub fn interface_size_percent(setting: Option<u16>) -> u16 {
    let asked = setting.unwrap_or(100);
    *INTERFACE_SIZES
        .iter()
        .min_by_key(|size| size.abs_diff(asked))
        .unwrap_or(&100)
}

/// The size a step larger or smaller than `percent`, if there is one.
pub fn interface_size_step(percent: u16, larger: bool) -> Option<u16> {
    let at = INTERFACE_SIZES.iter().position(|size| *size == percent)?;
    if larger {
        INTERFACE_SIZES.get(at + 1).copied()
    } else {
        at.checked_sub(1).map(|at| INTERFACE_SIZES[at])
    }
}

const OWNED_KEYS: &str = "_cellix_owned_keys";

fn read(path: &Path) -> Option<serde_json::Map<String, serde_json::Value>> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

#[cfg(test)]
thread_local! {
    /// A home folder of a test's own, for what it does on this thread: approving a harness
    /// writes its record and Compass's tracking under the home folder, which a test must never
    /// reach. Unset, it's `$HOME`, as outside tests.
    pub(crate) static TEST_HOME: std::cell::RefCell<Option<PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

/// The person's home folder, where `.config/cellix` is.
pub(crate) fn home() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(home) = TEST_HOME.with(|home| home.borrow().clone()) {
        return Some(home);
    }
    std::env::var_os("HOME").map(PathBuf::from)
}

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

pub use cellix_wire::SettingsScope as Scope;

impl Settings {
    /// An old user-wide value remains the default in projects without an override.
    /// Opening a project never writes its settings file.
    pub(crate) fn store_scoped(
        user: &Path,
        root: &Path,
        key: &str,
        value: serde_json::Value,
    ) -> std::io::Result<()> {
        match scope_of(key) {
            Some(Scope::Workspace) => {
                let folder = root.join(".cellix");
                let path = folder.join("settings.json");
                if folder.is_symlink() || path.is_symlink() {
                    return Err(std::io::Error::other(
                        "Workspace settings cannot follow a symbolic link",
                    ));
                }
                Self::store_in(&path, key, value)
            }
            Some(Scope::Window | Scope::Machine) => Self::store_in(user, key, value),
            None => Err(std::io::Error::other(format!("Unknown setting {key}"))),
        }
    }

    pub(crate) fn merge(&mut self, other: Self) {
        self.theme = other.theme.or(self.theme.take());
        self.smooth_scroll = other.smooth_scroll.or(self.smooth_scroll.take());
        self.motion = other.motion.or(self.motion.take());
        self.cursor_blink = other.cursor_blink.or(self.cursor_blink.take());
        self.row_height = other.row_height.or(self.row_height.take());
        self.interface_size = other.interface_size.or(self.interface_size.take());
        self.interface_base = other.interface_base.or(self.interface_base);
        self.font_family = other.font_family.or(self.font_family.take());
        self.font_size = other.font_size.or(self.font_size);
        self.side_pane = other.side_pane.or(self.side_pane.take());
        self.minimap = other.minimap.or(self.minimap.take());
        self.inlay_hints = other.inlay_hints.or(self.inlay_hints.take());
        self.keymap = other.keymap.or(self.keymap.take());
        self.tier = other.tier.or(self.tier.take());
        self.browser = other.browser.or(self.browser.take());
        self.spell_check = other.spell_check.or(self.spell_check.take());
        self.bracket_pairs = other.bracket_pairs.or(self.bracket_pairs.take());
        self.word_wrap = other.word_wrap.or(self.word_wrap.take());
        self.reading_width = other.reading_width.or(self.reading_width.take());
        self.page_line_numbers = other.page_line_numbers.or(self.page_line_numbers.take());
        self.sticky_scroll = other.sticky_scroll.or(self.sticky_scroll.take());
        self.sticky_scroll_lines = other
            .sticky_scroll_lines
            .or(self.sticky_scroll_lines.take());
        self.notify = other.notify.or(self.notify.take());
        self.language_servers.extend(other.language_servers);
        self.formatters.extend(other.formatters);
        self.keybindings.extend(other.keybindings);
        self.declined_languages.extend(other.declined_languages);
        self.latex_engine = other.latex_engine.or(self.latex_engine.take());
        self.format_on_save = other.format_on_save.or(self.format_on_save.take());
        self.auto_save = other.auto_save.or(self.auto_save.take());
        self.auto_save_delay = other.auto_save_delay.or(self.auto_save_delay.take());
        self.comment_sort = other.comment_sort.or(self.comment_sort.take());
        self.ask_agent = other.ask_agent.or(self.ask_agent.take());
        self.compass_summaries = other.compass_summaries.or(self.compass_summaries.take());
        self.remote_docs_mcp = other.remote_docs_mcp.or(self.remote_docs_mcp.take());
        self.agents.extend(other.agents);
        self.disabled_agents.extend(other.disabled_agents);
        self.team_agents.extend(other.team_agents);
        self.review_agent = other.review_agent.or(self.review_agent.take());
        self.vscode_imported = other.vscode_imported.or(self.vscode_imported.take());
    }

    pub fn code_font(&self) -> cellix_render::CodeFont {
        cellix_render::CodeFont::new(self.font_family.as_deref(), self.font_size)
    }

    /// The words the user has said are right.
    pub fn words_file() -> Option<PathBuf> {
        if cfg!(test) {
            return None;
        }
        let home = PathBuf::from(std::env::var_os("HOME")?);
        Some(home.join(".config/cellix/words.txt"))
    }

    /// The user's own settings file.
    pub(crate) fn user_file() -> Option<PathBuf> {
        Some(home()?.join(".config/cellix/settings.json"))
    }

    /// Saves one setting to the user's file, keeping everything else in it.
    pub fn store(key: &str, value: serde_json::Value) -> std::io::Result<()> {
        // Tests click through the page, and must not reach a real home folder.
        if cfg!(test) {
            return Ok(());
        }
        let file = Self::user_file().ok_or(std::io::ErrorKind::NotFound)?;
        Self::store_in(&file, key, value)
    }

    pub(crate) fn store_in(
        file: &Path,
        key: &str,
        value: serde_json::Value,
    ) -> std::io::Result<()> {
        crate::integrations::with_settings_lock(file, || {
            let mut settings = crate::integrations::read_settings(file)?;
            if key == "interface_size" {
                settings.insert("interface_base".into(), 110.into());
            }
            if key == "ask_agent" {
                settings.remove("default_agent");
            }
            // Preserve a legacy project preference until its owner chooses.
            // Remember the key, never the contents of another project's file.
            if matches!(scope_of(key), Some(Scope::Machine | Scope::Window)) {
                let owned = settings
                    .entry(OWNED_KEYS)
                    .or_insert_with(|| serde_json::json!([]));
                let keys = owned.as_array_mut().ok_or_else(|| {
                    std::io::Error::other("Expected an array of scoped setting names")
                })?;
                if !keys.iter().any(|k| k == key) {
                    keys.push(key.into());
                }
            }
            settings.insert(key.to_string(), value);
            crate::integrations::write_settings_raw(file, &settings)
        })
    }

    pub fn load(root: &Path) -> Self {
        // Tests read nobody's own settings: an order or a keymap picked on the machine would
        // change what they see.
        let user = if cfg!(test) { None } else { Self::user_file() };
        Self::load_with(user.as_deref(), root)
    }

    /// The same, with the user's own file at `user`, if there's one.
    pub(crate) fn load_with(user: Option<&Path>, root: &Path) -> Self {
        let mut settings = Self::default();
        let mut project = read(&root.join(".cellix/settings.json"));
        if let Some(path) = user
            && let Some(data) = read(path)
        {
            if let Some(project) = &mut project
                && let Some(keys) = data.get(OWNED_KEYS).and_then(|v| v.as_array())
            {
                for key in keys.iter().filter_map(|k| k.as_str()) {
                    if data.contains_key(key)
                        && matches!(scope_of(key), Some(Scope::Machine | Scope::Window))
                    {
                        project.remove(key);
                    }
                }
            }
            let mut found = serde_json::from_value::<Self>(data.into()).unwrap_or_default();
            if found.interface_base.is_none()
                && let Some(old) = found.interface_size
            {
                // A concurrent client may already have converted or changed it.
                // Keep the conversion in memory even in a read-only home.
                let convert = cellix_render::typeface::from_legacy_percent;
                found.interface_size = Some(convert(old));
                found.interface_base = Some(110);
                let _ = crate::integrations::with_settings_lock(path, || {
                    let mut data = crate::integrations::read_settings(path)?;
                    if !data.contains_key("interface_base")
                        && data.get("interface_size").and_then(|v| v.as_u64()) == Some(old.into())
                    {
                        data.insert("interface_base".into(), 110.into());
                        data.insert("interface_size".into(), convert(old).into());
                        crate::integrations::write_settings_raw(path, &data)?;
                    }
                    Ok(())
                });
            }
            settings.merge(found);
        }
        if let Some(data) = project
            && let Ok(found) = serde_json::from_value(data.into())
        {
            settings.merge(found);
        }
        settings
    }
}

/// A language server: the languages it covers, how it starts, and the ways to install it,
/// in the order they're tried (see `install`).
pub struct Server {
    pub languages: &'static [&'static str],
    pub command: &'static [&'static str],
    pub ways: &'static [Way],
}

const fn server(
    languages: &'static [&'static str],
    command: &'static [&'static str],
    ways: &'static [Way],
) -> Server {
    Server {
        languages,
        command,
        ways,
    }
}

/// clangd as each Linux's packages name it.
const CLANGD: &[(&str, &str)] = &[
    ("dnf", "clang-tools-extra"),
    ("apt", "clangd"),
    ("pacman", "clang"),
    ("zypper", "clang-tools"),
    ("apk", "clang-extra-tools"),
];

/// The popular servers. A language without one still has colour and word completion.
pub const SERVERS: [Server; 27] = [
    server(
        &["Rust"],
        &["rust-analyzer"],
        &[
            Way::Tool("rustup component add rust-analyzer", "rustup"),
            Way::Brew("rust-analyzer"),
            Way::Release(Release::RustAnalyzer),
        ],
    ),
    server(
        &["Python"],
        &["pyright-langserver", "--stdio"],
        &[Way::Npm("pyright"), Way::Brew("pyright")],
    ),
    server(
        &["TypeScript", "TSX", "JavaScript"],
        &["typescript-language-server", "--stdio"],
        &[
            Way::Npm("typescript typescript-language-server"),
            Way::Brew("typescript-language-server"),
        ],
    ),
    server(
        &["Go"],
        &["gopls"],
        &[
            Way::Tool("go install golang.org/x/tools/gopls@latest", "Go"),
            Way::Brew("gopls"),
        ],
    ),
    server(&["Java"], &["jdtls"], &[Way::Brew("jdtls")]),
    server(
        &["C#"],
        &["csharp-ls"],
        &[Way::Tool(
            "dotnet tool install --global csharp-ls",
            "the .NET SDK",
        )],
    ),
    server(
        &["C", "C++"],
        &["clangd"],
        &[Way::Brew("llvm"), Way::System(CLANGD)],
    ),
    server(
        &["Kotlin"],
        &["kotlin-language-server"],
        &[Way::Brew("kotlin-language-server")],
    ),
    server(
        &["Swift"],
        &["sourcekit-lsp"],
        &[
            Way::Mac("xcode-select --install"),
            Way::Needs("Swift, from swift.org"),
        ],
    ),
    server(
        &["PHP"],
        &["intelephense", "--stdio"],
        &[Way::Npm("intelephense")],
    ),
    server(
        &["Ruby"],
        &["ruby-lsp"],
        &[Way::Tool(
            "gem install --user-install --bindir ~/.local/bin ruby-lsp",
            "Ruby",
        )],
    ),
    server(
        &["Lua"],
        &["lua-language-server"],
        &[Way::Brew("lua-language-server")],
    ),
    server(&["Scala"], &["metals"], &[Way::Brew("metals")]),
    server(&["Elixir"], &["elixir-ls"], &[Way::Brew("elixir-ls")]),
    server(
        &["Haskell"],
        &["haskell-language-server-wrapper", "--lsp"],
        &[Way::Brew("haskell-language-server")],
    ),
    server(
        &["Zig"],
        &["zls"],
        &[Way::Brew("zls"), Way::Release(Release::Zls)],
    ),
    server(
        &["Dart"],
        &["dart", "language-server", "--protocol=lsp"],
        &[Way::Brew("dart"), Way::Needs("the Dart SDK, from dart.dev")],
    ),
    server(
        &["Shell"],
        &["bash-language-server", "start"],
        &[
            Way::Npm("bash-language-server"),
            Way::Brew("bash-language-server"),
        ],
    ),
    server(
        &["Terraform"],
        &["terraform-ls", "serve"],
        &[
            Way::Brew("hashicorp/tap/terraform-ls"),
            Way::Release(Release::TerraformLs),
        ],
    ),
    server(
        &["YAML"],
        &["yaml-language-server", "--stdio"],
        &[
            Way::Npm("yaml-language-server"),
            Way::Brew("yaml-language-server"),
        ],
    ),
    server(
        &["TOML"],
        &["taplo", "lsp", "stdio"],
        &[Way::Brew("taplo"), Way::Release(Release::Taplo)],
    ),
    server(
        &["HTML"],
        &["vscode-html-language-server", "--stdio"],
        &[Way::Npm("vscode-langservers-extracted")],
    ),
    server(
        &["CSS"],
        &["vscode-css-language-server", "--stdio"],
        &[Way::Npm("vscode-langservers-extracted")],
    ),
    server(
        &["JSON"],
        &["vscode-json-language-server", "--stdio"],
        &[Way::Npm("vscode-langservers-extracted")],
    ),
    server(
        &["Dockerfile"],
        &["docker-langserver", "--stdio"],
        &[Way::Npm("dockerfile-language-server-nodejs")],
    ),
    server(
        &["LaTeX"],
        &["texlab"],
        &[Way::Brew("texlab tectonic"), Way::Release(Release::Texlab)],
    ),
    server(
        &["Markdown"],
        &["marksman", "server"],
        &[Way::Brew("marksman"), Way::Release(Release::Marksman)],
    ),
];

/// The server for a language when settings don't name one.
pub fn default_server(language: &str) -> Option<Vec<String>> {
    let found = SERVERS.iter().find(|s| s.languages.contains(&language))?;
    Some(found.command.iter().map(|s| s.to_string()).collect())
}

impl Settings {
    /// The formatter for a language: the one settings name, or the built-in one.
    pub fn formatter(&self, language: &str) -> Option<Vec<String>> {
        if let Some(own) = self.formatters.get(language) {
            return Some(own.clone());
        }
        formatter(language).map(|tool| tool.iter().map(|s| s.to_string()).collect())
    }
}

/// A formatter that reads a file on stdin and writes it to stdout, for when no language
/// server offers formatting. The file's name goes on the end where a tool needs it.
pub fn formatter(language: &str) -> Option<&'static [&'static str]> {
    Some(match language {
        "Rust" => &["rustfmt", "--edition", "2024"],
        "Go" => &["gofmt"],
        "Python" => &["ruff", "format", "-"],
        "C" | "C++" => &["clang-format"],
        "Shell" => &["shfmt"],
        "Terraform" => &["terraform", "fmt", "-"],
        "Swift" => &["swift-format"],
        "Lua" => &["stylua", "-"],
        "Zig" => &["zig", "fmt", "--stdin"],
        "JavaScript" | "TypeScript" | "TSX" | "JSON" | "HTML" | "CSS" | "YAML" | "Markdown" => {
            &["prettier", "--stdin-filepath"]
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_keeps_the_rest_of_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("cellix/settings.json");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, r#"{"keymap":"vim"}"#).unwrap();
        Settings::store_in(&file, "theme", "light".into()).unwrap();
        let saved: Settings = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(saved.theme.as_deref(), Some("light"));
        assert_eq!(saved.keymap.as_deref(), Some("vim"));
    }

    /// The comment order is read from the user's file, and a workspace's own file overrides
    /// it, as every other key.
    #[test]
    fn a_workspaces_comment_order_overrides_the_users() {
        let home = tempfile::tempdir().unwrap();
        let user = home.path().join("settings.json");
        fs::write(&user, r#"{"comment_sort":"newest"}"#).unwrap();
        let root = tempfile::tempdir().unwrap();
        let read = Settings::load_with(Some(&user), root.path());
        assert_eq!(read.comment_sort.as_deref(), Some("newest"));
        fs::create_dir_all(root.path().join(".cellix")).unwrap();
        let own = r#"{"comment_sort":"oldest"}"#;
        fs::write(root.path().join(".cellix/settings.json"), own).unwrap();
        let read = Settings::load_with(Some(&user), root.path());
        assert_eq!(read.comment_sort.as_deref(), Some("oldest"));
    }
}
