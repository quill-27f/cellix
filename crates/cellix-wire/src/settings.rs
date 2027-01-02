//! Settings' values (#115, 1.37): what the page shows of this machine, the person's settings
//! and their own agents, which a server sends a state window to draw, and what a press there
//! changes. The app reads and writes them; nothing here touches a disk.

use serde::{Deserialize, Serialize};

/// A page of Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Section {
    Appearance,
    Editor,
    Integrations,
    Keyboard,
}

/// How code is laid out and coloured, each a switch in Appearance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorView {
    pub bracket_pairs: bool,
    pub word_wrap: bool,
    pub sticky_scroll: bool,
}

/// What was found on this machine. Looking touches the disk, so it happens on opening and
/// after a change rather than every frame.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub claude: bool,
    pub claude_installed: bool,
    pub codex: bool,
    pub codex_installed: bool,
    pub gemini: bool,
    pub gemini_installed: bool,
    pub kiro: bool,
    pub kiro_installed: bool,
    pub opencode: bool,
    pub copilot: bool,
    pub cursor: bool,
    /// Whether terminal-browser is on the path.
    pub browser: bool,
    /// Whether Ghostty keeps Cmd+D, when this is Ghostty.
    pub ghostty_keeps_cmd_d: Option<bool>,
    /// For each of `SERVERS`, whether it's installed.
    pub servers: Vec<bool>,
    /// For each of `SERVERS`, what installing it does on this machine.
    pub plans: Vec<Plan>,
}

impl Found {
    /// What installing a server does on this machine.
    pub fn plan(&self, index: usize) -> Option<&Plan> {
        self.plans.get(index)
    }
}

/// What a server's Install does on this machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]

pub enum Plan {
    /// A command for `sh`, and how its row says it: "Runs" and the command, or for a build
    /// that's fetched, where from and where to.
    Run { shell: String, says: String },
    /// Nothing here can install it: what's needed, and a command for the person to run, where
    /// one would help.
    Needs { says: String, copy: Option<String> },
}

impl Plan {
    /// The words its row shows while it's pointed at.
    pub fn says(&self) -> &str {
        match self {
            Plan::Run { says, .. } | Plan::Needs { says, .. } => says,
        }
    }

    /// A word or two its row shows at rest: the tool that installs it ("npm", "brew", "go"),
    /// where a build is fetched from ("GitHub"), or what it needs ("needs .NET SDK").
    pub fn tag(&self) -> String {
        let says = self.says();
        if let Some(from) = says.strip_prefix("Fetches ") {
            let (_, after) = from.split_once(" from ").unwrap_or(("", from));
            return after
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .to_string();
        }
        if let Some(command) = says.strip_prefix("Runs ") {
            return command
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .to_string();
        }
        let needs = says.strip_prefix("Needs ").unwrap_or(says);
        let first = needs.split(',').next().unwrap_or(needs).trim();
        format!("needs {}", first.strip_prefix("the ").unwrap_or(first))
    }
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

/// What a press on the page does, as `settings_page::Control` names it, with its words owned
/// so it crosses the wire. Navigation (a page, a scope, the filter) stays in the window; the
/// rest changes a setting, starts an install or asks something of the app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Press {
    Scope(crate::SettingsScope),
    Section(Section),
    Theme(String),
    RowHeight(String),
    InterfaceSize(u16),
    FontFamily,
    FontSize,
    DesktopSettings,
    SidePane(String),
    LayoutDefault(usize),
    LayoutRename(usize),
    LayoutDelete(usize),
    SmoothScroll,
    Motion,
    Minimap,
    BracketPairs,
    WordWrap,
    StickyScroll,
    InlayHints,
    Notify,
    Keymap(String),
    FormatOnSave,
    AutoSave(String),
    ReadingWidth,
    CursorBlink,
    ClearFilter,
    Shortcut(usize),
    ResetShortcut(usize),
    ClaudeCode,
    Codex,
    Gemini,
    Kiro,
    Ghostty,
    InstallServer(usize),
    CopyServer(usize),
    InstallBrowser,
    CopyInstall(String),
    RemoteDocs,
    DefaultAgent(String),
    CompassSummaries(String),
    DefaultCustom(usize),
    EditAgent(usize),
    RemoveAgent(usize),
    AddFound(usize),
    AddAgent,
    ToggleAgent(String),
    /// A window edits its own copy. Save checks the list it opened on.
    SaveAgent {
        editing: Option<usize>,
        runner: CustomAgent,
    },
    /// A delayed press must not reverse the same change made elsewhere.
    SetAgent {
        key: String,
        enabled: bool,
    },
    /// A font picked in the window's own list (1.107).
    UseFont(String),
    UseFontSize(u16),
    /// A key pressed while a command's new keys are recorded (1.107): every key is one of
    /// them, even those that would otherwise quit or close.
    RecordKey {
        key: crate::Key,
        mods: crate::Mods,
    },
    /// A press from a newer window this server doesn't know.
    #[serde(untagged)]
    Unknown(rmpv::Value),
}

/// From here a window picks a font in a list of its own.
pub const FONTS_SINCE: u16 = 107;

/// From here a window sends the keys pressed for a command.
pub const RECORDS_SINCE: u16 = 107;

/// The settings as they stand, as the page draws them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Values {
    pub theme: String,
    pub row_height: String,
    /// Interface size, in per cent.
    pub interface_size: u16,
    pub font: cellix_render::CodeFont,
    /// Where the side pane stands, `right` or `left`.
    pub side_pane: String,
    pub keymap: String,
    pub smooth_scroll: bool,
    pub motion: bool,
    pub minimap: bool,
    pub view: EditorView,
    pub inlay_hints: bool,
    pub format_on_save: bool,
    pub reading_width: bool,
    pub cursor_blink: bool,
    pub auto_save: String,
    pub notify: bool,
    pub default_agent: String,
    /// The `compass_summaries` choice: `off`, `1`, `3` or `6`.
    pub compass_summaries: String,
    /// The person's own runners that work, by name, in the order they were added.
    pub custom_agents: Vec<String>,
}

/// A command and its keys, as the Keyboard page lists it: by the palette's name for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shortcut {
    pub name: String,
    pub keys: Vec<String>,
    /// Set by the person, rather than Cellix's own.
    pub user: bool,
}

/// A layout's picture: its panes and where the file stands, in a box of its own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preview {
    pub panes: Vec<cellix_render::Rect>,
    pub file: Option<cellix_render::Rect>,
}

/// The Settings page a window shows, whole: what it draws from, which the server sends while
/// the page is open in that window (1.37).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    pub values: Values,
    pub found: Found,
    /// Whether the window is Desktop's, which keeps its own appearance.
    pub desktop: bool,
    /// Whether that Desktop has a browser of its own.
    pub browser: bool,
    /// The person's own runners, for the Your agents card.
    pub agents: Vec<CustomAgent>,
    /// Runners found on the PATH that nothing has added, each with the agent it wraps.
    pub runners: Vec<(String, String)>,
    /// The runners whose command isn't there, by name.
    pub missing: Vec<String>,
    /// Agents turned off, by command or name.
    pub disabled: Vec<String>,
    pub shortcuts: Vec<Shortcut>,
    pub layouts: Vec<String>,
    pub previews: Vec<Preview>,
    pub layout_default: usize,
    /// What the last action did.
    pub note: String,
    /// An install under way, whose button turns while it runs.
    pub installing: Option<Press>,
    /// A server whose install failed, and why.
    pub failed: Option<(usize, String)>,
    /// A command whose new keys are being pressed, and those pressed so far.
    pub recording: Option<(usize, Option<String>)>,
    /// Counts each time the app opened the page at a place: a window goes to `section` and
    /// `scope` when it changes, and keeps its own place otherwise.
    pub opened: u64,
    pub section: Option<Section>,
    pub scope: Option<crate::SettingsScope>,
}

/// The first minor whose servers send the Settings page and take its presses.
pub const SETTINGS_MINOR: u16 = 37;

/// First server that accepts local agent drafts and explicit agent switches.
pub const AGENT_FORM_SINCE: u16 = 85;

/// The first minor whose window sends, with a press that names a row by its place in a list,
/// the revision of that list it painted, and whose server refuses the press where the list has
/// changed since: another window had deleted a layout, and Delete took the one after it (#134).
/// Neither end sends or takes such a press with a peer from before.
pub const ROWS_CHECKED_MINOR: u16 = 43;

/// A list of the page's whose rows a press names by place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    Layouts,
    /// Your agents, the person's own runners.
    Agents,
    /// Runners found on the PATH that nothing has added.
    Found,
    /// Language servers, by whether each is installed.
    Servers,
}

impl List {
    /// What a press on a row that's moved says, in the row's own words. Another window, an
    /// agent or the app itself may have changed it (an install ending, a runner turning up),
    /// and which can't be told, so it says when.
    pub fn changed(self) -> &'static str {
        match self {
            List::Layouts => {
                "The layouts changed since they were drawn, so nothing was done. Choose again."
            }
            List::Agents => {
                "Your agents changed since they were drawn, so nothing was done. Choose again."
            }
            List::Found => {
                "The agents found changed since they were drawn, so nothing was done. Choose again."
            }
            List::Servers => {
                "The language servers changed since they were drawn, so nothing was done. Choose again."
            }
        }
    }
}

impl Press {
    /// The list whose row this press names by place, if it names one. Shortcuts name a
    /// command of the fixed list, which never moves.
    pub fn list(&self) -> Option<List> {
        Some(match self {
            Press::LayoutDefault(_) | Press::LayoutRename(_) | Press::LayoutDelete(_) => {
                List::Layouts
            }
            Press::DefaultCustom(_)
            | Press::EditAgent(_)
            | Press::RemoveAgent(_)
            | Press::SaveAgent { .. }
            | Press::SetAgent { .. } => List::Agents,
            Press::AddFound(_) => List::Found,
            Press::InstallServer(_) | Press::CopyServer(_) => List::Servers,
            _ => return None,
        })
    }
}

impl Shown {
    /// A revision of `list` as this page holds it: the same rows in the same order give the
    /// same number at either end, whatever else changed, so a busy second window refuses no
    /// honest press. The app works it out of the lists a press acts on (`rows`), which can be
    /// newer than any page sent.
    pub fn revision(&self, list: List) -> u64 {
        match list {
            List::Layouts => rows(self.layouts.iter().map(String::as_str)),
            List::Agents => agents(
                &self.agents,
                self.values.custom_agents.iter().map(String::as_str),
            ),
            List::Found => rows(
                self.runners
                    .iter()
                    .flat_map(|(c, l)| [c.as_str(), l.as_str()]),
            ),
            List::Servers => servers(&self.found.servers),
        }
    }
}

/// The revision of a list by its rows' identities, in order (FNV-1a, which no build of either
/// end can change).
pub fn rows<'a>(identities: impl IntoIterator<Item = &'a str>) -> u64 {
    let mut hash = Fnv::default();
    for identity in identities {
        identity.bytes().for_each(|b| hash.byte(b));
        // An end, so ["ab", "c"] and ["a", "bc"] differ.
        hash.byte(0);
    }
    hash.0
}

/// Your agents' revision: the person's runners, and those of them installed, which Default
/// names by place.
pub fn agents<'a>(agents: &'a [CustomAgent], installed: impl IntoIterator<Item = &'a str>) -> u64 {
    let own = agents
        .iter()
        .flat_map(|a| [&*a.name, &*a.command, &*a.like]);
    rows(own.chain(["\u{1}"]).chain(installed))
}

/// Language servers' revision, by whether each of `SERVERS` is installed.
pub fn servers(installed: &[bool]) -> u64 {
    rows(installed.iter().map(|on| if *on { "1" } else { "0" }))
}

/// FNV-1a, 64 bits.
struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
}

impl Fnv {
    fn byte(&mut self, b: u8) {
        self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
}
