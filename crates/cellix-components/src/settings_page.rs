use std::sync::mpsc::Receiver;

use cellix_render::{Bounds, Font, Grid, Icon, Measure, Rect, Rgb, Style};

use crate::field::TextBox;
use crate::keys::{self, Shortcut};
use crate::servers::{Plan, SERVERS, Server};
pub use cellix_wire::settings::{EditorView, Found, Section};

mod shown;
use crate::settings::Scope;
use crate::settings::{COMPASS_SUMMARIES, DEFAULT_AGENTS};
use crate::support::{Client, Feature, Support};
use crate::theme::Theme;
use cellix_render::typeface::INTERFACE_SIZES;

/// Rows from one integration's card to the next.
const BLOCK_STEP: u16 = 4;
/// The rows the heading over the Your agents card takes: a row of air, its title, its note,
/// and two rows of air under it, as the Default agent's note has over the cards (the first
/// card's surface reaches 0.4 of a row above its own, which eats half of one). Its list of
/// switches followed the cards with nothing over it, so its first row read at a glance as
/// another copy of the Claude Code card.
const AGENTS_HEADING_ROWS: u16 = 5;

const SECTIONS: [(&str, Section); 4] = [
    ("Appearance", Section::Appearance),
    ("Editor", Section::Editor),
    ("Integrations", Section::Integrations),
    ("Keyboard", Section::Keyboard),
];
const THEMES: [(&str, &str, &str); 3] = [
    ("auto", "Follow terminal", "Matches your terminal"),
    ("dark", "Dark", "Always dark"),
    ("light", "Light", "Always light"),
];
/// The commands the Codex and Gemini CLI cards copy, where the agent isn't installed.
const CODEX_INSTALL: &str = "npm install -g @openai/codex";
const GEMINI_INSTALL: &str = "npm install -g @google/gemini-cli";

const KEYMAPS: [(&str, &str); 3] = [("simple", "Standard"), ("vim", "Vim"), ("neovim", "Neovim")];
/// When files save themselves, as `auto_save` names it and as the page shows it.
const AUTO_SAVES: [(&str, &str); 3] = [
    ("off", "Off"),
    ("after_delay", "After a pause"),
    ("on_focus_change", "On leaving"),
];
/// Which agent's command line answers Ask, Polish and Validate, and does Compass's work: its
/// summaries, catch-ups and answers. One name for it everywhere: Compass's words call it the
/// Default agent too. Remote docs are read and posted through Claude Code whatever it says.
const DEFAULT_AGENT: (&str, &str) = (
    "Default agent",
    "Answers Ask, Polish, Validate and Compass.",
);
/// How often a day the Default agent may update a tracked project's Compass summary by
/// itself, as runs end, reviews land and releases ship. Off by default: a summary costs a
/// model's turn, and the person sees the cap they pick.
const SUMMARIES: (&str, &str) = (
    "Compass summaries",
    "Updated as work lands, at most this often.",
);
/// The heading over the Your agents card: every agent Cellix can start, and what its switch
/// does.
const AGENTS_HEADING: (&str, &str) = (
    "Your agents",
    "Every agent Cellix can start. Turn one off and it's offered nowhere new.",
);
/// Wide enough for "Gemini" with a cell either side, four to a track.
const AGENT_WIDTH: u16 = 9;
/// A runner's segment in the Default agent row is as wide as its name and its air; the
/// built-ins' stay `AGENT_WIDTH`, so the row's title keeps its room.
fn custom_agent_width(name: &str) -> u16 {
    name.chars().count() as u16 + 2
}
/// The agents the Default agent row offers before the person's own: the built-in ones not
/// turned off.
fn default_agents_on(disabled: &[String]) -> Vec<(&'static str, &'static str)> {
    DEFAULT_AGENTS
        .iter()
        .copied()
        .filter(|(name, _)| !disabled.iter().any(|d| d == name))
        .collect()
}
fn default_agent_total(customs: &[String], disabled: &[String]) -> u16 {
    AGENT_WIDTH * default_agents_on(disabled).len() as u16
        + customs.iter().map(|n| custom_agent_width(n)).sum::<u16>()
}
/// Where the Default agent row, the Compass summaries row under it and the integration cards
/// start on Integrations, which scrolls whole where the window is short of room for every
/// card.
const AGENT_ROW: u16 = 3;
const SUMMARY_ROW: u16 = 6;
const BLOCKS_ROW: u16 = 10;
/// Where the Editor section's rows start, from the top of the page.
const FORMAT_ROW: u16 = 3;
const AUTO_SAVE_ROW: u16 = 6;
const READING_ROW: u16 = 9;
const CURSOR_ROW: u16 = 12;
/// The Keyboard section: the table's heading, and its first row.
const KEYS_HEAD_ROW: u16 = 6;
const KEYS_FIRST_ROW: u16 = 7;
/// Rows the filter's field takes over every page: its own, and one of air under it.
const FILTER_ROWS: u16 = 2;
/// Columns at the field's end that clear it.
const CLEAR_WIDTH: u16 = 3;
/// What the field says before anything is typed.
const FILTER_HINT: &str = "Search settings";
/// Where a language server's program starts on its row, from the page's left: on the Editor
/// page, and among what the filter found, where its page's name comes first.
const SERVER_DETAIL: (u16, u16) = (16, 24);
/// What each switch and choice is called and says, wherever it's drawn.
const THEME: (&str, &str) = ("Theme", "Follows the terminal, or stays dark or light.");
const SMOOTH: (&str, &str) = (
    "Smooth scrolling",
    "The wheel moves by pixels. Turn this off on a slow link.",
);
const MINIMAP: (&str, &str) = ("Minimap", "The file at a glance, when the window has room.");
const MOTION: (&str, &str) = (
    "Motion",
    "Spinners turn while something is under way. Off, each is a still dot.",
);
const NOTIFY: (&str, &str) = (
    "Notifications",
    "Get alerts when Cellix is in the background.",
);
const FORMAT: (&str, &str) = (
    "Format on save",
    "Formats code with its language server or formatter as it's saved.",
);
const AUTO_SAVE: (&str, &str) = ("Auto save", "Saves on its own.");
const READING: (&str, &str) = (
    "Reading width",
    "Pages keep their text to 88 columns, in the middle of a wider pane.",
);
/// VS Code's Cursor Blinking, on or off: its blink, half a second each way.
const CURSOR_BLINK: (&str, &str) = (
    "Cursor blinking",
    "The cursor blinks in files, pages, text boxes and terminals. Off, it stays still.",
);
const KEYMAP: (&str, &str) = (
    "Keymap",
    "Standard works as in VS Code. Vim keys apply in the file and in comment and message boxes.",
);
const ROW_HEIGHT: (&str, &str) = ("Row height", "How much air each row has.");
/// The row heights as `row_height` names them and as the page shows them.
const ROW_HEIGHTS: [(&str, &str); 3] = [
    ("airy", "Airy"),
    ("comfortable", "Comfortable"),
    ("terminal", "Terminal's"),
];
const INTERFACE_SIZE: (&str, &str) = (
    "Interface size",
    "Words, icons and code, larger or smaller than the terminal's.",
);
/// A size's choice is wide enough for "125%" with a column either side.
const SIZE_WIDTH: u16 = 6;
const SIDE_PANE: (&str, &str) = (
    "Side pane",
    "Agents, terminals and comments at the window's left or right.",
);
/// The sides as `side_pane` names them and as the page shows them, in the order they stand.
const SIDE_PANES: [(&str, &str); 2] = [("left", "Left"), ("right", "Right")];
/// Appearance's parts, in rows from the top of the page: the theme's cards under its
/// heading, Row height two rows under those, Interface size three under that, Side pane
/// three under that, and a switch every three rows after it.
const CARDS_ROW: u16 = 3;
const ROW_HEIGHT_ROW: u16 = CARDS_ROW + CARD_HEIGHT + 2;
const SIZE_ROW: u16 = ROW_HEIGHT_ROW + 3;
const FAMILY_ROW: u16 = SIZE_ROW + 3;
const POINTS_ROW: u16 = FAMILY_ROW + 3;
const SIDE_ROW: u16 = POINTS_ROW + 3;
const SWITCHES_ROW: u16 = SIDE_ROW + 3;
/// Smooth scrolling, motion, the minimap, the view's four and notifications.
const APPEARANCE_SWITCHES: u16 = 8;
/// The rows all of that takes, which a short window scrolls through.
const APPEARANCE_ROWS: u16 = SWITCHES_ROW + 3 * APPEARANCE_SWITCHES - 1;
/// The theme cards' names as a row of choices has room for them.
const THEME_SHORT: [(&str, &str); 3] = [("auto", "Auto"), ("dark", "Dark"), ("light", "Light")];
/// The Source column's width, and the reset button's at the end of a row.
const SOURCE_WIDTH: u16 = 9;
const RESET_WIDTH: u16 = 3;
/// Wide enough for "After a pause" with a cell either side.
const AUTO_SAVE_WIDTH: u16 = 14;
/// Wide enough for "1 a day" with a cell either side and a little air.
const SUMMARY_WIDTH: u16 = 9;
/// The list of sections, when there's room to keep it beside the page.
const NAV_WIDTH: u16 = 20;
/// Narrower than this, the sections run across the top instead.
const SIDE_NAV: u16 = 76;
const COMPACT_SAVING: u16 = ROW_HEIGHT_ROW - (CARDS_ROW + 3);
const SIZE_TRACK_MIN: u16 = 5 * INTERFACE_SIZES.len() as u16;
const COMPACT_WIDTH: u16 = SIZE_WIDTH * INTERFACE_SIZES.len() as u16 + 18;

// A compact page replaces the preview cards with one track under a heading.
fn compact(page: Rect) -> bool {
    page.w < COMPACT_WIDTH
}

const MAX_WIDTH: u16 = 100;
const CARD_WIDTH: u16 = 24;
const CARD_HEIGHT: u16 = 8;
const PREVIEW_ROWS: u16 = 6;
const SEGMENT_WIDTH: u16 = 11;
/// A row of choices' track is a button's height, and the chosen one stands inside its line,
/// this far in from its sides, its top and its foot, in columns and rows. Keep the fill
/// clear of the line even after the border is snapped to whole pixels.
const SEGMENT_HEIGHT: f32 = 0.88;
const SEGMENT_INSET: (f32, f32, f32) = (0.18, 0.09, 0.07);
/// How far inside its row the wash behind a pointed row starts and ends, in rows: 4 of a
/// row's 64 paint units, so its middle is the row's. At 0.055 it rounded to 4 over and 3
/// under, 0.4 px low, which a button standing inside the wash showed as 3 px of it over the
/// button and 4 under.
const ROW_WASH: f32 = 0.0625;
const BUTTON_WIDTH: u16 = 12;
const TOGGLE_WIDTH: f32 = 2.6;
/// A page's title, a row tall: as large as its two rows hold with the note under it clear.
const TITLE_SIZE: u8 = 145;
const NOTE_SIZE: u8 = 90;
/// The size of what heads a column or a category, as a section's heading is anywhere.
const HEADING_SIZE: u8 = 80;
const RADIUS: u8 = 30;
/// Where the servers' rows start, from the top of the page: a heading's row under the last
/// switch and the air under it.
const SERVERS_ROW: u16 = CURSOR_ROW + 4;
/// The thumb at a page's edge when there's more of it than is in view: the least it's tall,
/// in rows, and how wide it is, in columns, as a palette's is.
const THUMB: f32 = 1.2;
const THUMB_WIDE: f32 = 0.25;
const INSTALL_WIDTH: u16 = 9;
/// Where a server's Install would only fail: Copy Command, with a column either side.
const COPY_WIDTH: u16 = 14;
/// Columns from an integration's name to its state.
const STATUS_GAP: f32 = 1.1;

/// The sizes the code font comes in, in points, and what each picker of a font asks.
pub const FONT_SIZES: std::ops::RangeInclusive<u16> = 10..=32;
pub const FONT_SIZE_HINT: &str = "Font size in points";
pub const FONT_HINT: &str = "Choose a monospace font";
/// Pixels a language server's program keeps clear before the tag after it.
const NAME_AIR: f32 = 24.0;

/// What a server's row says of installing it while it's pointed at: what Install runs, or
/// all that it needs, which starts in small letters as its tag does at rest ("needs npm, or
/// Homebrew"): pointed at, it went to a capital (the release review of 0.12.0).
fn pointed_words(plan: &Plan) -> String {
    match plan {
        Plan::Needs { says, .. } => match says.strip_prefix("Needs ") {
            Some(rest) => format!("needs {rest}"),
            None => says.clone(),
        },
        Plan::Run { says, .. } => says.clone(),
    }
}

/// Anything on the page that takes a click.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Control {
    Scope(Scope),
    Section(Section),
    Theme(&'static str),
    RowHeight(&'static str),
    /// How large everything is drawn, as a percentage of the default size.
    InterfaceSize(u16),
    FontFamily,
    FontSize,
    DesktopSettings,
    /// Which side of the window the side pane stands at, as `side_pane` names it.
    SidePane(&'static str),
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
    Keymap(&'static str),
    FormatOnSave,
    AutoSave(&'static str),
    ReadingWidth,
    CursorBlink,
    /// Empties the filter.
    ClearFilter,
    /// A command's keys, by its place in `shortcuts`: a click records new ones.
    Shortcut(usize),
    /// Gives a command its own keys back.
    ResetShortcut(usize),
    ClaudeCode,
    Codex,
    Gemini,
    Kiro,
    Ghostty,
    /// A language server to install, as an index into `SERVERS`.
    InstallServer(usize),
    /// The command that would install a server this machine can't install by itself, to copy.
    CopyServer(usize),
    /// terminal-browser, which runs a browser in the side pane.
    InstallBrowser,
    /// A command to put on the clipboard.
    CopyInstall(&'static str),
    /// Which of Claude Code's MCP servers a remote doc is read and posted through.
    RemoteDocs,
    /// Which agent's command line answers Ask, Polish and Validate, by the `ask_agent`
    /// setting's word for it, `auto` for the side pane's.
    DefaultAgent(&'static str),
    /// How many Compass summaries a day the Default agent may write by itself, by the
    /// `compass_summaries` setting's word.
    CompassSummaries(&'static str),
    /// One of the person's own runners, by its place in `Values::custom_agents`.
    DefaultCustom(usize),
    /// Edit the runner at this place in the Your agents card.
    EditAgent(usize),
    /// Remove the runner at this place, after asking.
    RemoveAgent(usize),
    /// Add the found runner at this place, as the agent its name's prefix says.
    AddFound(usize),
    /// The form to add a runner of the person's own.
    AddAgent,
    /// Turn an agent on or off, by its command (a built-in) or its name (a runner).
    ToggleAgent(String),
}

/// The settings as they stand, passed in so the page holds no second copy.
pub struct Values<'a> {
    pub theme: &'a str,
    pub row_height: &'a str,
    /// Interface size, in per cent.
    pub interface_size: u16,
    pub font: cellix_render::CodeFont,
    /// Where the side pane stands, `right` or `left`.
    pub side_pane: &'a str,
    pub keymap: &'a str,
    pub smooth_scroll: bool,
    pub motion: bool,
    pub minimap: bool,
    pub view: EditorView,
    pub inlay_hints: bool,
    pub format_on_save: bool,
    pub reading_width: bool,
    pub cursor_blink: bool,
    pub auto_save: &'a str,
    pub notify: bool,
    pub default_agent: &'a str,
    /// The `compass_summaries` choice: `off`, `1`, `3` or `6`.
    pub compass_summaries: &'a str,
    /// The person's own runners that work (their `like` known and their command there), by
    /// name, in the order they were added: the Default agent row offers each after the
    /// built-ins.
    pub custom_agents: &'a [&'a str],
    /// The control whose picker is open over the page, lit as a dropdown is while it's open.
    pub picking: Option<Control>,
}

/// The view's switches on Appearance, between the minimap's and notifications'.
const VIEW_SWITCHES: [Control; 4] = [
    Control::WordWrap,
    Control::StickyScroll,
    Control::BracketPairs,
    Control::InlayHints,
];

/// One row of what the filter found, whichever page it's from.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Row {
    Theme,
    /// How tall a row is.
    Height,
    /// How large everything is drawn.
    Size,
    Font(Control),
    /// Which side the side pane stands at.
    Side,
    Layouts,
    Layout(usize),
    /// A switch, by what it does.
    Switch(Control),
    AutoSave,
    Keymap,
    DefaultAgent,
    /// How often a day Compass's summary may update itself.
    Summaries,
    /// A language server, by its place in `SERVERS`.
    Server(usize),
    /// An integration's card, by its place among them.
    Block(usize),
    Agents,
    Agent(usize),
    AddAgent,
    /// A command and its keys, by its place in `shortcuts`.
    Shortcut(usize),
}

/// A line of the Keyboard page's list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyLine {
    /// A category's name, over its commands.
    Heading(&'static str),
    /// A command, by its place in `shortcuts`.
    Command(usize),
    /// The empty row that parts two categories.
    Gap,
}

/// A category's heading over its commands: its name in small capitals and a rule after it
/// to the page's edge, as a group in the palette is headed. In cells the rule is a run of
/// dashes: capitals alone would be all there is to tell a heading from a name by.
fn draw_category(
    grid: &mut Grid,
    page: Rect,
    y: u16,
    category: &str,
    measure: &dyn Measure,
    theme: &Theme,
) {
    let head = Style {
        fg: theme.breadcrumb.fg,
        bold: true,
        ..theme.text
    };
    let name = category.to_uppercase();
    grid.label_at(
        page.x as f32,
        page.x,
        y,
        &name,
        head,
        page.right(),
        HEADING_SIZE,
    );
    let font = Font {
        size: HEADING_SIZE,
        bold: true,
        ..Font::default()
    };
    let from = page.x as f32 + measure.width(&name, font) + 1.0;
    let across = (f32::from(page.right()) - from).max(0.0);
    if measure.in_cells() {
        let rule = Style {
            fg: theme.border,
            ..theme.text
        };
        let dashes = "─".repeat(across as usize);
        grid.put_str(from as u16, y, &dashes, rule, page.right());
    } else {
        let rule = Bounds::cells(from, y as f32 + 0.5, across, 0.0);
        grid.hairline(rule, theme.border);
    }
}

impl Row {
    fn scope(&self) -> Scope {
        let key = match self {
            Self::Theme => "theme",
            Self::Height => "row_height",
            Self::Size => "interface_size",
            Self::Font(_) => "font_family",
            Self::Side => "side_pane",
            Self::Layouts
            | Self::Layout(_)
            | Self::Block(_)
            | Self::Agents
            | Self::Agent(_)
            | Self::AddAgent => return Scope::Machine,
            Self::Server(_) => "language_servers",
            Self::Keymap => "keymap",
            Self::Shortcut(_) => "keybindings",
            Self::DefaultAgent => "ask_agent",
            Self::Summaries => "compass_summaries",
            Self::AutoSave => "auto_save",
            Self::Switch(control) => match control {
                Control::SmoothScroll => "smooth_scroll",
                Control::Motion => "motion",
                Control::Minimap => "minimap",
                Control::BracketPairs => "bracket_pairs",
                Control::WordWrap => "word_wrap",
                Control::StickyScroll => "sticky_scroll",
                Control::InlayHints => "inlay_hints",
                Control::Notify => "notify",
                Control::FormatOnSave => "format_on_save",
                Control::ReadingWidth => "reading_width",
                Control::CursorBlink => "cursor_blink",
                _ => unreachable!("only switches have switch rows"),
            },
        };
        crate::settings::scope_of(key).expect("a settings row has an owner")
    }

    fn section(&self) -> Section {
        match self {
            Row::Theme
            | Row::Height
            | Row::Size
            | Row::Font(_)
            | Row::Side
            | Row::Layouts
            | Row::Layout(_) => Section::Appearance,
            Row::Switch(Control::FormatOnSave | Control::ReadingWidth | Control::CursorBlink) => {
                Section::Editor
            }
            Row::Switch(_) => Section::Appearance,
            Row::AutoSave | Row::Server(_) => Section::Editor,
            Row::Agents
            | Row::Agent(_)
            | Row::AddAgent
            | Row::Block(_)
            | Row::DefaultAgent
            | Row::Summaries => Section::Integrations,
            Row::Keymap | Row::Shortcut(_) => Section::Keyboard,
        }
    }

    /// Rows it takes, with the air under it.
    fn rows(&self) -> u16 {
        match self {
            Row::Layouts | Row::Layout(_) | Row::Server(_) | Row::Shortcut(_) => 1,
            Row::Block(_) | Row::Agent(_) | Row::Agents => BLOCK_STEP,
            _ => 3,
        }
    }
}

/// Every switch in Settings, in the order its pages have them, with its words.
const SWITCHES: [(Control, (&str, &str)); 11] = [
    (Control::SmoothScroll, SMOOTH),
    (Control::Motion, MOTION),
    (Control::Minimap, MINIMAP),
    (Control::WordWrap, WORD_WRAP),
    (Control::StickyScroll, STICKY_SCROLL),
    (Control::BracketPairs, BRACKET_PAIRS),
    (Control::InlayHints, INLAY_HINTS),
    (Control::Notify, NOTIFY),
    (Control::FormatOnSave, FORMAT),
    (Control::ReadingWidth, READING),
    (Control::CursorBlink, CURSOR_BLINK),
];
const WORD_WRAP: (&str, &str) = (
    "Word wrap",
    "Long lines of code wrap at the pane's width. Alt+Z changes one file.",
);
const STICKY_SCROLL: (&str, &str) = (
    "Sticky scroll",
    "The lines that open the scopes you've scrolled into stay at the top.",
);
const BRACKET_PAIRS: (&str, &str) = (
    "Bracket pair colours",
    "Brackets in code coloured by depth, with the caret's pair marked.",
);
const INLAY_HINTS: (&str, &str) = (
    "Inlay hints",
    "Types and parameter names inside the lines, from the language server.",
);

/// Whether a switch is on, as the settings stand.
fn switch_on(control: Control, values: &Values) -> bool {
    match control {
        Control::SmoothScroll => values.smooth_scroll,
        Control::Motion => values.motion,
        Control::Minimap => values.minimap,
        Control::WordWrap => values.view.word_wrap,
        Control::StickyScroll => values.view.sticky_scroll,
        Control::BracketPairs => values.view.bracket_pairs,
        Control::InlayHints => values.inlay_hints,
        Control::Notify => values.notify,
        Control::FormatOnSave => values.format_on_save,
        Control::ReadingWidth => values.reading_width,
        Control::CursorBlink => values.cursor_blink,
        _ => false,
    }
}

/// What a section is called.
fn section_name(section: Section) -> &'static str {
    SECTIONS.iter().find(|s| s.1 == section).map_or("", |s| s.0)
}

/// The button a missing server has, and its width: Install, or Copy Command where Install
/// could only fail. One that nothing here installs and no command helps has none.
pub(crate) fn server_control(found: &Found, index: usize) -> Option<(Control, u16)> {
    if found.servers.get(index).copied().unwrap_or(false) {
        return None;
    }
    Some(match found.plan(index) {
        Some(Plan::Needs { copy: Some(_), .. }) => (Control::CopyServer(index), COPY_WIDTH),
        Some(Plan::Needs { copy: None, .. }) => return None,
        _ => (Control::InstallServer(index), INSTALL_WIDTH),
    })
}

/// The columns the list keeps at its rows' right for what a press does, the same on every
/// row: as wide as the widest button any row has, so every row's tag ends at one edge. Each
/// tag ended at its own button, 85 px further right on an Install row than on a Copy
/// Command row, a zig-zag down the list (the release review of 0.12.0, 42-settings-needs).
pub(crate) fn action_column(found: &Found) -> u16 {
    (0..SERVERS.len())
        .filter_map(|index| server_control(found, index))
        .map(|(_, wide)| wide)
        .max()
        .unwrap_or(INSTALL_WIDTH)
}

/// One row of the Your agents card on Integrations.
pub struct AgentRow {
    pub name: String,
    /// The short state in its badge.
    pub badge: String,
    /// The line under the name: its command, or what it wraps.
    pub detail: String,
    pub tone: Tone,
    /// What its main button says and does.
    pub main: (String, Control),
    /// A second, quiet button beside it, where there's one.
    pub quiet: Option<(String, Control)>,
    /// An on/off switch, by the command or name it turns off; the row's rightmost control.
    pub toggle: Option<(String, bool)>,
}

/// One card on the Integrations page.
struct Block {
    name: &'static str,
    state: &'static str,
    /// How the state reads.
    tone: Tone,
    detail: &'static str,
    /// A button's label, whether it's the main one, and what it does.
    action: Option<(&'static str, bool, Control)>,
}

#[derive(Clone, Copy)]
pub enum Tone {
    Good,
    Quiet,
}

/// The Settings page, which stands where the file would.
pub struct SettingsPage {
    pub client: Client,
    pub desktop: bool,
    /// The person's own runners that work, by name: the Default agent row offers each after
    /// the built-ins, and the app keeps this in step with what it starts.
    pub custom_agents: Vec<String>,
    /// The person's own runners, for the Your agents card, as `agents` keeps them.
    pub agents: Vec<crate::settings::CustomAgent>,
    /// Runners found on the PATH that nothing has added, each with the agent it wraps.
    pub runners: Vec<(String, &'static str)>,
    /// The runners whose command isn't there, by name: the card says so.
    pub missing: Vec<String>,
    /// Agents turned off, by command (a built-in) or name (a runner): their switches.
    pub disabled: Vec<String>,
    pub section: Section,
    pub scope: Option<Scope>,
    /// The control the keyboard is on, as an index into `controls`.
    pub focus: Option<usize>,
    /// The control whose picker was opened last, which `Values::picking` names while it's open.
    pub picking: Option<Control>,
    pub found: Found,
    /// What the last action did.
    pub note: String,
    /// The revision of each list a press names by place, as last drawn (`paint_rows`): a press
    /// acts only on the row that was painted (#134).
    painted: std::cell::Cell<Option<[u64; 4]>>,
    /// The first language server in view.
    pub top: usize,
    /// An install under way, which says how it went.
    pub installing: Option<Receiver<String>>,
    /// What that install is of, whose button turns while it runs.
    pub installing_what: Option<Control>,
    pub cancel_browser: Option<std::sync::mpsc::Sender<()>>,
    /// A server whose install failed, and why, which its row says until it's tried again.
    pub failed: Option<(usize, String)>,
    /// Every command and its keys, as the Keyboard section lists them.
    pub shortcuts: Vec<Shortcut>,
    /// What's typed in the filter, which narrows the rows of every page to those that fit.
    pub layouts: Vec<String>,
    pub previews: Vec<Miniature>,
    pub layout_default: usize,
    pub filter: TextBox,
    /// The first of what it found that's in view.
    pub found_top: usize,
    /// The first command in view in the Keyboard section.
    pub keys_top: usize,
    /// A command whose new keys are being pressed, and those pressed so far.
    pub recording: Option<(usize, Option<String>)>,
    /// Counts the times the app opened the page at a place, so a state window goes there
    /// (1.37).
    pub opened: u64,
}

/// The part of Settings' filter that shows: where its words are painted, the cell they start
/// in, where they stop, each letter's width, and how many letters are out of sight before
/// the field's start and before the caret.
struct FilterShown {
    x: f32,
    cell: u16,
    end: u16,
    advances: std::rc::Rc<Vec<f32>>,
    hidden: usize,
    before: usize,
}

impl SettingsPage {
    /// Notes the lists as just drawn, with `custom` the names Default offered.
    pub fn paint_rows(&self, custom: &[&str]) {
        use cellix_wire::settings as wire;
        self.painted.set(Some([
            wire::rows(self.layouts.iter().map(String::as_str)),
            wire::agents(&self.agents, custom.iter().copied()),
            wire::rows(self.runners.iter().flat_map(|(c, l)| [c.as_str(), *l])),
            wire::servers(&self.found.servers),
        ]));
    }

    /// The revision of `list` as last drawn, if it has been.
    pub fn painted(&self, list: cellix_wire::settings::List) -> Option<u64> {
        use cellix_wire::settings::List;
        let at = match list {
            List::Layouts => 0,
            List::Agents => 1,
            List::Found => 2,
            List::Servers => 3,
        };
        self.painted.get().map(|painted| painted[at])
    }

    pub fn new(found: Found) -> Self {
        Self {
            painted: std::cell::Cell::new(None),
            desktop: false,
            client: Client::Pixel,
            custom_agents: Vec::new(),
            agents: Vec::new(),
            runners: Vec::new(),
            missing: Vec::new(),
            disabled: Vec::new(),
            section: Section::Appearance,
            scope: None,
            focus: None,
            picking: None,
            found,
            note: String::new(),
            top: 0,
            installing: None,
            installing_what: None,
            cancel_browser: None,
            failed: None,
            shortcuts: Vec::new(),
            layouts: vec![],
            previews: vec![],
            layout_default: 0,
            filter: TextBox::default(),
            found_top: 0,
            keys_top: 0,
            recording: None,
            opened: 0,
        }
    }

    /// The commands that fit the filter, by their place in `shortcuts`: by name, or by keys.
    pub fn shown_shortcuts(&self) -> Vec<usize> {
        let query = &self.filter;
        let fits = |(_, s): &(usize, &Shortcut)| {
            !matches!(
                self.client.command(s.command),
                Support::Unavailable(_) | Support::WorkspaceSwitcher
            ) && keys::matches(s, query)
        };
        self.shortcuts
            .iter()
            .enumerate()
            .filter(fits)
            .map(|(i, _)| i)
            .collect()
    }

    /// Both a scope and a search group matching rows across categories.
    pub fn filtering(&self) -> bool {
        self.scope.is_some() || !self.filter.trim().is_empty()
    }

    /// Every row of every page that fits the filter, in the pages' order: a switch or choice
    /// by its name or what it says, a language server by its language or program, an
    /// integration by its name and state, a command by its name or keys.
    fn found_rows(&self) -> Vec<Row> {
        let query = self.filter.trim().to_lowercase();
        let fits = |texts: &[&str]| texts.iter().any(|t| t.to_lowercase().contains(&query));
        let pair = |(name, says): (&str, &str)| fits(&[name, says]);
        let mut rows = Vec::new();
        if !self.desktop && (pair(THEME) || fits(&["dark", "light"])) {
            rows.push(Row::Theme);
        }
        if self.desktop {
            if pair(ROW_HEIGHT)
                || pair(INTERFACE_SIZE)
                || pair(THEME)
                || pair(SMOOTH)
                || pair(CURSOR_BLINK)
                || pair(MOTION)
                || fits(&[
                    "font",
                    "size",
                    "scale",
                    "dark",
                    "light",
                    "desktop",
                    "appearance",
                ])
            {
                rows.push(Row::Font(Control::DesktopSettings));
            }
        } else if self.disabled(Feature::TextSize).is_none() {
            if self.disabled(Feature::RowHeight).is_none()
                && (pair(ROW_HEIGHT) || ROW_HEIGHTS.iter().any(|r| fits(&[r.1])))
            {
                rows.push(Row::Height);
            }
            if self.disabled(Feature::TextSize).is_none()
                && (pair(INTERFACE_SIZE) || fits(&["zoom", "scale", "font", "larger", "smaller"]))
            {
                rows.push(Row::Size);
            }
            if fits(&[
                "font family",
                "monospace",
                "code",
                "terminal",
                "JetBrainsMono Nerd Font",
            ]) {
                rows.push(Row::Font(Control::FontFamily));
            }
            if fits(&["font size", "points", "code", "terminal"]) {
                rows.push(Row::Font(Control::FontSize));
            }
        }
        let sides = ["left", "right", "layout", "agents", "secondary side bar"];
        if pair(SIDE_PANE) || fits(&sides) {
            rows.push(Row::Side);
        }
        if fits(&["layouts", "new workspaces"]) || self.layouts.iter().any(|name| fits(&[name])) {
            rows.push(Row::Layouts);
            rows.extend((0..self.layouts.len()).map(Row::Layout));
        }
        let switches = |section: Section, rows: &mut Vec<Row>| {
            for (control, words) in SWITCHES {
                if self.desktop
                    && matches!(
                        control,
                        Control::Notify | Control::Motion | Control::SmoothScroll
                    )
                    || control == Control::SmoothScroll
                        && self.disabled(Feature::SmoothScroll).is_some()
                {
                    continue;
                }
                if Row::Switch(control.clone()).section() == section && pair(words) {
                    rows.push(Row::Switch(control.clone()));
                }
            }
        };
        switches(Section::Appearance, &mut rows);
        // The Editor page has Auto save between its two switches.
        if pair(FORMAT) {
            rows.push(Row::Switch(Control::FormatOnSave));
        }
        if pair(AUTO_SAVE) || AUTO_SAVES.iter().any(|a| fits(&[a.1])) {
            rows.push(Row::AutoSave);
        }
        if pair(READING) {
            rows.push(Row::Switch(Control::ReadingWidth));
        }
        if !self.desktop && pair(CURSOR_BLINK) {
            rows.push(Row::Switch(Control::CursorBlink));
        }
        for (index, server) in SERVERS.iter().enumerate() {
            if fits(server.languages) || fits(&[server.command[0]]) {
                rows.push(Row::Server(index));
            }
        }
        // Integrations has its Default agent over its cards.
        if pair(DEFAULT_AGENT) || DEFAULT_AGENTS.iter().any(|a| fits(&[a.1])) {
            rows.push(Row::DefaultAgent);
        }
        let summary_words = ["summary", "summaries", "status", "compass"];
        if pair(SUMMARIES) || fits(&summary_words) {
            rows.push(Row::Summaries);
        }
        for (index, block) in self.blocks().iter().enumerate() {
            if fits(&[block.name, block.state, block.detail]) {
                rows.push(Row::Block(index));
            }
        }
        if self.scope == Some(Scope::Machine) {
            let all = pair(AGENTS_HEADING);
            if all {
                rows.push(Row::Agents);
            }
            for (i, agent) in self.agent_rows().iter().enumerate() {
                if all || fits(&[&agent.name, &agent.detail]) {
                    rows.push(Row::Agent(i));
                }
            }
            if all || fits(&["Add Agent"]) {
                rows.push(Row::AddAgent);
            }
        }
        if pair(KEYMAP) || KEYMAPS.iter().any(|k| fits(&[k.1])) {
            rows.push(Row::Keymap);
        }
        rows.extend(self.shown_shortcuts().into_iter().map(Row::Shortcut));
        if let Some(scope) = self.scope {
            rows.retain(|row| row.scope() == scope);
        }
        rows
    }

    /// How many rows of each page the filter found.
    fn found_in(&self, section: Section) -> usize {
        let rows = self.found_rows();
        rows.iter().filter(|r| r.section() == section).count()
    }

    /// The first of what the filter found on a page, as a place to scroll to.
    pub fn first_found_in(&self, section: Section) -> Option<usize> {
        self.found_rows()
            .iter()
            .position(|r| r.section() == section)
    }

    /// What the filter found that's in view, each with its row. A run of one-row rows keeps
    /// a row of air from a taller one after it.
    fn found_layout(&self, page: Rect) -> Vec<(Row, u16)> {
        let mut placed = Vec::new();
        let mut y = page.y;
        let mut short = false;
        for row in self.found_rows().into_iter().skip(self.found_top) {
            let rows = row.rows();
            let after_layouts = matches!(placed.last(), Some((Row::Layout(_), _)))
                && !matches!(row, Row::Layout(_));
            if after_layouts {
                y += 2; // The layout caption, then space for the next separator.
            } else if short && rows > 1 {
                y += 1;
            }
            // Card panels extend below their second line of text.
            let needed = if matches!(row, Row::Agent(_) | Row::Block(_))
                || matches!(row, Row::Size) && page.w < SIZE_TRACK_MIN
            {
                3
            } else {
                rows.min(2)
            };
            if y + needed > page.bottom() {
                break;
            }
            placed.push((row.clone(), y));
            short = rows == 1;
            y += rows;
        }
        placed
    }

    /// The filter's field, over every page.
    fn filter_field(area: Rect) -> Rect {
        let page = Self::content(area);
        Rect::new(page.x, page.y - FILTER_ROWS, page.w, 1)
    }

    /// The Keyboard page's list, top to bottom: each category's heading, its commands by
    /// name, and an empty row before the next. A row holds a command's name alone, so the
    /// category is read once, over its commands, and a name has the column to itself.
    fn key_lines(&self) -> Vec<KeyLine> {
        let mut lines = Vec::new();
        let mut last = None;
        for index in self.shown_shortcuts() {
            let category = crate::commands::category(self.shortcuts[index].name);
            if last != Some(category) {
                if last.is_some() {
                    lines.push(KeyLine::Gap);
                }
                lines.push(KeyLine::Heading(category));
                last = Some(category);
            }
            lines.push(KeyLine::Command(index));
        }
        lines
    }

    /// The lines of the list in view, each with its row. Scrolled into a category, its
    /// heading stands on the list's first row in place of the command there, so the names
    /// under it are never read without it.
    fn key_lines_in_view(&self, page: Rect) -> Vec<(u16, KeyLine)> {
        let room = page.h.saturating_sub(KEYS_FIRST_ROW) as usize;
        let lines = self.key_lines();
        let mut shown: Vec<KeyLine> = lines.into_iter().skip(self.keys_top).take(room).collect();
        if let Some(KeyLine::Command(index)) = shown.first().copied() {
            let category = crate::commands::category(self.shortcuts[index].name);
            shown[0] = KeyLine::Heading(category);
        }
        let first = page.y + KEYS_FIRST_ROW;
        let rows = shown.into_iter().enumerate();
        rows.map(|(row, line)| (first + row as u16, line)).collect()
    }

    /// The shortcut rows in view: each one's row, and its place in `shortcuts`.
    fn shortcut_rows(&self, page: Rect) -> Vec<(u16, usize)> {
        let lines = self.key_lines_in_view(page).into_iter();
        lines
            .filter_map(|(y, line)| match line {
                KeyLine::Command(index) => Some((y, index)),
                _ => None,
            })
            .collect()
    }

    /// The table's columns: where the keys start, and where the source does. The names have
    /// half the page, up to what the longest of them needs in cells: a command's title is
    /// its category and its name, and two fifths of a page cut a third of them short on a
    /// terminal without pictures.
    fn key_columns(page: Rect) -> (u16, u16) {
        let source = page.right().saturating_sub(SOURCE_WIDTH + RESET_WIDTH);
        let keys = page.x + (page.w / 2).clamp(16, 40);
        // Preserve the last key in Ctrl+Alt+Shift+L at the compact
        // width. The title already elides where its column ends.
        (keys.min(source.saturating_sub(17).max(page.x + 12)), source)
    }

    /// A command as its row shows it: its name under its category's heading, or its whole
    /// title among what the filter found, where no heading stands over it. Whole, or ending
    /// in an ellipsis where the column is too narrow, never cut through a word with nothing
    /// to say so.
    fn shown_name(&self, index: usize, titled: bool, page: Rect, measure: &dyn Measure) -> String {
        let (keys_x, _) = Self::key_columns(page);
        let room = f32::from(keys_x.saturating_sub(1).saturating_sub(page.x));
        let title = self.shortcuts[index].name;
        let name = if titled {
            title
        } else {
            crate::commands::bare(title)
        };
        crate::measures::elide(name, room, measure)
    }

    /// The page and search results use the same tracks. If the title and
    /// choices cannot share a line, give the choices the next line's width.
    fn choices(&self, row: &Row, page: Rect, y: Option<u16>, spots: &mut Vec<(Rect, Control)>) {
        let controls = match row {
            Row::Theme => THEMES.map(|t| Control::Theme(t.0)).to_vec(),
            Row::Height => ROW_HEIGHTS.map(|t| Control::RowHeight(t.0)).to_vec(),
            Row::Font(control) => {
                let rect = font_field(page, y.unwrap_or_default(), control);
                spots.push((
                    Rect {
                        h: if y.is_some() { 1 } else { 0 },
                        ..rect
                    },
                    control.clone(),
                ));
                return;
            }
            Row::Size => INTERFACE_SIZES.map(Control::InterfaceSize).to_vec(),
            Row::Side => SIDE_PANES.map(|t| Control::SidePane(t.0)).to_vec(),
            Row::Keymap => KEYMAPS.map(|t| Control::Keymap(t.0)).to_vec(),
            Row::AutoSave => AUTO_SAVES.map(|t| Control::AutoSave(t.0)).to_vec(),
            Row::Summaries => COMPASS_SUMMARIES
                .map(|t| Control::CompassSummaries(t.0))
                .to_vec(),
            Row::DefaultAgent => default_agents_on(&self.disabled)
                .into_iter()
                .map(|t| Control::DefaultAgent(t.0))
                .chain((0..self.custom_agents.len()).map(Control::DefaultCustom))
                .collect(),
            _ => return,
        };
        let width = |c: &Control| match c {
            Control::InterfaceSize(_) => SIZE_WIDTH,
            Control::AutoSave(_) => AUTO_SAVE_WIDTH,
            Control::CompassSummaries(_) => SUMMARY_WIDTH,
            Control::DefaultAgent(_) => AGENT_WIDTH,
            Control::DefaultCustom(i) => custom_agent_width(&self.custom_agents[*i]),
            _ => SEGMENT_WIDTH,
        };
        let total: u16 = controls.iter().map(width).sum();
        let stacked = if matches!(row, Row::DefaultAgent) {
            total + 15 > page.w
        } else {
            compact(page)
        };
        let across = if matches!(row, Row::Size) && page.w < SIZE_TRACK_MIN {
            4
        } else {
            controls.len()
        };
        for (line, group) in controls.chunks(across.max(1)).enumerate() {
            let top = y.map_or(page.bottom(), |y| y + u16::from(stacked) + line as u16);
            let mut x = if stacked {
                page.x
            } else {
                page.right() - total
            };
            for (i, c) in group.iter().enumerate() {
                let end = if stacked {
                    page.x + page.w * (i + 1) as u16 / group.len() as u16
                } else {
                    x + width(c)
                };
                spots.push((
                    Rect::new(x, top, end - x, u16::from(top < page.bottom())),
                    c.clone(),
                ));
                x = end;
            }
        }
    }

    fn appearance_switches(&self) -> Vec<Control> {
        let mut all = vec![Control::SmoothScroll, Control::Motion, Control::Minimap];
        all.extend(VIEW_SWITCHES);
        all.push(Control::Notify);
        debug_assert_eq!(all.len(), APPEARANCE_SWITCHES as usize);
        if self.desktop {
            all.retain(|c| !matches!(c, Control::Notify | Control::Motion | Control::SmoothScroll));
        }
        all
    }

    /// Where a part of Appearance stands on screen, `y` rows down the page and `rows` tall,
    /// with the page scrolled as it is. Nowhere, if any of it is past either end: half a
    /// switch isn't drawn, and nothing is drawn over the bars under the page.
    fn layout_height(&self) -> u16 {
        if self.layouts.is_empty() {
            0
        } else {
            // Heading, caption and an empty row for the next section's divider.
            self.layouts.len() as u16 + 3
        }
    }
    // The actions take precedence over the row: clicking the miniature, name or radio
    // picks a default, with just one tab stop for all three.
    fn layout_spots(&self, page: Rect, y: Option<u16>, i: usize, spots: &mut Vec<(Rect, Control)>) {
        let row = Rect::new(
            page.x,
            y.unwrap_or(page.bottom()),
            page.w,
            u16::from(y.is_some()),
        );
        if i >= 3 {
            let [rename, delete] = Self::layout_actions(row);
            spots.push((rename, Control::LayoutRename(i)));
            spots.push((delete, Control::LayoutDelete(i)));
        }
        spots.push((row, Control::LayoutDefault(i)));
    }

    fn layout_actions(row: Rect) -> [Rect; 2] {
        let width = (row.w.saturating_sub(3) / 3).min(9);
        let right = row.right() - row.w.min(3);
        [2, 1].map(|n| Rect::new(right - n * width, row.y, width, row.h))
    }

    fn layout_heading(grid: &mut Grid, page: Rect, y: u16, theme: &Theme) {
        grid.label(
            page.x,
            y,
            "Layouts",
            Style {
                bold: true,
                ..theme.text
            },
            page.right(),
        );
        let hint = if page.w >= 34 {
            "New workspaces start in"
        } else {
            "Default"
        };
        if page.w >= 16 {
            grid.label_right(
                page.right(),
                y,
                hint,
                Style {
                    fg: theme.gutter.fg,
                    ..theme.text
                },
                NOTE_SIZE,
            );
        }
    }

    fn layout_line(
        &self,
        grid: &mut Grid,
        page: Rect,
        y: u16,
        i: usize,
        (hover, measure, theme): (Option<(u16, u16)>, &dyn Measure, &Theme),
    ) {
        let row = Rect::new(page.x, y, page.w, 1);
        let quiet = Style {
            fg: theme.gutter.fg,
            ..theme.text
        };
        let accent = Style {
            fg: theme.accent,
            ..theme.text
        };
        if hover.is_some_and(|(x, y)| row.contains(x, y)) {
            grid.panel(
                Bounds::inset(row, 0.0, ROW_WASH),
                18,
                Some(theme.page_hover),
                None,
            );
        }
        let mut stop = row.right().saturating_sub(3);
        if i >= 3 {
            let [rename, delete] = Self::layout_actions(row);
            stop = rename.x;
            for (r, label, fg) in [
                (rename, "Rename", theme.text.fg),
                (delete, "Delete", theme.error),
            ] {
                let x = r.x + u16::from(r.w > 6);
                let label = if r.w < 6 { &label[..1] } else { label };
                grid.label_at(
                    x as f32,
                    x,
                    y,
                    label,
                    Style { fg, ..theme.text },
                    r.right(),
                    NOTE_SIZE,
                );
            }
        }
        let mut x = row.x;
        if stop.saturating_sub(x) >= 10
            && let Some(mini) = self.previews.get(i)
        {
            mini.draw(grid, x as f32, y as f32, accent);
            x += 4;
        }
        let name = &self.layouts[i];
        let end = grid.label(x, y, name, theme.text, stop);
        let kind = if i < 3 { "built in" } else { "yours" };
        let tag = x as f32 + measure.width(name, Font::default()) + 1.0;
        if tag
            + measure.width(
                kind,
                Font {
                    size: NOTE_SIZE,
                    ..Font::default()
                },
            )
            <= stop as f32
        {
            grid.label_at(tag, end + 1, y, kind, quiet, stop, NOTE_SIZE);
        }

        if row.w >= 3 {
            let selected = self.layout_default == i;
            let radio = if selected { "◉" } else { "○" };
            let style = if selected { accent } else { quiet };
            grid.put_str(
                row.right() - 2,
                y,
                radio,
                Style {
                    painted: true,
                    ..style
                },
                row.right(),
            );
            let (cw, ch) = measure.cell_pixels().unwrap_or((1, 2));
            let ratio = ch as f32 / measure.row_air().max(1.0) / cw.max(1) as f32;
            let circle = |h: f32| {
                let w = (h * ratio).min(2.0);
                Bounds::cells(
                    row.right() as f32 - 1.5 - w / 2.,
                    y as f32 + (1. - h) / 2.,
                    w,
                    h,
                )
            };
            if selected {
                grid.panel(circle(0.56), 28, Some(theme.accent), None);
                grid.panel(circle(0.25), 13, Some(theme.text.bg), None);
            } else {
                grid.panel(circle(0.54), 27, None, Some(theme.field_line()));
            }
        }
        if i + 1 == self.layouts.len() && y + 1 < page.bottom() {
            grid.label_at(
                row.x as f32,
                row.x,
                y + 1,
                if measure.in_cells() {
                    "Kept in ~/.config/cellix/layouts.json"
                } else {
                    "Kept in ~/.config/cellix/layouts.json, for every project"
                },
                quiet,
                row.right(),
                NOTE_SIZE,
            );
        }
    }

    fn disabled(&self, feature: Feature) -> Option<&'static str> {
        match feature.support(self.client) {
            Support::Unavailable(note) => Some(note),
            _ => None,
        }
    }

    fn theme_card_rows(&self) -> u16 {
        if self.client == Client::Cell {
            CARD_HEIGHT - PREVIEW_ROWS
        } else {
            CARD_HEIGHT
        }
    }

    fn theme_saving(&self, page: Rect) -> u16 {
        if self.desktop {
            POINTS_ROW - CARDS_ROW
        } else if compact(page) {
            COMPACT_SAVING
        } else {
            CARD_HEIGHT - self.theme_card_rows()
        }
    }

    fn appearance_rows(&self, page: Rect) -> u16 {
        APPEARANCE_ROWS - self.theme_saving(page) + self.layout_height()
            - 3 * u16::from(self.client == Client::Cell)
            - 9 * u16::from(self.desktop)
    }

    fn appearance_part(&self, page: Rect, y: u16, rows: u16) -> (u16, u16) {
        let top = if y > CARDS_ROW {
            y.saturating_sub(self.theme_saving(page))
                - 3 * u16::from(y > POINTS_ROW && self.client == Client::Cell)
        } else {
            y
        };
        let height = if y == SIZE_ROW && page.w < SIZE_TRACK_MIN {
            3
        } else if y == CARDS_ROW && compact(page) {
            2
        } else {
            rows
        };
        (top, height)
    }

    fn appearance_row(&self, page: Rect, y: u16, rows: u16) -> Option<u16> {
        if self.desktop && (CARDS_ROW..POINTS_ROW).contains(&y) {
            return None;
        }
        self.scrolled_place(
            page,
            self.appearance_part(page, y, rows),
            self.appearance_rows(page),
        )
    }

    /// The same on Integrations, whose cards a short window scrolls through: with the Default
    /// agent's row over them, the last ones had no room and weren't drawn.
    fn integration_row(&self, page: Rect, y: u16, rows: u16) -> Option<u16> {
        self.scrolled_place(page, (y, rows), self.integration_rows())
    }

    /// The rows Integrations takes: its heading and Default agent, a card every `BLOCK_STEP`
    /// rows, the Your agents card's heading and rows, and the row under them that says what a
    /// press did.
    fn integration_rows(&self) -> u16 {
        BLOCKS_ROW
            + self.blocks().len() as u16 * BLOCK_STEP
            + AGENTS_HEADING_ROWS
            + self.agent_rows_len()
            + 1
    }

    /// Where the Your agents card's list starts, after the agents' cards and its heading.
    fn agents_card_row(&self) -> u16 {
        BLOCKS_ROW + self.blocks().len() as u16 * BLOCK_STEP + AGENTS_HEADING_ROWS
    }

    /// A menu led straight to Your agents. Keep its heading with the switches.
    pub(crate) fn show_agents(&mut self, area: Rect) {
        let start = self.agents_card_row().saturating_sub(AGENTS_HEADING_ROWS);
        let last = self
            .integration_rows()
            .saturating_sub(Self::content(area).h);
        self.top = usize::from(start.min(last));
    }

    /// How many rows the Your agents card takes: one per agent (built-ins and the person's
    /// runners alike, each with its switch), one per found runner, and a row for Add Agent.
    fn agent_rows_len(&self) -> u16 {
        (crate::agents::AGENTS.len() + self.agents.len() + self.runners.len() + 1) as u16
            * BLOCK_STEP
    }

    /// The card's rows: every agent Cellix knows, installed or not, with an on/off switch;
    /// the person's own runners with their switch and Edit and Remove; runners found on the
    /// PATH, each with Add; and Add Agent at the foot.
    fn agent_rows(&self) -> Vec<AgentRow> {
        let mut rows = Vec::new();
        let off = |name: &str| self.disabled.iter().any(|d| d == name);
        let found = &self.found;
        for (name, program) in crate::agents::AGENTS {
            let on_path = match program {
                "claude" => found.claude || found.claude_installed,
                "codex" => found.codex || found.codex_installed,
                "gemini" => found.gemini || found.gemini_installed,
                "opencode" => found.opencode,
                "copilot" => found.copilot,
                "cursor-agent" => found.cursor,
                "kiro-cli" => found.kiro || found.kiro_installed,
                _ => false,
            };
            let (tone, badge) = if on_path {
                (Tone::Good, "installed")
            } else {
                (Tone::Quiet, "not installed")
            };
            rows.push(AgentRow {
                name: name.to_string(),
                badge: badge.to_string(),
                detail: program.to_string(),
                tone,
                main: ("".to_string(), Control::ToggleAgent(program.to_string())),
                quiet: None,
                toggle: Some((program.to_string(), !off(program))),
            });
        }
        for (index, agent) in self.agents.iter().enumerate() {
            let known = crate::agents::likes().any(|(_, p)| p == agent.like);
            let there = !self.missing.contains(&agent.command);
            let (tone, badge) = if !known {
                (
                    Tone::Quiet,
                    format!("isn't an agent Cellix knows: {}", agent.like),
                )
            } else if !there {
                (Tone::Quiet, "command not on the PATH".to_string())
            } else {
                let like = crate::agents::display_name(&agent.like);
                (Tone::Good, format!("works like {like}"))
            };
            rows.push(AgentRow {
                name: agent.name.clone(),
                badge,
                detail: agent.command.clone(),
                tone,
                main: ("Edit".to_string(), Control::EditAgent(index)),
                quiet: Some(("Remove".to_string(), Control::RemoveAgent(index))),
                toggle: Some((agent.name.clone(), !off(&agent.name))),
            });
        }
        for (index, (command, like)) in self.runners.iter().enumerate() {
            let name = crate::agents::display_name(like);
            rows.push(AgentRow {
                name: command.clone(),
                badge: "found on the PATH".to_string(),
                detail: format!("wraps {name}"),
                tone: Tone::Quiet,
                main: (format!("Add as {name}"), Control::AddFound(index)),
                quiet: None,
                toggle: None,
            });
        }
        rows
    }

    /// Where a card on Integrations starts, down the page.
    fn block_row(index: usize) -> u16 {
        BLOCKS_ROW + index as u16 * BLOCK_STEP
    }

    /// Where a part `rows` tall, `y` rows down a page that scrolls whole and is `all` rows
    /// long, stands on screen with the page scrolled as it is; nowhere where any of it is out.
    fn scrolled_place(&self, page: Rect, (y, rows): (u16, u16), all: u16) -> Option<u16> {
        let top = (self.top as u16).min(all.saturating_sub(page.h));
        (y >= top && y + rows - top <= page.h).then(|| page.y + y - top)
    }

    pub fn scroll_by(&mut self, delta: isize, area: Rect) {
        if self.filtering() {
            let last = self.found_rows().len().saturating_sub(1) as isize;
            self.found_top = (self.found_top as isize + delta).clamp(0, last) as usize;
            return;
        }
        if self.section == Section::Keyboard {
            let last = self.key_lines().len().saturating_sub(1) as isize;
            self.keys_top = (self.keys_top as isize + delta).clamp(0, last) as usize;
            return;
        }
        let whole = match self.section {
            Section::Appearance => Some(self.appearance_rows(Self::content(area))),
            Section::Integrations => Some(self.integration_rows()),
            _ => None,
        };
        if let Some(all) = whole {
            let most = all.saturating_sub(Self::content(area).h) as isize;
            self.top = (self.top as isize + delta).clamp(0, most) as usize;
            return;
        }
        let last = SERVERS.len().saturating_sub(1) as isize;
        self.top = (self.top as isize + delta).clamp(0, last) as usize;
    }

    /// The cards to show, which depend on what's on this machine.
    fn blocks(&self) -> Vec<Block> {
        let found = &self.found;
        let mut blocks = vec![Self::claude_block(found)];
        let agent = |name, (missing, install), on_path, installed, control, detail| {
            let (state, tone, detail, action) = match (on_path, installed) {
                (_, true) => (
                    "Installed",
                    Tone::Good,
                    "Shows its work in Agents, and hands it your comments.",
                    Some(("Remove", false, control)),
                ),
                (true, false) => (
                    "Plugin not installed",
                    Tone::Quiet,
                    detail,
                    Some(("Install", true, control)),
                ),
                (false, false) => (
                    missing,
                    Tone::Quiet,
                    "Install it first, then come back here.",
                    Some(("Copy Command", false, Control::CopyInstall(install))),
                ),
            };
            Block {
                name,
                state,
                tone,
                detail,
                action,
            }
        };
        blocks.push(agent(
            "Codex",
            ("Codex not found", CODEX_INSTALL),
            found.codex,
            found.codex_installed,
            Control::Codex,
            "Shows its work in Agents, and hands it your comments.",
        ));
        blocks.push(agent(
            "Gemini CLI",
            ("Gemini CLI not found", GEMINI_INSTALL),
            found.gemini,
            found.gemini_installed,
            Control::Gemini,
            "Shows its work in Agents, and hands it your comments.",
        ));
        // Kiro CLI where it's installed, or where its hooks are still there to take away.
        if found.kiro || found.kiro_installed {
            blocks.push(Self::kiro_block(found));
        }
        let browser = Feature::BrowserInstall.support(self.client);
        blocks.push(if let Support::Unavailable(reason) = browser {
            Block {
                name: "Browser",
                state: "System browser",
                tone: Tone::Quiet,
                detail: reason,
                action: None,
            }
        } else if browser == Support::Native {
            Block {
                name: "Browser",
                state: "Built into Desktop",
                tone: Tone::Good,
                detail: "Pages and previews open in the side pane.",
                action: None,
            }
        } else if self.cancel_browser.is_some() {
            Block {
                name: "Browser",
                state: "Installing terminal-browser…",
                tone: Tone::Quiet,
                detail: "You can keep working while it installs.",
                action: Some(("Cancel", false, Control::InstallBrowser)),
            }
        } else if found.browser {
            Block {
                name: "Browser",
                state: "terminal-browser installed",
                tone: Tone::Good,
                detail: "Pages and previews open in the side pane.",
                action: None,
            }
        } else {
            Block {
                name: "Browser",
                state: "terminal-browser not found",
                tone: Tone::Quiet,
                detail: "Shows pages in the side pane of a pixel terminal.",
                action: Some(("Install", true, Control::InstallBrowser)),
            }
        });
        // Where Claude Code is here, the server a remote doc is read through, to pick.
        if found.claude {
            blocks.push(Block {
                name: "Remote docs",
                state: "Read through one of Claude Code's MCP servers",
                tone: Tone::Quiet,
                detail: "Review Remote Doc… reads a doc and posts your comments.",
                action: Some(("Pick Server", false, Control::RemoteDocs)),
            });
        }
        match found.ghostty_keeps_cmd_d {
            Some(true) => blocks.push(Block {
                name: "Ghostty keys",
                state: "Cmd+A and Cmd+D go to Ghostty",
                tone: Tone::Quiet,
                detail: "In Ghostty, use Ctrl+A and Ctrl+D instead.",
                action: Some(("Free Them", false, Control::Ghostty)),
            }),
            Some(false) => blocks.push(Block {
                name: "Ghostty keys",
                state: "Cmd+A and Cmd+D are free",
                tone: Tone::Good,
                detail: "Reload Ghostty's config if they don't select yet.",
                action: None,
            }),
            None => {}
        }
        blocks
    }

    /// Kiro CLI's card: its hooks say what it's doing, and its prompt hook can't hand it
    /// comments, which Ask Agent sends it.
    fn kiro_block(found: &Found) -> Block {
        let (state, tone, detail, action) = if found.kiro_installed {
            (
                "Installed",
                Tone::Good,
                "Shows its work in Agents. Ask Agent sends it your comments.",
                ("Remove", false),
            )
        } else {
            (
                "Hooks not installed",
                Tone::Quiet,
                "Shows its work in Agents. Needs Kiro CLI 3.0 or later.",
                ("Install", true),
            )
        };
        Block {
            name: "Kiro CLI",
            state,
            tone,
            detail,
            action: Some((action.0, action.1, Control::Kiro)),
        }
    }

    fn claude_block(found: &Found) -> Block {
        let (state, tone, detail, action) = match (found.claude, found.claude_installed) {
            (_, true) => (
                "Installed",
                Tone::Good,
                "Opens as a pane in every Claude session, with no flags.",
                ("Remove", false),
            ),
            (true, false) => (
                "Plugin not installed",
                Tone::Quiet,
                "Opens Cellix as a pane in every Claude session.",
                ("Install", true),
            ),
            (false, false) => (
                "Claude Code not found",
                Tone::Quiet,
                "You can install now, and it's ready when Claude Code is.",
                ("Install", true),
            ),
        };
        Block {
            name: "Claude Code",
            state,
            tone,
            detail,
            action: Some((action.0, action.1, Control::ClaudeCode)),
        }
    }

    /// Where the page's content goes, under the tabs and the filter's field.
    fn content(area: Rect) -> Rect {
        let side = if area.w >= SIDE_NAV { NAV_WIDTH + 2 } else { 0 };
        let top = area.y
            + u16::from(side == 0)
            + FILTER_ROWS
            + if side > 0 {
                2
            } else if area.w < 32 {
                7
            } else if area.w < 54 {
                5
            } else {
                4
            };
        let left = area.x + side + 2;
        let width = area.right().saturating_sub(left + 2).min(MAX_WIDTH);
        Rect::new(left, top, width, area.bottom().saturating_sub(top))
    }

    /// Every control and where it is. Drawing and clicking share this, so a click always
    /// lands on what's shown.
    pub fn controls(&self, area: Rect) -> Vec<(Rect, Control)> {
        let mut spots = Vec::new();
        for (i, (name, section)) in SECTIONS.iter().enumerate() {
            let rect = if area.w >= SIDE_NAV {
                Rect::new(area.x + 2, area.y + 2 + i as u16, NAV_WIDTH, 1)
            } else if area.w < 54 {
                let cols = if area.w < 32 { 1 } else { 2 };
                let width = area.w.saturating_sub(4) / cols;
                Rect::new(
                    area.x + 2 + i as u16 % cols * width,
                    area.y + 2 + i as u16 / cols,
                    width,
                    1,
                )
            } else {
                let before: usize = SECTIONS[..i].iter().map(|s| s.0.len() + 3).sum();
                let width = name.len() as u16 + 2;
                Rect::new(area.x + 2 + before as u16, area.y + 2, width, 1)
            };
            spots.push((rect, Control::Section(*section)));
        }
        let page = Self::content(area);
        // Keep category and content focus order stable. In narrow panes the scopes
        // take a second strip of tabs just above the search field.
        let scopes = [Scope::Window, Scope::Workspace, Scope::Machine]
            .into_iter()
            .enumerate()
            .map(|(i, scope)| {
                let rect = if area.w >= SIDE_NAV {
                    Rect::new(area.x + 2, area.y + 7 + i as u16, NAV_WIDTH, 1)
                } else {
                    let width = area.w.saturating_sub(4) / 3;
                    Rect::new(
                        page.x + width * i as u16,
                        page.y - FILTER_ROWS - 2,
                        width,
                        1,
                    )
                };
                (rect, Control::Scope(scope))
            })
            .filter(|(r, _)| r.y < area.bottom());
        spots.extend(scopes);
        if self.filtering() {
            let field = Self::filter_field(area);
            let clear = Rect::new(
                field.right().saturating_sub(CLEAR_WIDTH),
                field.y,
                CLEAR_WIDTH,
                1,
            );
            spots.push((clear, Control::ClearFilter));
            self.found_controls(page, &mut spots);
            return spots;
        }
        match self.section {
            Section::Appearance => {
                // Everything has its turn under Tab, in view or not. What isn't in view has a
                // place with no height at the page's end, which nothing is drawn in and no
                // click lands on.
                let place = |y: Option<u16>, x: u16, (w, h): (u16, u16)| match y {
                    Some(y) => Rect::new(x, y, w, h),
                    None => Rect::new(x, page.bottom(), w, 0),
                };
                if !self.desktop {
                    if compact(page) {
                        self.choices(
                            &Row::Theme,
                            page,
                            self.appearance_row(page, CARDS_ROW, 2),
                            &mut spots,
                        );
                    } else {
                        let card = CARD_WIDTH.min(page.w.saturating_sub(4) / 3);
                        let height = self.theme_card_rows();
                        let y = self.appearance_row(page, CARDS_ROW, height);
                        for (i, (name, _, _)) in THEMES.iter().enumerate() {
                            let x = page.x + i as u16 * (card + 2);
                            spots.push((place(y, x, (card, height)), Control::Theme(name)));
                        }
                    }
                }
                for (row, top) in [
                    (Row::Height, ROW_HEIGHT_ROW),
                    (Row::Size, SIZE_ROW),
                    (Row::Font(Control::FontFamily), FAMILY_ROW),
                    (
                        Row::Font(if self.desktop {
                            Control::DesktopSettings
                        } else {
                            Control::FontSize
                        }),
                        POINTS_ROW,
                    ),
                    (Row::Side, SIDE_ROW),
                ] {
                    if (!self.desktop || top >= POINTS_ROW)
                        && (!matches!(top, SIZE_ROW | FAMILY_ROW | POINTS_ROW)
                            || self.disabled(Feature::TextSize).is_none())
                        && (top != ROW_HEIGHT_ROW || self.disabled(Feature::RowHeight).is_none())
                    {
                        self.choices(&row, page, self.appearance_row(page, top, 2), &mut spots);
                    }
                }
                for i in 0..self.layouts.len() {
                    self.layout_spots(
                        page,
                        self.appearance_row(page, SWITCHES_ROW + 1 + i as u16, 1),
                        i,
                        &mut spots,
                    );
                }
                for (i, control) in self.appearance_switches().into_iter().enumerate() {
                    if self.desktop
                        && matches!(
                            control,
                            Control::Notify | Control::Motion | Control::SmoothScroll
                        )
                        || control == Control::SmoothScroll
                            && self.disabled(Feature::SmoothScroll).is_some()
                    {
                        continue;
                    }
                    let y = self.appearance_row(
                        page,
                        SWITCHES_ROW + self.layout_height() + 3 * i as u16,
                        2,
                    );
                    spots.push((place(y, page.x, (page.w, 2)), control));
                }
            }
            Section::Editor => {
                let format = Rect::new(page.x, page.y + FORMAT_ROW, page.w, 2);
                spots.push((format, Control::FormatOnSave));
                self.choices(
                    &Row::AutoSave,
                    page,
                    Some(page.y + AUTO_SAVE_ROW),
                    &mut spots,
                );
                let reading = Rect::new(page.x, page.y + READING_ROW, page.w, 2);
                spots.push((reading, Control::ReadingWidth));
                if !self.desktop {
                    let cursor = Rect::new(page.x, page.y + CURSOR_ROW, page.w, 2);
                    spots.push((cursor, Control::CursorBlink));
                }
                for (row, index) in self.server_rows(page).into_iter().enumerate() {
                    if let Some((control, width)) = server_control(&self.found, index) {
                        let x = page.right().saturating_sub(width);
                        let y = page.y + self.servers_row() + row as u16;
                        spots.push((Rect::new(x, y, width, 1), control));
                    }
                }
            }
            Section::Integrations => {
                // As on Appearance: what's out of view has a place with no height at the
                // page's end, which nothing is drawn in and no click lands on.
                let place = |y: Option<u16>, x: u16, (w, h): (u16, u16)| match y {
                    Some(y) => Rect::new(x, y, w, h),
                    None => Rect::new(x, page.bottom(), w, 0),
                };
                let y = self.integration_row(page, AGENT_ROW, 2);
                self.choices(&Row::DefaultAgent, page, y, &mut spots);
                let y = self.integration_row(page, SUMMARY_ROW, 2);
                self.choices(&Row::Summaries, page, y, &mut spots);
                let x = page.right().saturating_sub(BUTTON_WIDTH + 2);
                for (index, block) in self.blocks().iter().enumerate() {
                    if let Some((_, _, control)) = &block.action {
                        let y = self.integration_row(page, Self::block_row(index), 3);
                        spots.push((place(y, x, (BUTTON_WIDTH, 2)), control.clone()));
                    }
                }
                let card = self.agents_card_row();
                for (index, row) in self.agent_rows().iter().enumerate() {
                    let y = self.integration_row(page, card + index as u16 * BLOCK_STEP, 3);
                    let start = spots.len();
                    Self::agent_controls(page, y.unwrap_or(page.bottom()), row, &mut spots);
                    if y.is_none() {
                        for (rect, _) in &mut spots[start..] {
                            rect.h = 0;
                        }
                    }
                }
                let y = self.integration_row(page, card + self.agent_rows_len() - BLOCK_STEP, 1);
                let wide = BUTTON_WIDTH.max("Add Agent".chars().count() as u16 + 2);
                let x = page.right().saturating_sub(wide + 2);
                spots.push((place(y, x, (wide, 1)), Control::AddAgent));
            }
            Section::Keyboard => {
                self.choices(&Row::Keymap, page, Some(page.y + 3), &mut spots);
                let (keys_x, source_x) = Self::key_columns(page);
                for (y, index) in self.shortcut_rows(page) {
                    let width = source_x.saturating_sub(keys_x + 1);
                    spots.push((Rect::new(keys_x, y, width, 1), Control::Shortcut(index)));
                    if self.shortcuts[index].user {
                        let x = page.right().saturating_sub(RESET_WIDTH);
                        let rect = Rect::new(x, y, RESET_WIDTH, 1);
                        spots.push((rect, Control::ResetShortcut(index)));
                    }
                }
            }
        }
        spots
    }

    /// The controls of what the filter found, each on the row it's laid out at.
    fn found_controls(&self, page: Rect, spots: &mut Vec<(Rect, Control)>) {
        let blocks = self.blocks();
        let agents = self.agent_rows();
        for (row, y) in self.found_layout(page) {
            match row {
                Row::Theme
                | Row::Height
                | Row::Size
                | Row::Font(_)
                | Row::Side
                | Row::AutoSave
                | Row::Keymap
                | Row::DefaultAgent
                | Row::Summaries => self.choices(&row, page, Some(y), spots),
                Row::Agents => {}
                Row::Agent(i) => Self::agent_controls(page, y, &agents[i], spots),
                Row::AddAgent => spots.push((
                    Rect::new(
                        page.right().saturating_sub(BUTTON_WIDTH + 2),
                        y,
                        BUTTON_WIDTH,
                        1,
                    ),
                    Control::AddAgent,
                )),
                Row::Layouts => {}
                Row::Layout(i) => self.layout_spots(page, Some(y), i, spots),
                Row::Switch(control) => spots.push((Rect::new(page.x, y, page.w, 2), control)),
                Row::Server(index) => {
                    if let Some((control, width)) = server_control(&self.found, index) {
                        let x = page.right().saturating_sub(width);
                        spots.push((Rect::new(x, y, width, 1), control));
                    }
                }
                Row::Block(index) => {
                    if let Some((_, _, control)) = &blocks[index].action {
                        let x = page.right().saturating_sub(BUTTON_WIDTH + 2);
                        spots.push((Rect::new(x, y, BUTTON_WIDTH, 2), control.clone()));
                    }
                }
                Row::Shortcut(index) => {
                    let (keys_x, source_x) = Self::key_columns(page);
                    let width = source_x.saturating_sub(keys_x + 1);
                    spots.push((Rect::new(keys_x, y, width, 1), Control::Shortcut(index)));
                    if self.shortcuts[index].user {
                        let x = page.right().saturating_sub(RESET_WIDTH);
                        let rect = Rect::new(x, y, RESET_WIDTH, 1);
                        spots.push((rect, Control::ResetShortcut(index)));
                    }
                }
            }
        }
    }

    /// What of a page is out of view, for the thumb at its edge: how many rows it has, how
    /// many are in view, how far down it's scrolled, and the row its scrolling part starts
    /// on. Appearance scrolls whole, and Editor's list of servers under what's over it.
    pub fn scrolled(&self, area: Rect) -> Option<(u16, u16, u16, u16)> {
        let page = Self::content(area);
        let (all, shown, from) = match self.section {
            _ if self.filtering() => return None,
            Section::Appearance => (self.appearance_rows(page), page.h, page.y),
            Section::Integrations => (self.integration_rows(), page.h, page.y),
            Section::Editor => {
                let room = page.h.saturating_sub(self.servers_row());
                (SERVERS.len() as u16, room, page.y + self.servers_row())
            }
            _ => return None,
        };
        (shown > 0 && all > shown).then(|| (all, shown, (self.top as u16).min(all - shown), from))
    }

    /// A thumb in the margin after the page when there's more of it than is in view: as
    /// much of what's in view as that is of the whole, and as far down. Without it nothing
    /// said a page went on, and on taller rows more pages do.
    fn draw_thumb(&self, grid: &mut Grid, area: Rect, theme: &Theme) {
        let Some((all, shown, top, from)) = self.scrolled(area) else {
            return;
        };
        let (all, shown, top) = (f32::from(all), f32::from(shown), f32::from(top));
        let tall = (shown * shown / all).max(THUMB);
        let down = (shown - tall) * top / (all - shown);
        let y = f32::from(from) + down;
        let x = Self::content(area).right() + 1;
        // In cells, half blocks down that column.
        let style = Style {
            fg: theme.scrollbar,
            painted: true,
            ..theme.text
        };
        let cells = y.round() as u16..(y + tall).round().max(y.round() + 1.0) as u16;
        for row in cells {
            grid.put_str(x, row, "▐", style, x + 1);
        }
        let left = f32::from(x) + 0.5 - THUMB_WIDE / 2.0;
        let thumb = Bounds::cells(left, y + 0.1, THUMB_WIDE, tall - 0.2);
        grid.panel(thumb, 12, Some(theme.scrollbar), None);
    }

    fn servers_row(&self) -> u16 {
        if self.desktop {
            SERVERS_ROW - 3
        } else {
            SERVERS_ROW
        }
    }

    /// The servers that fit on the page, by their place in `SERVERS`.
    fn server_rows(&self, page: Rect) -> Vec<usize> {
        let room = page.h.saturating_sub(self.servers_row()) as usize;
        let here = |index: &usize| self.found.servers.get(*index).copied().unwrap_or(false);
        // What you already have comes first.
        let mut order: Vec<usize> = (0..SERVERS.len()).collect();
        order.sort_by_key(|index| !here(index));
        order.into_iter().skip(self.top).take(room).collect()
    }

    pub fn control_at(&self, area: Rect, x: u16, y: u16) -> Option<Control> {
        let spots = self.controls(area);
        spots
            .iter()
            .find(|(r, _)| r.contains(x, y))
            .map(|(_, c)| c.clone())
    }

    pub fn step(&mut self, area: Rect, delta: isize) {
        let count = self.controls(area).len() as isize;
        let at = self.focus.map_or(-1, |f| f as isize);
        self.focus = Some((at + delta).rem_euclid(count.max(1)) as usize);
        self.reveal_focus(area);
    }

    /// Scrolls Appearance until the control the keyboard is on is in view.
    fn reveal_focus(&mut self, area: Rect) {
        if self.filtering() {
            return;
        }
        let page = Self::content(area);
        let focused = self.focused(area);
        let (place, all) = match self.section {
            Section::Appearance => (
                focused
                    .and_then(|c| self.appearance_place(c))
                    .map(|(y, h)| self.appearance_part(page, y, h)),
                self.appearance_rows(page),
            ),
            Section::Integrations => (
                focused.and_then(|c| self.integration_place(c)),
                self.integration_rows(),
            ),
            _ => return,
        };
        let Some((y, rows)) = place else {
            return;
        };
        let most = all.saturating_sub(page.h);
        let top = (self.top as u16).min(most);
        let top = if y <= CARDS_ROW {
            // The cards come with the heading over them.
            0
        } else if y < top {
            y
        } else if y + rows > top + page.h {
            y + rows - page.h
        } else {
            top
        };
        self.top = top.min(most) as usize;
    }

    /// How far down Integrations a control is, and how many rows it takes.
    fn integration_place(&self, control: Control) -> Option<(u16, u16)> {
        if let Control::CompassSummaries(_) = control {
            return Some((SUMMARY_ROW, 2));
        }
        if let Control::DefaultAgent(_) = control {
            return Some((AGENT_ROW, 2));
        }
        let index = self
            .blocks()
            .iter()
            .position(|b| b.action.as_ref().is_some_and(|(_, _, c)| *c == control))?;
        Some((Self::block_row(index), 3))
    }

    /// Where Interface size's words end, a column short of its choices.
    fn size_room(page: Rect) -> u16 {
        page.right()
            .saturating_sub(SIZE_WIDTH * INTERFACE_SIZES.len() as u16 + 1)
    }

    /// Where Side pane's two choices start, at the page's right as Row height's are.
    fn side_start(page: Rect) -> u16 {
        page.right()
            .saturating_sub(SEGMENT_WIDTH * SIDE_PANES.len() as u16)
    }

    /// How far down Appearance a control is, and how many rows it takes.
    fn appearance_place(&self, control: Control) -> Option<(u16, u16)> {
        match control {
            Control::Theme(_) => Some((CARDS_ROW, self.theme_card_rows())),
            Control::RowHeight(_) => Some((ROW_HEIGHT_ROW, 2)),
            Control::InterfaceSize(_) => Some((SIZE_ROW, 2)),
            Control::FontFamily => Some((FAMILY_ROW, 2)),
            Control::FontSize | Control::DesktopSettings => Some((POINTS_ROW, 2)),
            Control::LayoutDefault(i) | Control::LayoutRename(i) | Control::LayoutDelete(i) => {
                Some((SWITCHES_ROW + 1 + i as u16, 1))
            }
            Control::SidePane(_) => Some((SIDE_ROW, 2)),
            other => {
                let switches = self.appearance_switches();
                let at = switches.iter().position(|switch| *switch == other)?;
                Some((SWITCHES_ROW + self.layout_height() + 3 * at as u16, 2))
            }
        }
    }

    pub fn focused(&self, area: Rect) -> Option<Control> {
        Some(self.controls(area).get(self.focus?)?.1.clone())
    }

    pub fn draw(
        &self,
        grid: &mut Grid,
        area: Rect,
        values: &Values,
        (hover, measure): (Option<(u16, u16)>, &dyn Measure),
        theme: &Theme,
    ) {
        grid.fill(area, theme.text);
        let spots = self.controls(area);
        let hovered = |control: Control| {
            let spot = spots.iter().find(|(_, c)| *c == control);
            spot.is_some_and(|(r, _)| hover.is_some_and(|h| r.contains(h.0, h.1)))
        };
        for (rect, control) in &spots {
            if matches!(control, Control::Section(_) | Control::Scope(_)) {
                let state = (hovered(control.clone()), measure.in_cells());
                self.draw_section_tab(grid, *rect, control, state, theme);
            }
        }
        let page = Self::content(area);
        self.draw_filter(grid, area, (hover, measure), theme);
        if self.filtering() {
            let state = (&spots[..], values, hover, measure);
            self.draw_found(grid, page, state, theme);
            self.draw_focus(grid, &spots, values, theme);
            return;
        }
        self.draw_thumb(grid, area, theme);
        match self.section {
            Section::Appearance => {
                if let Some(y) = self.appearance_row(page, 0, 2) {
                    let at = Rect::new(page.x, y, page.w, 2);
                    let note = "Changes apply as you click.";
                    heading(grid, at, "Appearance", note, theme);
                }
                if !self.desktop && compact(page) {
                    if let Some(y) = self.appearance_row(page, CARDS_ROW, 2) {
                        draw_choice(
                            grid,
                            page,
                            (y, page.right(), page.right()),
                            THEME,
                            (measure, theme),
                        );
                    }
                    let choices: Vec<_> = spots
                        .iter()
                        .filter(|(r, _)| r.h > 0)
                        .filter_map(|(r, c)| {
                            let Control::Theme(name) = c else { return None };
                            Some((
                                *r,
                                THEME_SHORT.iter().find(|t| t.0 == *name)?.1,
                                values.theme == *name,
                            ))
                        })
                        .collect();
                    draw_segments(
                        grid,
                        &choices,
                        (hover, theme.text.bg, measure.in_cells()),
                        theme,
                    );
                }
                if let Some(y) = self.appearance_row(page, ROW_HEIGHT_ROW, 2) {
                    if let Some(note) = self.disabled(Feature::RowHeight) {
                        draw_text_over(
                            grid,
                            page,
                            (y, page.right(), page.right()),
                            (ROW_HEIGHT.0, note),
                            (measure, theme),
                        );
                    } else {
                        let room = page.right().saturating_sub(SEGMENT_WIDTH * 3 + 1);
                        draw_choice(grid, page, (y, room, room), ROW_HEIGHT, (measure, theme));
                    }
                }
                if let Some(y) = self.appearance_row(page, SIZE_ROW, 2) {
                    if let Some(note) = self.disabled(Feature::TextSize) {
                        draw_text_over(
                            grid,
                            page,
                            (y, page.right(), page.right()),
                            (INTERFACE_SIZE.0, note),
                            (measure, theme),
                        );
                    } else {
                        let rooms = (y, Self::size_room(page), page.right());
                        draw_choice(grid, page, rooms, INTERFACE_SIZE, (measure, theme));
                    }
                }
                if self.disabled(Feature::TextSize).is_some()
                    && let Some(y) = self.appearance_row(page, FAMILY_ROW, 2)
                {
                    draw_text_over(
                        grid,
                        page,
                        (y, page.right(), page.right()),
                        ("Font", "Your terminal sets the font and its size."),
                        (measure, theme),
                    );
                }
                if let Some(y) = self.appearance_row(page, SIDE_ROW, 2) {
                    let room = Self::side_start(page).saturating_sub(1);
                    let rooms = (y, room, page.right());
                    draw_choice(grid, page, rooms, SIDE_PANE, (measure, theme));
                }
                if !self.layouts.is_empty()
                    && let Some(y) = self.appearance_row(page, SWITCHES_ROW, 1)
                {
                    Self::layout_heading(grid, page, y, theme);
                }
                for i in 0..self.layouts.len() {
                    if let Some(y) = self.appearance_row(page, SWITCHES_ROW + 1 + i as u16, 1) {
                        self.layout_line(grid, page, y, i, (hover, measure, theme));
                    }
                }
                if let Some(note) = self.disabled(Feature::SmoothScroll)
                    && let Some(y) =
                        self.appearance_row(page, SWITCHES_ROW + self.layout_height(), 2)
                {
                    draw_text_over(
                        grid,
                        page,
                        (y, page.right(), page.right()),
                        (SMOOTH.0, note),
                        (measure, theme),
                    );
                }
                // What's drawn is what has a place in view: a part the window has no room
                // for has none, and comes into view as the page scrolls.
                for (rect, control) in spots.iter().filter(|(rect, _)| rect.h > 0) {
                    match control {
                        Control::Theme(name) => {
                            if compact(page) {
                                continue;
                            }
                            let on = values.theme == *name;
                            draw_card(grid, *rect, name, (on, hovered(control.clone())), theme);
                        }
                        Control::FontFamily | Control::FontSize | Control::DesktopSettings => {
                            draw_font_setting(
                                grid,
                                page,
                                rect.y,
                                control,
                                values,
                                (hover, measure),
                                theme,
                            )
                        }
                        // Drawn together, as one track each, after this.
                        Control::RowHeight(_)
                        | Control::InterfaceSize(_)
                        | Control::SidePane(_) => {}
                        _ => {
                            let words = SWITCHES.iter().find(|(switch, _)| switch == control);
                            if let Some((_, words)) = words {
                                let on = switch_on(control.clone(), values);
                                draw_toggle(grid, page, rect.y, *words, on, (theme, measure));
                            }
                        }
                    }
                }
                let heights: Vec<(Rect, &str, bool)> = spots
                    .iter()
                    .filter(|(rect, _)| rect.h > 0)
                    .filter_map(|(rect, control)| match control {
                        Control::RowHeight(name) => {
                            let label = ROW_HEIGHTS.iter().find(|r| r.0 == *name)?.1;
                            Some((*rect, label, values.row_height == *name))
                        }
                        _ => None,
                    })
                    .collect();
                draw_segments(
                    grid,
                    &heights,
                    (hover, theme.text.bg, measure.in_cells()),
                    theme,
                );
                let words: Vec<String> = INTERFACE_SIZES.iter().map(|s| format!("{s}%")).collect();
                let sizes: Vec<(Rect, &str, bool)> = spots
                    .iter()
                    .filter(|(rect, _)| rect.h > 0)
                    .filter_map(|(rect, control)| match control {
                        Control::InterfaceSize(size) => {
                            let at = INTERFACE_SIZES.iter().position(|s| s == size)?;
                            Some((*rect, words[at].as_str(), values.interface_size == *size))
                        }
                        _ => None,
                    })
                    .collect();
                draw_segments(
                    grid,
                    &sizes,
                    (hover, theme.text.bg, measure.in_cells()),
                    theme,
                );
                let sides: Vec<(Rect, &str, bool)> = spots
                    .iter()
                    .filter(|(rect, _)| rect.h > 0)
                    .filter_map(|(rect, control)| match control {
                        Control::SidePane(name) => {
                            let label = SIDE_PANES.iter().find(|s| s.0 == *name)?.1;
                            Some((*rect, label, values.side_pane == *name))
                        }
                        _ => None,
                    })
                    .collect();
                draw_segments(
                    grid,
                    &sides,
                    (hover, theme.text.bg, measure.in_cells()),
                    theme,
                );
            }
            Section::Editor => {
                self.draw_editor(grid, page, &spots, values, (hover, measure), theme)
            }
            Section::Integrations => {
                self.draw_integrations(grid, page, &spots, values, (hover, measure), theme)
            }
            Section::Keyboard => {
                let state = (&spots[..], values, hover, measure);
                self.draw_keyboard(grid, page, state, theme);
            }
        }
        self.draw_focus(grid, &spots, values, theme);
    }

    /// The ring round the control the keyboard is on, but for one whose picker is open, which
    /// is lit itself (`draw_font_setting`).
    fn draw_focus(
        &self,
        grid: &mut Grid,
        spots: &[(Rect, Control)],
        values: &Values,
        theme: &Theme,
    ) {
        // A row taking new keys has its own outline: a second ring would only blur it.
        let ringed = self.focus.and_then(|f| spots.get(f));
        let ringed = ringed.filter(|(_, c)| values.picking.as_ref() != Some(c));
        let ringed = ringed.filter(|(rect, _)| self.recording.is_none() && rect.h > 0);
        if let Some((rect, _)) = ringed {
            let ring = Bounds::inset(*rect, -0.15, -0.1);
            grid.panel(ring, RADIUS, None, Some(theme.focus));
        }
    }

    /// The filter's field over every page: what's typed, how many rows fit it, and an ×
    /// that empties it. Typing anywhere in Settings lands here, so the caret is always in it.
    fn draw_filter(
        &self,
        grid: &mut Grid,
        area: Rect,
        (hover, measure): (Option<(u16, u16)>, &dyn Measure),
        theme: &Theme,
    ) {
        let field = Self::filter_field(area);
        let y = field.y;
        let air = if grid.roomy {
            0.0
        } else {
            cellix_render::FIELD_AIR
        };
        let bounds = Bounds::cells(
            field.x as f32,
            y as f32 + air,
            field.w as f32,
            1.0 - 2.0 * air,
        );
        grid.panel(bounds, 18, Some(theme.input), Some(theme.focus));
        let quiet = Style {
            fg: theme.gutter.fg,
            ..theme.text
        };
        let icon = field.x as f32 + 0.6;
        grid.small_glyph(icon, y, Icon::Search, theme.gutter.fg, "⌕", theme.text);
        let words = grid.painted_so_far();
        let count = self.filter_count();
        let shown = self.filter_shown(area, count.as_deref(), measure);
        if let Some(count) = &count {
            let clear = Rect::new(field.right().saturating_sub(CLEAR_WIDTH), y, CLEAR_WIDTH, 1);
            let on = hover.is_some_and(|h| clear.contains(h.0, h.1));
            let colour = if on { theme.text.fg } else { theme.gutter.fg };
            grid.glyph(
                clear.x as f32 + 0.5,
                y,
                Icon::Close,
                colour,
                "×",
                theme.text,
            );
            let right = clear.x.saturating_sub(1);
            grid.label_right(right, y, count, quiet, 82);
        }
        let FilterShown { x, cell, end, .. } = shown;
        if self.filter.is_empty() {
            grid.label_at(x + 0.4, cell, y, FILTER_HINT, quiet, end, 100);
        } else {
            let from = self.filter.char_indices().nth(shown.hidden);
            let from = from.map_or(self.filter.len(), |(from, _)| from);
            let words = &self.filter[from..];
            // What's selected of what shows, as the file shows its selection.
            let selected = self.filter.selection().filter(|_| self.recording.is_none());
            let selected = selected.map(|(a, b)| (a.max(from) - from, b.max(from) - from));
            let mark = |grid: &mut Grid, drawn| {
                if let Some(range) = selected {
                    let place = (x, cell, y);
                    let pair = (measure, theme);
                    let size = (100, end, crate::palette::BOX_SELECTION_INSET);
                    crate::palette::box_selection(
                        grid,
                        place,
                        words,
                        range,
                        size,
                        theme.input,
                        pair,
                        drawn,
                    );
                }
            };
            mark(grid, false);
            grid.label_at(x, cell, y, words, theme.text, end, 100);
            mark(grid, true);
        }
        // Raised in the box, as every text box's words are.
        grid.lift_since(words, crate::measures::field_lift(measure));
        if self.recording.is_none() {
            // Where the text before it really ends, which proportional letters make short of
            // its cells; in cells, the cell typing goes into.
            let before: f32 = shown.advances[shown.hidden..shown.before].iter().sum();
            let selected = self.filter.selection().is_some();
            let nudge = crate::palette::caret_nudge_in(
                &self.filter,
                &shown.advances,
                shown.before,
                selected,
            );
            let at = match nudge {
                _ if measure.in_cells() => f32::from(cell) + before,
                // Clear of the letters either side of it, as in every box.
                Some(nudge) => (x + before + nudge).max(x),
                None => x,
            };
            grid.set_caret(at, y, 0.62);
        }
    }

    /// How many rows the filter found, said at its field's end while there's a filter.
    fn filter_count(&self) -> Option<String> {
        self.filtering().then(|| match self.found_rows().len() {
            0 => "No settings".to_string(),
            1 => "1 setting".to_string(),
            n => format!("{n} settings"),
        })
    }

    /// The part of the filter's words that shows: a filter longer than its field shows the
    /// part its caret is in, as every text box does.
    fn filter_shown(&self, area: Rect, count: Option<&str>, measure: &dyn Measure) -> FilterShown {
        let field = Self::filter_field(area);
        let x = field.x as f32 + 0.6 + 2.3;
        let cell = field.x + 4;
        let end = match count {
            Some(count) => {
                let right = field.right().saturating_sub(CLEAR_WIDTH).saturating_sub(1);
                right.saturating_sub(count.chars().count() as u16 + 1)
            }
            None => field.right().saturating_sub(1),
        };
        let advances = measure.advances(&self.filter, Font::default());
        let caret = self.filter.caret();
        let before = self.filter[..caret].chars().count().min(advances.len());
        let start = if measure.in_cells() {
            f32::from(cell)
        } else {
            x
        };
        let hidden = crate::palette::hidden_before(&advances, before, f32::from(end) - start);
        FilterShown {
            x,
            cell,
            end,
            advances,
            hidden,
            before,
        }
    }

    /// A press on the filter's field, at `x` with its fraction of a column, puts its caret at
    /// the letter pressed, and the keyboard back in it. Returns whether it was on the field.
    pub fn press_filter(&mut self, area: Rect, (x, y): (f32, u16), measure: &dyn Measure) -> bool {
        let Some(at) = self.filter_place(area, (x, y), measure, false) else {
            return false;
        };
        self.filter.set_caret(at);
        self.focus = None;
        true
    }

    /// The byte of the filter a press at `x` on row `y` stands at, when it's on the field; with
    /// `clamp`, as a drag that's left it, the nearest place in it.
    pub fn filter_place(
        &self,
        area: Rect,
        (x, y): (f32, u16),
        measure: &dyn Measure,
        clamp: bool,
    ) -> Option<usize> {
        let field = Self::filter_field(area);
        let count = self.filter_count();
        let shown = self.filter_shown(area, count.as_deref(), measure);
        if !clamp && (y != field.y || x < f32::from(field.x) || x >= f32::from(shown.end)) {
            return None;
        }
        let mut edge = if measure.in_cells() {
            f32::from(shown.cell)
        } else {
            shown.x
        };
        let mut letters = shown.hidden;
        for advance in shown.advances.iter().skip(shown.hidden) {
            if x < edge + advance / 2.0 {
                break;
            }
            edge += advance;
            letters += 1;
        }
        let at = self.filter.char_indices().nth(letters);
        Some(at.map_or(self.filter.len(), |(at, _)| at))
    }

    /// What the filter found, in the page's place: each row as its own page draws it, with
    /// that page's name beside its own.
    #[allow(clippy::type_complexity)]
    fn draw_found(
        &self,
        grid: &mut Grid,
        page: Rect,
        (spots, values, hover, measure): (
            &[(Rect, Control)],
            &Values,
            Option<(u16, u16)>,
            &dyn Measure,
        ),
        theme: &Theme,
    ) {
        let placed = self.found_layout(page);
        if placed.is_empty() {
            let quiet = Style {
                fg: theme.gutter.fg,
                ..theme.text
            };
            let none = "Nothing in Settings fits that. Esc clears it.";
            grid.label(page.x, page.y, none, quiet, page.right());
            return;
        }
        let bold = Font {
            bold: true,
            ..Font::default()
        };
        // The page a row is from, after its name, when there's room before what follows.
        let tag = |grid: &mut Grid,
                   (name, font): (&str, Font),
                   (y, stop): (u16, u16),
                   section: Section| {
            let quiet = Style {
                fg: theme.gutter.fg,
                ..theme.text
            };
            let word = section_name(section);
            let x = page.x as f32 + measure.width(name, font) + 1.0;
            let size = Font {
                size: NOTE_SIZE,
                ..Font::default()
            };
            if x + measure.width(word, size) + 1.0 <= f32::from(stop) {
                grid.label_at(x, x.ceil() as u16, y, word, quiet, stop, NOTE_SIZE);
            }
        };
        let rule = |grid: &mut Grid, y: u16| {
            let above = Bounds::cells(page.x as f32, y as f32 - 0.5, page.w as f32, 0.0);
            grid.hairline(above, theme.border);
        };
        let segments =
            |grid: &mut Grid, y: u16, label: &dyn Fn(Control) -> Option<(String, bool)>| {
                let row: Vec<(Rect, String, bool)> = spots
                    .iter()
                    .filter(|(r, _)| r.y >= y && r.y < y + 3 && r.h == 1)
                    .filter_map(|(rect, control)| {
                        let (word, on) = label(control.clone())?;
                        Some((*rect, word, on))
                    })
                    .collect();
                draw_segments(
                    grid,
                    &row,
                    (hover, theme.text.bg, measure.in_cells()),
                    theme,
                );
            };
        let shared = keys::sharing(&self.shortcuts);
        let blocks = self.blocks();
        let agents = self.agent_rows();
        for (row, y) in placed {
            let section = row.section();
            match row {
                Row::Theme => {
                    rule(grid, y);
                    let room = page.right().saturating_sub(SEGMENT_WIDTH * 3 + 1);
                    draw_choice(grid, page, (y, room, room), THEME, (measure, theme));
                    tag(grid, (THEME.0, bold), (y, room), section);
                    segments(grid, y, &|control| match control {
                        Control::Theme(name) => {
                            let word = THEME_SHORT.iter().find(|t| t.0 == name)?.1;
                            Some((word.to_string(), values.theme == name))
                        }
                        _ => None,
                    });
                }
                Row::Switch(control) => {
                    let words = SWITCHES.iter().find(|s| s.0 == control).map(|s| s.1);
                    let words = words.unwrap_or_default();
                    draw_toggle(
                        grid,
                        page,
                        y,
                        words,
                        switch_on(control, values),
                        (theme, measure),
                    );
                    let stop = page.right().saturating_sub(TOGGLE_WIDTH.ceil() as u16 + 2);
                    tag(grid, (words.0, bold), (y, stop), section);
                }
                Row::AutoSave => {
                    rule(grid, y);
                    let room = page.right().saturating_sub(AUTO_SAVE_WIDTH * 3 + 1);
                    draw_choice(grid, page, (y, room, room), AUTO_SAVE, (measure, theme));
                    tag(grid, (AUTO_SAVE.0, bold), (y, room), section);
                    segments(grid, y, &|control| match control {
                        Control::AutoSave(name) => {
                            let word = AUTO_SAVES.iter().find(|a| a.0 == name)?.1;
                            Some((word.to_string(), values.auto_save == name))
                        }
                        _ => None,
                    });
                }
                Row::Height => {
                    rule(grid, y);
                    let room = page.right().saturating_sub(SEGMENT_WIDTH * 3 + 1);
                    draw_choice(grid, page, (y, room, room), ROW_HEIGHT, (measure, theme));
                    tag(grid, (ROW_HEIGHT.0, bold), (y, room), section);
                    segments(grid, y, &|control| match control {
                        Control::RowHeight(name) => {
                            let word = ROW_HEIGHTS.iter().find(|r| r.0 == name)?.1;
                            Some((word.to_string(), values.row_height == name))
                        }
                        _ => None,
                    });
                }
                Row::Font(control) => {
                    rule(grid, y);
                    draw_font_setting(grid, page, y, &control, values, (hover, measure), theme);
                }
                Row::Size => {
                    rule(grid, y);
                    let room = Self::size_room(page);
                    let rooms = (y, room, page.right());
                    draw_choice(grid, page, rooms, INTERFACE_SIZE, (measure, theme));
                    tag(grid, (INTERFACE_SIZE.0, bold), (y, room), section);
                    segments(grid, y, &|control| match control {
                        Control::InterfaceSize(size) => {
                            Some((format!("{size}%"), values.interface_size == size))
                        }
                        _ => None,
                    });
                }
                Row::Agents => draw_text(
                    grid,
                    page,
                    (y, page.right()),
                    AGENTS_HEADING,
                    (measure, theme),
                ),
                Row::Agent(i) => {
                    Self::draw_agent_row(grid, page, y, &agents[i], spots, (hover, measure), theme)
                }
                Row::AddAgent => {
                    if let Some((rect, _)) = spots.iter().find(|(_, c)| *c == Control::AddAgent) {
                        draw_button(grid, *rect, "Add Agent", false, (hover, measure), theme);
                    }
                }
                Row::Layouts => {
                    Self::layout_heading(grid, page, y, theme);
                }
                Row::Layout(i) => self.layout_line(grid, page, y, i, (hover, measure, theme)),
                Row::Side => {
                    rule(grid, y);
                    let room = Self::side_start(page).saturating_sub(1);
                    let rooms = (y, room, page.right());
                    draw_choice(grid, page, rooms, SIDE_PANE, (measure, theme));
                    tag(grid, (SIDE_PANE.0, bold), (y, room), section);
                    segments(grid, y, &|control| match control {
                        Control::SidePane(name) => {
                            let word = SIDE_PANES.iter().find(|s| s.0 == name)?.1;
                            Some((word.to_string(), values.side_pane == name))
                        }
                        _ => None,
                    });
                }
                Row::Keymap => {
                    rule(grid, y);
                    let room = page.right().saturating_sub(SEGMENT_WIDTH * 3 + 1);
                    draw_choice(grid, page, (y, room, room), KEYMAP, (measure, theme));
                    tag(grid, (KEYMAP.0, bold), (y, room), section);
                    segments(grid, y, &|control| match control {
                        Control::Keymap(name) => {
                            let word = KEYMAPS.iter().find(|k| k.0 == name)?.1;
                            Some((word.to_string(), values.keymap == name))
                        }
                        _ => None,
                    });
                }
                Row::Summaries => {
                    rule(grid, y);
                    let total = SUMMARY_WIDTH * COMPASS_SUMMARIES.len() as u16;
                    let room = page.right().saturating_sub(total + 1);
                    draw_choice(grid, page, (y, room, room), SUMMARIES, (measure, theme));
                    tag(grid, (SUMMARIES.0, bold), (y, room), section);
                    segments(grid, y, &|control| match control {
                        Control::CompassSummaries(name) => {
                            let word = COMPASS_SUMMARIES.iter().find(|a| a.0 == name)?.1;
                            Some((word.to_string(), values.compass_summaries == name))
                        }
                        _ => None,
                    });
                }
                Row::DefaultAgent => {
                    rule(grid, y);
                    let room = page.right().saturating_sub(
                        default_agent_total(&self.custom_agents, &self.disabled) + 1,
                    );
                    draw_agent_choice(grid, page, y, room, (measure, theme));
                    tag(grid, (DEFAULT_AGENT.0, bold), (y, room), section);
                    segments(grid, y, &|control| match control {
                        Control::DefaultAgent(name) => {
                            let word = DEFAULT_AGENTS.iter().find(|a| a.0 == name)?.1;
                            Some((word.to_string(), values.default_agent == name))
                        }
                        Control::DefaultCustom(i) => values
                            .custom_agents
                            .get(i)
                            .map(|name| (name.to_string(), values.default_agent == *name)),
                        _ => None,
                    });
                }
                Row::Server(index) => {
                    let place = (y, index, SERVER_DETAIL.1);
                    self.draw_server(grid, page, place, spots, (hover, measure), theme);
                    let name = SERVERS[index].languages[0];
                    tag(
                        grid,
                        (name, Font::default()),
                        (y, page.x + SERVER_DETAIL.1 - 1),
                        section,
                    );
                }
                Row::Block(index) => {
                    let block = &blocks[index];
                    let colour = match block.tone {
                        Tone::Good => theme.git_added,
                        Tone::Quiet => theme.gutter.fg,
                    };
                    let text = (block.name, block.state, colour);
                    draw_block(
                        grid,
                        page,
                        (y, measure),
                        text,
                        block.detail,
                        page.right(),
                        theme,
                    );
                    if let Some((label, _, control)) = &block.action
                        && let Some((rect, _)) =
                            spots.iter().find(|(r, c)| *c == *control && r.y == y)
                    {
                        draw_button(grid, *rect, label, false, (hover, measure), theme);
                    }
                }
                Row::Shortcut(index) => {
                    let shown = (hover, measure, &shared);
                    self.draw_shortcut(grid, page, (y, index, true), shown, theme);
                    let (keys_x, _) = Self::key_columns(page);
                    let name = self.shown_name(index, true, page, measure);
                    tag(
                        grid,
                        (&name, Font::default()),
                        (y, keys_x.saturating_sub(2)),
                        section,
                    );
                }
            }
        }
    }

    fn draw_section_tab(
        &self,
        grid: &mut Grid,
        rect: Rect,
        tab: &Control,
        (hovered, cells): (bool, bool),
        theme: &Theme,
    ) {
        // With a filter typed no page is the one showing: each says how many of its rows fit.
        let filtering = self.filtering() && self.scope.is_none();
        let (name, on, found) = match *tab {
            Control::Section(section) => (
                section_name(section),
                self.section == section && !self.filtering(),
                if filtering { self.found_in(section) } else { 0 },
            ),
            Control::Scope(scope) => {
                let label = if rect.w >= 16 {
                    scope.label()
                } else {
                    match scope {
                        Scope::Window => "Window",
                        Scope::Workspace => "Workspace",
                        Scope::Machine => "Machine",
                    }
                };
                (label, self.scope == Some(scope), 0)
            }
            _ => unreachable!(),
        };
        let wash = if on {
            Some(theme.tint)
        } else {
            hovered.then_some(theme.page_hover)
        };
        if let Some(fill) = wash {
            // The selected row needs its full height under descenders such as
            // the g in Integrations. Keep the hover inset between neighbours.
            let inset = if on { 0.0 } else { ROW_WASH };
            grid.panel(Bounds::inset(rect, 0.0, inset), 18, Some(fill), None);
        }
        // Picked, its words keep the bright text colour on its wash, as every other picked
        // row's do; they were the accent. On cells, where there's no wash, the accent says it.
        let fg = match (
            on,
            filtering && matches!(tab, Control::Section(_)) && found == 0,
        ) {
            (true, _) if cells => theme.accent,
            (true, _) => theme.text.fg,
            (false, true) => theme.gutter.fg,
            (false, false) => theme.text.fg,
        };
        let style = Style { fg, ..theme.text };
        let x = rect.x as f32 + 1.0;
        grid.label_at(x, rect.x + 1, rect.y, name, style, rect.right(), 100);
        // Beside the name where the sections run down the side; across the top there's no room.
        if found > 0 && rect.w >= NAV_WIDTH {
            let quiet = Style {
                fg: theme.gutter.fg,
                ..theme.text
            };
            let count = found.to_string();
            grid.label_right(
                rect.right().saturating_sub(1),
                rect.y,
                &count,
                quiet,
                NOTE_SIZE,
            );
        }
    }

    /// Every command and its keys, searchable, with a click to set new ones.
    #[allow(clippy::type_complexity)]
    fn draw_keyboard(
        &self,
        grid: &mut Grid,
        page: Rect,
        (spots, values, hover, measure): (
            &[(Rect, Control)],
            &Values,
            Option<(u16, u16)>,
            &dyn Measure,
        ),
        theme: &Theme,
    ) {
        heading(
            grid,
            page,
            "Keyboard",
            if self.desktop || self.client == Client::Cell {
                "Click a command's keys to change them."
            } else {
                "Click a command's keys to change them. Cmd works as Ctrl where the terminal passes it."
            },
            theme,
        );
        let room = page.right().saturating_sub(SEGMENT_WIDTH * 3 + 1);
        draw_choice(
            grid,
            page,
            (page.y + 3, room, room),
            KEYMAP,
            (measure, theme),
        );
        let keymaps: Vec<(Rect, &str, bool)> = spots
            .iter()
            .filter_map(|(rect, control)| match control {
                Control::Keymap(name) => {
                    let label = KEYMAPS.iter().find(|k| k.0 == *name).map_or("", |k| k.1);
                    Some((*rect, label, values.keymap == *name))
                }
                _ => None,
            })
            .collect();
        draw_segments(
            grid,
            &keymaps,
            (hover, theme.text.bg, measure.in_cells()),
            theme,
        );
        let quiet = Style {
            fg: theme.gutter.fg,
            ..theme.text
        };
        let (keys_x, source_x) = Self::key_columns(page);
        let head = Style {
            bold: true,
            ..quiet
        };
        let y = page.y + KEYS_HEAD_ROW;
        grid.label_at(page.x as f32, page.x, y, "COMMAND", head, keys_x, 80);
        grid.label_at(keys_x as f32, keys_x, y, "KEYS", head, source_x, 80);
        grid.label_at(
            source_x as f32,
            source_x,
            y,
            "SOURCE",
            head,
            page.right(),
            80,
        );
        // Midway between the heads' letters and the first row's, which sit low in their rows.
        let under = Bounds::cells(page.x as f32, y as f32 + 0.92, page.w as f32, 0.0);
        grid.hairline(under, theme.border);
        let shared = keys::sharing(&self.shortcuts);
        for (y, line) in self.key_lines_in_view(page) {
            match line {
                KeyLine::Heading(category) => {
                    draw_category(grid, page, y, category, measure, theme);
                }
                KeyLine::Command(index) => {
                    let shown = (hover, measure, &shared);
                    self.draw_shortcut(grid, page, (y, index, false), shown, theme);
                }
                KeyLine::Gap => {}
            }
        }
    }

    /// One command's row: its name, its keys or the keys being pressed for it, and whether
    /// they're its own or the person's, with a way back to its own.
    fn draw_shortcut(
        &self,
        grid: &mut Grid,
        page: Rect,
        (y, index, titled): (u16, usize, bool),
        (hover, measure, shared): Shown<'_>,
        theme: &Theme,
    ) {
        let quiet = Style {
            fg: theme.gutter.fg,
            ..theme.text
        };
        let (keys_x, source_x) = Self::key_columns(page);
        let shortcut = &self.shortcuts[index];
        let row = Rect::new(page.x, y, page.w, 1);
        if hover.is_some_and(|h| row.contains(h.0, h.1)) {
            let wash = Bounds::cells(
                page.x as f32 - 0.6,
                y as f32 + ROW_WASH,
                page.w as f32 + 1.2,
                1.0 - ROW_WASH * 2.0,
            );
            grid.panel(wash, 18, Some(theme.page_hover), None);
        }
        let name = self.shown_name(index, titled, page, measure);
        grid.label(page.x, y, &name, theme.text, keys_x.saturating_sub(1));
        let keys_end = source_x.saturating_sub(1);
        match &self.recording {
            Some((recording, pressed)) if *recording == index => {
                // Search results have no column headers. In cells let the
                // hint borrow the source label's space there. Keep the
                // Keyboard table aligned and its Reset hit target clear.
                let keys_end = if titled && measure.in_cells() {
                    page.right()
                        .saturating_sub(if shortcut.user { RESET_WIDTH } else { 0 })
                } else {
                    keys_end
                };
                // One outline, inside the row, the keys on their column with air before.
                let box_ = Bounds::cells(
                    keys_x as f32 - 1.0,
                    y as f32 + 0.08,
                    (keys_end - keys_x) as f32 + 1.0,
                    0.84,
                );
                grid.panel(box_, 18, Some(theme.input), Some(theme.focus));
                let label = grid.painted_so_far();
                let (text, ink) = match pressed {
                    Some(keys) => (keys.as_str(), theme.text),
                    None => ("Press the keys", quiet),
                };
                grid.label_at(f32::from(keys_x), keys_x, y, text, ink, keys_end, 80);
                if measure.in_cells() {
                    grid.set_style(
                        Rect::new(keys_x, y, keys_end.saturating_sub(keys_x), 1),
                        |style| Style {
                            fg: theme.button_text,
                            bg: theme.button,
                            bold: true,
                            ..style
                        },
                    );
                }
                grid.centre_span_since(label);
                if grid.roomy {
                    grid.lift_since(label, 0.02);
                }
                // What Enter and Escape do, in as many words as there's room for after the
                // keys, and in none where the keys fill the box: it was written over them.
                let shown = pressed.as_deref().unwrap_or("Press the keys");
                let taken = keys_x as f32 + measure.width(shown, Font::default()) + 1.0;
                let hints: &[&str] = match pressed {
                    Some(_) => &["Enter saves · Esc cancels", "Enter saves"],
                    None => &["Esc cancels"],
                };
                let note = Font {
                    size: NOTE_SIZE,
                    ..Font::default()
                };
                let end = keys_end.saturating_sub(1);
                let fits = |hint: &&&str| taken + measure.width(hint, note) <= f32::from(end);
                if let Some(hint) = hints.iter().find(fits) {
                    let style = if measure.in_cells() {
                        Style {
                            bg: theme.button,
                            fg: theme.button_text,
                            ..quiet
                        }
                    } else {
                        quiet
                    };
                    grid.label_right(end, y, hint, style, NOTE_SIZE);
                }
            }
            _ => {
                let mut x = keys_x;
                if shortcut.keys.is_empty() {
                    grid.label(x, y, "—", quiet, keys_end);
                }
                for key in &shortcut.keys {
                    let width = measure.width(key, Font::default());
                    let cap = Bounds::cells(x as f32 - 0.6, y as f32 + 0.08, width + 1.2, 0.84);
                    grid.panel(cap, 24, Some(theme.activity.bg), Some(theme.popup_border));
                    // The cells still fit the full key name. Centre its smaller
                    // lettering in the cap with space for a descender in “Page”.
                    let key_start = grid.painted_so_far();
                    x = grid.label_at(x as f32 + 0.10 * width, x, y, key, theme.text, keys_end, 80)
                        + 2;
                    grid.centre_span_since(key_start);
                    if grid.roomy {
                        grid.lift_since(key_start, 0.02);
                    }
                    if x >= keys_end {
                        break;
                    }
                }
                let clash = shortcut.keys.iter().filter_map(|k| shared.get(k)).max();
                if let Some(&many) = clash.filter(|n| **n > 1) {
                    let warn = Style {
                        fg: theme.attention,
                        ..theme.text
                    };
                    let mark = if measure.in_cells() { "!" } else { "⚠" };
                    grid.label(x, y, &format!("{mark} {many} commands"), warn, keys_end);
                }
            }
        }
        let (source, tone) = if shortcut.user {
            ("User", theme.accent)
        } else {
            ("Default", theme.gutter.fg)
        };
        let style = Style {
            fg: tone,
            ..theme.text
        };
        if !(titled
            && measure.in_cells()
            && self.recording.as_ref().is_some_and(|(i, _)| *i == index))
        {
            grid.label(source_x, y, source, style, page.right());
        }
        if shortcut.user {
            let x = page.right().saturating_sub(RESET_WIDTH);
            let reset = Rect::new(x, y, RESET_WIDTH, 1);
            let on = hover.is_some_and(|h| reset.contains(h.0, h.1));
            let style = Style {
                fg: if on { theme.text.fg } else { theme.gutter.fg },
                ..theme.text
            };
            grid.label(
                x + 1,
                y,
                if measure.in_cells() { "U" } else { "↺" },
                style,
                page.right(),
            );
        }
    }

    fn draw_editor(
        &self,
        grid: &mut Grid,
        page: Rect,
        spots: &[(Rect, Control)],
        values: &Values,
        (hover, measure): (Option<(u16, u16)>, &dyn Measure),
        theme: &Theme,
    ) {
        heading(
            grid,
            page,
            "Editor",
            if self.desktop {
                "Saving, page layout and language servers."
            } else {
                "Saving, page layout, cursor and language servers."
            },
            theme,
        );
        draw_toggle(
            grid,
            page,
            page.y + FORMAT_ROW,
            FORMAT,
            values.format_on_save,
            (theme, measure),
        );
        let y = page.y + AUTO_SAVE_ROW;
        let above = Bounds::cells(page.x as f32, y as f32 - 0.5, page.w as f32, 0.0);
        grid.hairline(above, theme.border);
        let room = page.right().saturating_sub(AUTO_SAVE_WIDTH * 3 + 1);
        draw_choice(grid, page, (y, room, room), AUTO_SAVE, (measure, theme));
        let saves: Vec<(Rect, &str, bool)> = spots
            .iter()
            .filter_map(|(rect, control)| match control {
                Control::AutoSave(name) => {
                    let label = AUTO_SAVES.iter().find(|a| a.0 == *name).map_or("", |a| a.1);
                    Some((*rect, label, values.auto_save == *name))
                }
                _ => None,
            })
            .collect();
        draw_segments(
            grid,
            &saves,
            (hover, theme.text.bg, measure.in_cells()),
            theme,
        );
        let y = page.y + READING_ROW;
        let above = Bounds::cells(page.x as f32, y as f32 - 0.5, page.w as f32, 0.0);
        grid.hairline(above, theme.border);
        draw_toggle(
            grid,
            page,
            y,
            READING,
            values.reading_width,
            (theme, measure),
        );
        if !self.desktop {
            // Its line over it is the toggle's own.
            let y = page.y + CURSOR_ROW;
            draw_toggle(
                grid,
                page,
                y,
                CURSOR_BLINK,
                values.cursor_blink,
                (theme, measure),
            );
        }
        let line_y = page.y + self.servers_row() - 1;
        let above = Bounds::cells(page.x as f32, line_y as f32 - 0.5, page.w as f32, 0.0);
        grid.hairline(above, theme.border);
        let count = self.found.servers.iter().filter(|found| **found).count();
        // A section's heading as every panel has it, small, bold and quiet, with what it
        // counts at the row's end in plain words.
        let heading = Style {
            fg: theme.gutter.fg,
            bold: true,
            ..theme.text
        };
        let x = page.x as f32;
        let size = NOTE_SIZE - 10;
        grid.label_at(
            x,
            page.x,
            line_y,
            "LANGUAGE SERVERS",
            heading,
            page.right(),
            size,
        );
        let found = format!("{count} of {} found", SERVERS.len());
        let plain = Style {
            bold: false,
            ..heading
        };
        // Ending where the rows' words at their ends do (`words_end`).
        let (end, cell) = words_end(page, measure);
        grid.label_right_at(end, cell, line_y, &found, plain, NOTE_SIZE);
        for (row, index) in self.server_rows(page).into_iter().enumerate() {
            let y = page.y + self.servers_row() + row as u16;
            let place = (y, index, SERVER_DETAIL.0);
            self.draw_server(grid, page, place, spots, (hover, measure), theme);
        }
    }

    /// One server: its languages and program, the program starting `detail` columns in, and
    /// whether it's here or a click from it.
    fn draw_server(
        &self,
        grid: &mut Grid,
        page: Rect,
        (y, index, detail): (u16, usize, u16),
        spots: &[(Rect, Control)],
        (hover, measure): (Option<(u16, u16)>, &dyn Measure),
        theme: &Theme,
    ) {
        let server: &Server = &SERVERS[index];
        let row = Rect::new(page.x, y, page.w, 1);
        let hovered = hover.is_some_and(|h| row.contains(h.0, h.1));
        if hovered {
            // The whole row, so a button on it has its 8 px and more over and under: inside
            // a wash set in from the row, Install stood 5 px under its top.
            let wash = Bounds::cells(page.x as f32 - 0.6, y as f32, page.w as f32 + 1.2, 1.0);
            grid.panel(wash, 18, Some(theme.page_hover), None);
        }
        let quiet = Style {
            fg: theme.gutter.fg,
            ..theme.text
        };
        grid.label(page.x, y, server.languages[0], theme.text, page.x + detail);
        let found = self.found.servers.get(index).copied().unwrap_or(false);
        let control = server_control(&self.found, index);
        // Every row's tag ends at one edge, a column before the list's column for what a
        // press does (`action_column`).
        let end = page.right().saturating_sub(action_column(&self.found) + 1);
        // The program always, and what installing it does here in a slot of its own before
        // the button: at rest a word or two, the tool or where it's from or what it needs;
        // pointed at, the whole of it, in the same quiet colour, and what it needs still in
        // small letters, as at rest; after a failure, why.
        let program = server.command[0];
        let font = Font {
            size: NOTE_SIZE,
            ..Font::default()
        };
        let plan = self.found.plan(index).filter(|_| !found);
        let failed = self.failed.as_ref().filter(|(at, _)| *at == index);
        let error = Style {
            fg: theme.error,
            ..theme.text
        };
        let installing = self.installing.is_some()
            && self.installing_what == Some(Control::InstallServer(index));
        let tag = plan.map(Plan::tag);
        let said = match (plan, failed) {
            _ if installing => None,
            (Some(plan), _) if hovered => Some((pointed_words(plan), quiet)),
            // A failure stays on its row, where it was asked for, until it's tried again.
            (_, Some((_, why))) => {
                let why = why.split_once(": ").map_or(why.as_str(), |(_, why)| why);
                Some((format!("Couldn't: {why}"), error))
            }
            (Some(_), _) => tag.clone().map(|tag| (tag, quiet)),
            _ => None,
        };
        // The program's name stops `NAME_AIR` before the tag the row has at rest, cut with a
        // "…" where it's longer, so the two never read as one phrase: "…-wrapper" ended 10 px
        // before "needs Homebrew", both in one grey (the release review of 0.12.0). Pointed
        // at, it keeps that place, and the longer words have what's left after it.
        let air = crate::measures::columns(NAME_AIR, measure).unwrap_or(1.0);
        let start = f32::from(page.x + detail);
        let resting = match (&said, &tag) {
            // On a console the full requirement can take the name's
            // columns while pointed at. "needs…ebrew" hid both options.
            (Some((words, _)), _)
                if !hovered || (measure.in_cells() && matches!(plan, Some(Plan::Needs { .. }))) =>
            {
                Some(words.clone())
            }
            (_, Some(tag)) => Some(tag.clone()),
            _ => None,
        };
        let name_room = match &resting {
            Some(words) => f32::from(end) - measure.width(words, font) - air - start,
            None => f32::from(end) - start,
        };
        let name = crate::measures::elide(program, name_room.max(0.0), measure);
        grid.label(page.x + detail, y, &name, quiet, end);
        let named = start + measure.width(&name, Font::default()) + air;
        if let Some((words, style)) = said {
            let shown = cut_middle(&words, f32::from(end) - named, measure, font);
            let label =
                if hovered && measure.in_cells() && shown != words && shown.chars().count() < 10 {
                    tag.as_deref().unwrap_or(&shown)
                } else {
                    &shown
                };
            grid.label_right(end, y, label, style, NOTE_SIZE);
            // Never make someone infer the command from its first and
            // last few letters. A console has no floating layer, so
            // temporarily cover the row above the hovered one.
            if measure.in_cells() && hovered && shown != words && y > 0 {
                let width = grid.width().saturating_sub(2).max(1);
                let lines = words
                    .chars()
                    .count()
                    .div_ceil(usize::from(width))
                    .min(usize::from(y));
                let tip = Style {
                    fg: theme.text.fg,
                    bg: theme.popup,
                    ..theme.bar
                };
                for line in 0..lines {
                    let part: String = words
                        .chars()
                        .skip(line * usize::from(width))
                        .take(usize::from(width))
                        .collect();
                    let left = page
                        .right()
                        .saturating_sub(part.chars().count() as u16 + 2)
                        .min(page.x);
                    let top = y - (lines - line) as u16;
                    grid.fill(Rect::new(left, top, page.right() - left, 1), tip);
                    grid.put_str(left + 1, top, &part, tip, grid.width());
                }
            }
        }
        // What ends the row ends where a button's label does, at rest and pointed at alike.
        let (words, cell) = words_end(page, measure);
        if found {
            let state = Style {
                fg: theme.git_added,
                ..theme.text
            };
            grid.label_right_at(words, cell, y, "Found", state, NOTE_SIZE);
            return;
        }
        // Being installed, where its button was: a spinner and what it's doing.
        if installing {
            let quiet = Style {
                fg: theme.gutter.fg,
                ..theme.text
            };
            let font = Font {
                size: NOTE_SIZE,
                ..Font::default()
            };
            let at = words - measure.width("Installing", font) - 1.6;
            grid.spinner(at, y, crate::measures::WAIT_SPIN, theme.accent, theme.text);
            grid.label_right_at(words, cell, y, "Installing", quiet, NOTE_SIZE);
            return;
        }
        let Some((control, _)) = control else {
            return;
        };
        let spot = spots.iter().find(|(_, c)| *c == control);
        if let Some((rect, _)) = spot {
            // Install, or where it could only fail, the command to copy, a quiet button.
            let (label, main) = match control {
                Control::CopyServer(_) => ("Copy Command", false),
                _ => ("Install", true),
            };
            // Words in the accent until its row is pointed at: twenty chips in a column
            // stood a few pixels apart, a wall beside the list.
            let (x, wide) = button_place(*rect, label, measure);
            let cells = format!("{:^width$}", label, width = wide as usize);
            if hovered {
                let (fill, fg) = if main {
                    (theme.button, theme.button_text)
                } else {
                    let on_it = hover.is_some_and(|h| rect.contains(h.0, h.1));
                    (theme.secondary(theme.page_hover, on_it), theme.text.fg)
                };
                let style = Style { fg, ..theme.text };
                if measure.in_cells() {
                    // A column either side of its word, which ends where it does at rest.
                    grid.row_button((x, rect.y), &cells, label, fill, style);
                } else {
                    // Its label where it stands at rest, and the chip behind it reaching
                    // `BUTTON_ROOM` past it either side, to the page's end, in the middle of
                    // the row's wash: pointing adds the fill and moves nothing.
                    let font = Font {
                        size: NOTE_SIZE,
                        ..Font::default()
                    };
                    let room = crate::measures::BUTTON_ROOM;
                    let left = words - measure.width(label, font) - room;
                    grid.row_chip((left, words + room), rect.y, fill);
                    grid.label_right_at(words, cell, y, label, style, NOTE_SIZE);
                }
            } else {
                // Its word where Found stands on the rows beside it.
                let word = Style {
                    fg: theme.accent,
                    ..theme.text
                };
                grid.label_right_at(words, cell, y, label, word, NOTE_SIZE);
            }
        }
    }

    fn draw_integrations(
        &self,
        grid: &mut Grid,
        page: Rect,
        spots: &[(Rect, Control)],
        values: &Values,
        (hover, measure): (Option<(u16, u16)>, &dyn Measure),
        theme: &Theme,
    ) {
        // The whole page scrolls, its heading with it, as Appearance does.
        if let Some(y) = self.integration_row(page, 0, 2) {
            let at = Rect::new(page.x, y, page.w, 2);
            let note = "Connect agents and your terminal. Click to apply changes.";
            heading(grid, at, "Integrations", note, theme);
        }
        if let Some(y) = self.integration_row(page, AGENT_ROW, 2) {
            let total = default_agent_total(&self.custom_agents, &self.disabled);
            let room = page.right().saturating_sub(total + 1);
            draw_agent_choice(grid, page, y, room, (measure, theme));
        }
        let agents: Vec<(Rect, &str, bool)> = spots
            .iter()
            .filter(|(rect, _)| rect.h > 0)
            .filter_map(|(rect, control)| match control {
                Control::DefaultAgent(name) => {
                    let label = DEFAULT_AGENTS.iter().find(|a| a.0 == *name)?.1;
                    Some((*rect, label, values.default_agent == *name))
                }
                Control::DefaultCustom(i) => values
                    .custom_agents
                    .get(*i)
                    .map(|name| (*rect, *name, values.default_agent == *name)),
                _ => None,
            })
            .collect();
        draw_segments(
            grid,
            &agents,
            (hover, theme.text.bg, measure.in_cells()),
            theme,
        );
        // Compass summaries under it, a line between them as between the Editor page's rows.
        if let Some(y) = self.integration_row(page, SUMMARY_ROW, 2) {
            let above = Bounds::cells(page.x as f32, y as f32 - 0.5, page.w as f32, 0.0);
            grid.hairline(above, theme.border);
            let total = SUMMARY_WIDTH * COMPASS_SUMMARIES.len() as u16;
            let room = page.right().saturating_sub(total + 1);
            draw_choice(grid, page, (y, room, room), SUMMARIES, (measure, theme));
        }
        let summaries: Vec<(Rect, &str, bool)> = spots
            .iter()
            .filter(|(rect, _)| rect.h > 0)
            .filter_map(|(rect, control)| match control {
                Control::CompassSummaries(name) => {
                    let label = COMPASS_SUMMARIES.iter().find(|a| a.0 == *name)?.1;
                    Some((*rect, label, values.compass_summaries == *name))
                }
                _ => None,
            })
            .collect();
        draw_segments(
            grid,
            &summaries,
            (hover, theme.text.bg, measure.in_cells()),
            theme,
        );
        // A line between the setting and the cards, as between the Editor page's rows. It
        // stands halfway between the note's ink and the first card's surface, which reaches
        // 0.4 of a row above its own: by the words it read 54 px under and 39 px over, and
        // by the rows' boxes exactly half, which is the same 15 px off at the eye.
        if let Some(y) = self.integration_row(page, BLOCKS_ROW - 1, 1) {
            let above = Bounds::cells(page.x as f32, y as f32 - 0.34, page.w as f32, 0.0);
            grid.hairline(above, theme.border);
        }
        let blocks = self.blocks();
        let buttons = self.controls_at(page);
        // One primary button to a page: the first that wants it; the rest are quiet.
        let mut primary_left = true;
        for (index, block) in blocks.iter().enumerate() {
            let color = match block.tone {
                Tone::Good => theme.git_added,
                Tone::Quiet => theme.gutter.fg,
            };
            let text = (block.name, block.state, color);
            let primary = block
                .action
                .as_ref()
                .is_some_and(|(_, primary, _)| *primary);
            let primary = primary && std::mem::take(&mut primary_left);
            let Some(top) = self.integration_row(page, Self::block_row(index), 3) else {
                continue;
            };
            let action = block.action.as_ref().and_then(|(label, _, control)| {
                let (rect, _) = buttons.iter().find(|(_, c)| c == control)?;
                Some((*rect, *label))
            });
            let stop = action.map_or(page.right(), |(rect, label)| {
                button_place(rect, label, measure).0
            });
            draw_block(grid, page, (top, measure), text, block.detail, stop, theme);
            if let Some((rect, label)) = action {
                draw_button(grid, rect, label, primary, (hover, measure), theme);
            }
        }
        // The Your agents card: each of the person's runners with Edit and Remove, each
        // found on the PATH with Add, and Add Agent at the foot. Its heading says what the
        // switches there do, so its first row doesn't read as another plugin card.
        let card = self.agents_card_row();
        if let Some(y) = self.integration_row(page, card - 4, 2) {
            draw_text(
                grid,
                page,
                (y, page.right()),
                AGENTS_HEADING,
                (measure, theme),
            );
        }
        for (index, row) in self.agent_rows().iter().enumerate() {
            let Some(top) = self.integration_row(page, card + index as u16 * BLOCK_STEP, 3) else {
                continue;
            };
            Self::draw_agent_row(grid, page, top, row, &buttons, (hover, measure), theme);
        }
        let add_row = card + self.agent_rows_len() - BLOCK_STEP;
        if let Some(_y) = self.integration_row(page, add_row, 1) {
            let buttons = self.controls_at(page);
            if let Some((rect, _)) = buttons.iter().find(|(_, c)| *c == Control::AddAgent) {
                draw_button(grid, *rect, "Add Agent", false, (hover, measure), theme);
            }
        }
        let below = card + self.agent_rows_len();
        if let Some(y) = self
            .integration_row(page, below, 1)
            .filter(|_| !self.note.is_empty())
        {
            let style = Style {
                fg: theme.accent,
                ..theme.text
            };
            grid.label(page.x, y, &self.note, style, page.right());
        }
    }

    fn agent_controls(page: Rect, y: u16, row: &AgentRow, out: &mut Vec<(Rect, Control)>) {
        let right = if let Some((key, _)) = &row.toggle {
            let toggle = TOGGLE_WIDTH.ceil() as u16 + 2;
            let right = page.right().saturating_sub(toggle);
            out.push((
                Rect::new(right, y, toggle, 2),
                Control::ToggleAgent(key.clone()),
            ));
            right
        } else {
            page.right().saturating_sub(1)
        };
        if !row.main.0.is_empty() {
            let main_wide = BUTTON_WIDTH.max(row.main.0.chars().count() as u16 + 2);
            let x = right.saturating_sub(main_wide + 1);
            out.push((Rect::new(x, y, main_wide, 2), row.main.1.clone()));
            if let Some((label, control)) = &row.quiet {
                let wide = BUTTON_WIDTH.max(label.chars().count() as u16 + 2);
                let x = x.saturating_sub(wide + 1);
                out.push((Rect::new(x, y, wide, 2), control.clone()));
            }
        }
    }

    fn draw_agent_row(
        grid: &mut Grid,
        page: Rect,
        top: u16,
        row: &AgentRow,
        buttons: &[(Rect, Control)],
        (hover, measure): (Option<(u16, u16)>, &dyn Measure),
        theme: &Theme,
    ) {
        let color = match row.tone {
            Tone::Good => theme.git_added,
            Tone::Quiet => theme.gutter.fg,
        };
        let stop = buttons
            .iter()
            .filter(|(rect, _)| rect.y == top && rect.x > page.x)
            .map(|(rect, _)| rect.x)
            .min()
            .unwrap_or(page.right());
        draw_block(
            grid,
            page,
            (top, measure),
            (&row.name, &row.badge, color),
            &row.detail,
            stop,
            theme,
        );
        if let Some((_, on)) = row.toggle {
            draw_switch_knob(
                grid,
                page,
                top,
                page.right().saturating_sub(2),
                on,
                (theme, measure),
            );
        }
        if !row.main.0.is_empty() {
            if let Some((rect, _)) = buttons.iter().find(|(_, c)| *c == row.main.1) {
                draw_button(grid, *rect, &row.main.0, false, (hover, measure), theme);
            }
            if let Some((label, control)) = &row.quiet
                && let Some((rect, _)) = buttons.iter().find(|(_, c)| c == control)
            {
                draw_button(grid, *rect, label, false, (hover, measure), theme);
            }
        }
    }

    /// Where the cards' buttons sit on a page already laid out, scrolled as it is: at the
    /// card's right, as wide as a button or as its words and a column either side, whichever
    /// is wider. At twelve columns, Copy Install Command ran past its chip at both ends.
    fn controls_at(&self, page: Rect) -> Vec<(Rect, Control)> {
        let blocks = self.blocks();
        let placed = blocks.iter().enumerate();
        let mut out: Vec<(Rect, Control)> = placed
            .filter_map(|(index, block)| {
                let (label, _, control) = block.action.as_ref()?;
                let wide = BUTTON_WIDTH.max(label.chars().count() as u16 + 2);
                let x = page.right().saturating_sub(wide + 2);
                let y = self.integration_row(page, Self::block_row(index), 3)?;
                Some((Rect::new(x, y, wide, 2), control.clone()))
            })
            .collect();
        let card = self.agents_card_row();
        for (index, row) in self.agent_rows().iter().enumerate() {
            let Some(y) = self.integration_row(page, card + index as u16 * BLOCK_STEP, 3) else {
                continue;
            };
            Self::agent_controls(page, y, row, &mut out);
        }
        if let Some(y) = self.integration_row(page, card + self.agent_rows_len() - BLOCK_STEP, 1) {
            let wide = BUTTON_WIDTH.max("Add Agent".chars().count() as u16 + 2);
            let x = page.right().saturating_sub(wide + 2);
            out.push((Rect::new(x, y, wide, 1), Control::AddAgent));
        }
        out
    }
}
fn heading(grid: &mut Grid, page: Rect, title: &str, note: &str, theme: &Theme) {
    let style = Style {
        fg: theme.heading,
        bold: true,
        ..theme.text
    };
    let x = page.x as f32;
    grid.label_at(x, page.x, page.y, title, style, page.right(), TITLE_SIZE);
    let quiet = Style {
        fg: theme.gutter.fg,
        ..theme.text
    };
    grid.label_at(x, page.x, page.y + 1, note, quiet, page.right(), NOTE_SIZE);
}

/// A title with a line under it, at the left of a row of two, stopping before `room`. The
/// note is cut with an ellipsis where the room is short of it: the cell tier cut it mid-word
/// at "Vali", where the pixel tier showed the whole sentence.
fn draw_text(
    grid: &mut Grid,
    page: Rect,
    (y, room): (u16, u16),
    words: (&str, &str),
    look: (&dyn Measure, &Theme),
) {
    draw_text_over(grid, page, (y, room, room), words, look);
}

fn draw_agent_choice(grid: &mut Grid, page: Rect, y: u16, room: u16, look: (&dyn Measure, &Theme)) {
    if room < page.x + 14 {
        grid.label(
            page.x,
            y,
            DEFAULT_AGENT.0,
            Style {
                bold: true,
                ..look.1.text
            },
            page.right(),
        );
    } else {
        draw_text(grid, page, (y, room), DEFAULT_AGENT, look);
    }
}

/// A stacked track uses the note's line.
fn font_field(page: Rect, y: u16, control: &Control) -> Rect {
    let wanted = match control {
        Control::FontFamily => 32,
        Control::DesktopSettings => 24,
        _ => 11,
    };
    let w = wanted.min(page.w.saturating_sub(13));
    Rect::new(page.right() - w, y, w, 1)
}

fn draw_font_setting(
    grid: &mut Grid,
    page: Rect,
    y: u16,
    control: &Control,
    values: &Values,
    (hover, measure): (Option<(u16, u16)>, &dyn Measure),
    theme: &Theme,
) {
    let font = &values.font;
    let (title, detail, label) = match control {
        Control::FontFamily => {
            let detail = if measure.in_cells() {
                "Your terminal supplies the font here.".into()
            } else if !font.resolved().eq_ignore_ascii_case(&font.family) {
                format!("Unavailable here. Using {}.", font.resolved())
            } else {
                "Code, diffs and terminal panes.".into()
            };
            ("Font family", detail, font.family.clone())
        }
        Control::FontSize => (
            "Font size",
            "Code and terminals, in points.".to_string(),
            format!("{} pt", font.points),
        ),
        _ => (
            "Appearance",
            "Theme, fonts, size, scrolling and motion.".to_string(),
            "Desktop Settings".to_string(),
        ),
    };
    let field = font_field(page, y, control);
    let room = field.x.saturating_sub(1);
    draw_text_over(
        grid,
        page,
        (y, room, page.right()),
        (title, &detail),
        (measure, theme),
    );
    if field.w > 2 {
        let word = crate::measures::elide(&label, f32::from(field.w - 2), measure);
        let from = grid.paint.len();
        draw_button(grid, field, &word, false, (hover, measure), theme);
        // While its picker is open the button has the line its field has, as a dropdown
        // shows it's open, and says where the picker came from (ui-expert, 0.39).
        if values.picking.as_ref() == Some(control) {
            for paint in grid.paint.iter_mut().skip(from) {
                if let cellix_render::Paint::Panel { border, .. } = paint {
                    *border = Some(theme.focus);
                }
            }
        }
    }
}

fn draw_choice(
    grid: &mut Grid,
    page: Rect,
    (y, room, under): (u16, u16, u16),
    words: (&str, &str),
    look: (&dyn Measure, &Theme),
) {
    if compact(page) {
        grid.label(
            page.x,
            y,
            words.0,
            Style {
                bold: true,
                ..look.1.text
            },
            page.right(),
        );
    } else {
        draw_text_over(grid, page, (y, room, under), words, look);
    }
}

fn draw_text_over(
    grid: &mut Grid,
    page: Rect,
    (y, room, under): (u16, u16, u16),
    (title, detail): (&str, &str),
    (measure, theme): (&dyn Measure, &Theme),
) {
    let name = Style {
        bold: true,
        ..theme.text
    };
    let quiet = Style {
        fg: theme.gutter.fg,
        ..theme.text
    };
    grid.label(page.x, y, title, name, room);
    // Small words, as the design has what explains a setting: the longest of them fits a
    // window of 120 columns that way. Where they don't, the end says so.
    let x = page.x;
    let cells = f32::from(under.saturating_sub(x));
    let wide = if measure.in_cells() {
        cells
    } else {
        cells * 100.0 / f32::from(NOTE_SIZE)
    };
    let detail = crate::measures::elide(detail, wide, measure);
    grid.label_at(f32::from(x), x, y + 1, &detail, quiet, under, NOTE_SIZE);
}

/// What a command's row is drawn with: the pointer, the text's measure, and how many
/// commands each set of keys is bound to, which marks keys two commands share.
type Shown<'a> = (
    Option<(u16, u16)>,
    &'a dyn Measure,
    &'a std::collections::HashMap<String, usize>,
);

/// A row of choices, one of them chosen: one track with a line round it and the ground showing
/// through, the chosen one filled with the accent inside it, and the others plain words that
/// wash under the pointer. Each was a box of its own in the frame's colour, so the ones not
/// chosen read as more text boxes (the design review of 0.11.0).
pub fn draw_segments(
    grid: &mut Grid,
    segments: &[(Rect, impl AsRef<str>, bool)],
    around: (Option<(u16, u16)>, Rgb, bool),
    theme: &Theme,
) {
    draw_segments_as(grid, segments, around, theme, false);
}

/// Segments beside a primary button: the chosen one is the selection's quieter band, not the
/// accent, so the button stays the one primary fill in view.
pub fn draw_segments_quiet(
    grid: &mut Grid,
    segments: &[(Rect, impl AsRef<str>, bool)],
    around: (Option<(u16, u16)>, Rgb, bool),
    theme: &Theme,
) {
    draw_segments_as(grid, segments, around, theme, true);
}

fn draw_segments_as(
    grid: &mut Grid,
    segments: &[(Rect, impl AsRef<str>, bool)],
    (hover, ground, cells): (Option<(u16, u16)>, Rgb, bool),
    theme: &Theme,
    quiet: bool,
) {
    if segments
        .first()
        .zip(segments.last())
        .is_some_and(|(a, b)| a.0.y != b.0.y)
    {
        for line in segments.chunk_by(|a, b| a.0.y == b.0.y) {
            draw_segments_as(grid, line, (hover, ground, cells), theme, quiet);
        }
        return;
    }
    let (Some(first), Some(last)) = (segments.first(), segments.last()) else {
        return;
    };
    let (row, left, right) = (first.0.y, first.0.x, last.0.right());
    let top = f32::from(row) + (1.0 - SEGMENT_HEIGHT) / 2.0;
    let track = Bounds::cells(
        f32::from(left),
        top,
        f32::from(right - left),
        SEGMENT_HEIGHT,
    );
    // The line a text box without the keyboard has: a menu's was 1.34 to 1 on a dialog.
    grid.panel(track, 22, None, Some(theme.field_line()));
    for (rect, label, on) in segments {
        let hovered = !on && hover.is_some_and(|h| rect.contains(h.0, h.1));
        let band = theme.selection_on(ground);
        let fill = if *on && quiet {
            Some(band)
        } else if *on {
            Some(theme.button)
        } else if hovered {
            Some(theme.quiet_button(ground))
        } else {
            None
        };
        let fg = if *on && quiet {
            theme.on_selection(theme.text.fg, band)
        } else if *on {
            theme.button_text
        } else {
            theme.text.fg
        };
        // The cell tier has no paint, so there the chosen one is the accent's cells; where
        // there's paint the cells keep the ground, or they'd show as a square block.
        let style = Style {
            fg,
            bg: fill.filter(|_| cells).unwrap_or(ground),
            painted: true,
            ..theme.text
        };
        let label = label.as_ref();
        let label = if usize::from(rect.w) < label.len() {
            match label {
                "Comfortable" => "Comfy",
                "Terminal's" => "Native",
                "After a pause" => "Delay",
                "On leaving" => "Leave",
                "Standard" => "Default",
                _ => label,
            }
        } else {
            label
        };
        if rect.w == 0 {
            continue;
        }
        // An odd spare column belongs between neighbours. In particular,
        // Comfortable fills its cells and needs a gap before Terminal's.
        let width = usize::from(rect.w);
        let words = if width == label.chars().count() + 1 {
            format!("{label:>width$}")
        } else {
            format!("{label:^width$}")
        };
        grid.put_str(rect.x, rect.y, &words, style, rect.right());
        // When the next label fills its whole segment, keep a blank
        // column between it and the highlight. Its hit area is unchanged.
        if cells && fill.is_some() && rect.right() < right && words.ends_with("  ") {
            grid.put_str(
                rect.right() - 1,
                rect.y,
                " ",
                Style {
                    bg: ground,
                    ..style
                },
                right,
            );
        }
        if let Some(fill) = fill {
            // Inside the track's line, with as much of the track showing on every side.
            let inner = Bounds::cells(
                f32::from(rect.x) + SEGMENT_INSET.0,
                top + SEGMENT_INSET.1,
                f32::from(rect.w) - SEGMENT_INSET.0 * 2.0,
                SEGMENT_HEIGHT - SEGMENT_INSET.1 - SEGMENT_INSET.2,
            );
            grid.panel(inner, 16, Some(fill), None);
        }
        let middle = f32::from(rect.x) + f32::from(rect.w) / 2.0;
        let size = (u32::from(rect.w) * 90 / label.chars().count().max(1) as u32).min(90);
        let size = if grid.roomy { size.min(80) } else { size };
        grid.button_label(middle, f32::from(row), label, fg, size as u8);
    }
}

/// A switch's track and knob, as (left from the page's right, top under the row's, width,
/// height) in cells and each one's radius as `Grid::panel` takes it: a pill and a circle,
/// whatever a cell's shape. A control shorter than a row is drawn on the scale of the line
/// words are sized for, in the middle of its row (`stand` in the rasterizer), so heights and
/// radii here are shares of that line and widths of a column. The knob was 1.03 columns by
/// 0.6 lines: a tall oval wherever a column is narrower than 0.6 of a line, as in Ghostty's
/// usual fonts.
/// Left from the page's right, top under the row's, width and height in cells, and the
/// radius as `Grid::panel` takes it.
type SwitchPart = (f32, f32, f32, f32, u8);

fn switch_shape(measure: &dyn Measure) -> (SwitchPart, SwitchPart) {
    let Some((cw, ch)) = measure.cell_pixels() else {
        // In cells nothing is drawn round; the shapes only stand for the switch.
        let track = (TOGGLE_WIDTH, 0.12, TOGGLE_WIDTH, 0.76, 38);
        return (track, (1.2, 0.2, 1.03, 0.6, 30));
    };
    let cw = cw.max(1) as f32;
    let line = ch.max(1) as f32 / measure.row_air().max(1.0);
    let share = |px: f32| (px / 2.0 / line * 100.0).round().clamp(0.0, 255.0) as u8;
    // Two thirds of the line tall, and about twice as wide as tall, as VS Code's and a Mac's
    // are, within the room beside the words. At 0.7 of the line or more the rasterizer takes
    // a shape for a chip and grows it to a chip's height on an airy row, past its radius.
    let track_px = (0.66 * line).min(TOGGLE_WIDTH * cw / 1.75);
    let track_w = (track_px * 1.8 / cw).min(TOGGLE_WIDTH);
    let knob_px = track_px * 0.78;
    let gap = (track_px - knob_px) / 2.0;
    let middle = |px: f32| 0.5 - px / line / 2.0;
    let track = (
        track_w,
        middle(track_px),
        track_w,
        track_px / line,
        share(track_px),
    );
    let knob = (
        (gap + knob_px) / cw,
        middle(knob_px),
        knob_px / cw,
        knob_px / line,
        share(knob_px),
    );
    (track, knob)
}

fn draw_toggle(
    grid: &mut Grid,
    page: Rect,
    y: u16,
    text: (&str, &str),
    on: bool,
    (theme, measure): (&Theme, &dyn Measure),
) {
    let above = Bounds::cells(page.x as f32, y as f32 - 0.5, page.w as f32, 0.0);
    grid.hairline(above, theme.border);
    let room = page.right().saturating_sub(TOGGLE_WIDTH.ceil() as u16 + 2);
    draw_text(grid, page, (y, room), text, (measure, theme));
    draw_switch_knob(grid, page, y, page.right(), on, (theme, measure));
}

/// The whole columns a switch's track takes.
pub const TOGGLE_COLUMNS: u16 = 3;

/// A switch on row `y`, its track's right edge at `right` cells, as Settings draws one: what
/// the Project setup page's Start the lead is.
pub fn switch_knob(grid: &mut Grid, y: u16, right: u16, on: bool, look: (&Theme, &dyn Measure)) {
    draw_switch_knob(grid, Rect::new(0, 0, 0, 0), y, right, on, look);
}

/// A switch's track and knob alone, its right edge at `right` cells: what the rows of the
/// Your agents card carry, whose words are their own, and whose switch stands at its hit
/// place, not the page's edge.
fn draw_switch_knob(
    grid: &mut Grid,
    _page: Rect,
    y: u16,
    right: u16,
    on: bool,
    (theme, measure): (&Theme, &dyn Measure),
) {
    let right = right as f32;
    let ((left, top, width, height, radius), knob) = switch_shape(measure);
    let x = right - left;
    let track = if on { theme.button } else { theme.popup_border };
    let bounds = Bounds::cells(x, y as f32 + top, width, height);
    grid.panel(bounds, radius, Some(track), None);
    let (knob_left, knob_top, knob_w, knob_h, knob_radius) = knob;
    // Off, it stands as far in from the track's left as on it does from its right.
    let knob_x = if on {
        right - knob_left
    } else {
        x + (knob_left - knob_w)
    };
    let knob_color = if on { theme.button_text } else { theme.text.fg };
    let knob = Bounds::cells(knob_x, y as f32 + knob_top, knob_w, knob_h);
    grid.panel(knob, knob_radius, Some(knob_color), None);
    let hidden = Style {
        painted: true,
        ..theme.text
    };
    let word = if on { "[on]" } else { "[off]" };
    let cell = (right as u16).saturating_sub(word.len() as u16);
    grid.put_str(cell, y, word, hidden, right as u16);
}

/// The colours of a theme, as a tiny window.
fn draw_theme_preview(
    grid: &mut Grid,
    rect: Rect,
    name: &str,
    (on, hovered): (bool, bool),
    theme: &Theme,
) {
    // The theme showing now, as it sits on this terminal, when the card is its kind: picking
    // it gives just that.
    let sample = match name {
        "dark" if !theme.is_light() => *theme,
        "light" if theme.is_light() => *theme,
        "dark" => Theme::default(),
        "light" => Theme::named(Some("light")),
        _ => *theme,
    };
    let (x, y, w) = (rect.x as f32, rect.y as f32, rect.w as f32);
    let rows = PREVIEW_ROWS as f32;
    grid.panel(
        Bounds::cells(x, y, w, rows),
        RADIUS,
        Some(sample.activity.bg),
        None,
    );
    let inner = |left: f32, width: f32| Bounds::cells(left, y + 0.4, width, rows - 0.8);
    // The sidebar in what's raised, a menu's colour: in the frame's or the sheet's, as it
    // really is, graphite's three were 1.07 to 1 apart at this size and the panels didn't show.
    grid.panel(inner(x + 1.4, w * 0.26), 12, Some(sample.popup), None);
    let sheet_x = x + 1.4 + w * 0.26 + 0.4;
    let sheet_w = x + w - 0.8 - sheet_x;
    grid.panel(inner(sheet_x, sheet_w), 12, Some(sample.text.bg), None);
    let line = |row: f32, width: f32, color: Rgb| {
        let bounds = Bounds::cells(sheet_x + 0.8, y + row, sheet_w * width, 0.2);
        (bounds, color)
    };
    for (bounds, color) in [
        line(1.1, 0.5, sample.accent),
        line(1.9, 0.75, sample.gutter.fg),
        line(2.7, 0.6, sample.gutter.fg),
        line(3.5, 0.7, sample.gutter.fg),
    ] {
        grid.panel(bounds, 6, Some(color), None);
    }
    let edge = if on {
        Some(theme.accent)
    } else if hovered {
        Some(theme.popup_border)
    } else {
        Some(theme.border)
    };
    grid.panel(Bounds::cells(x, y, w, rows), RADIUS, None, edge);
    if on {
        // Twice over, so the choice shows at a glance.
        let inner = Bounds::cells(x + 0.06, y + 0.03, w - 0.12, rows - 0.06);
        grid.panel(inner, RADIUS, None, edge);
    }
}

fn draw_card(grid: &mut Grid, rect: Rect, name: &str, (on, hovered): (bool, bool), theme: &Theme) {
    let (_, title, detail) = THEMES
        .iter()
        .find(|t| t.0 == name)
        .copied()
        .unwrap_or(THEMES[0]);
    if rect.h == CARD_HEIGHT {
        draw_theme_preview(grid, rect, name, (on, hovered), theme);
    }
    let label_y = rect.bottom() - 2;
    let x = f32::from(rect.x);
    let style = Style {
        bold: on,
        fg: if on { theme.accent } else { theme.text.fg },
        ..theme.text
    };
    grid.label(rect.x, label_y, title, style, rect.right());
    let quiet = Style {
        fg: theme.gutter.fg,
        ..theme.text
    };
    let at = x;
    let detail = if name == "auto" && usize::from(rect.w) < detail.len() {
        "Uses terminal"
    } else {
        detail
    };
    grid.label_at(
        at,
        rect.x,
        label_y + 1,
        detail,
        quiet,
        rect.right(),
        NOTE_SIZE,
    );
}

fn badge(grid: &mut Grid, x: f32, y: u16, word: &str, style: Style) {
    let dot = Bounds::cells(x, y as f32 + 0.36, 0.42, 0.28);
    grid.panel(dot, 14, Some(style.fg), None);
    let cell = x.ceil() as u16 + 1;
    grid.label_at(x + 1.0, cell, y, word, style, grid.width(), NOTE_SIZE);
}

/// One integration: a name, its state and a line about it, in a raised box.
fn draw_block(
    grid: &mut Grid,
    page: Rect,
    (top, measure): (u16, &dyn Measure),
    (name, word, color): (&str, &str, Rgb),
    detail: &str,
    stop: u16,
    theme: &Theme,
) {
    let surface = Bounds::cells(page.x as f32, top as f32 - 0.4, page.w as f32, 2.8);
    grid.panel(surface, RADIUS, Some(theme.popup), Some(theme.border));
    // A console cannot draw the raised panel. Use its surrounding
    // background consistently across name, badge and second line.
    let bg = if measure.in_cells() {
        theme.text.bg
    } else {
        theme.popup
    };
    let style = Style {
        fg: theme.heading,
        bold: true,
        bg,
        ..theme.text
    };
    // A dialog that ends partway down a row clears the remaining
    // letters to each cell's background. Keep the whole card under
    // those cells so no stripes of page show through the empty spaces.
    if !measure.in_cells() {
        grid.fill(
            Rect::new(page.x, top, page.w, 2),
            Style { bg, ..theme.text },
        );
    }
    let x = page.x + 2;
    let end = grid.label(x, top, name, style, page.right());
    let bold = Font {
        bold: true,
        ..Font::default()
    };
    let at = if measure.in_cells() {
        end as f32 + 1.0
    } else {
        x as f32 + measure.width(name, bold) + STATUS_GAP
    };
    // The badge is cut short of what the row's controls take, never run under them.
    let room = f32::from(stop.saturating_sub(at as u16 + 1));
    let word = if measure.in_cells() && measure.width(word, Font::default()) > room {
        word.strip_prefix("works like ").unwrap_or(word)
    } else {
        word
    };
    let word = crate::measures::elide(word, room, measure);
    badge(
        grid,
        at,
        top,
        &word,
        Style {
            fg: color,
            bg,
            ..theme.text
        },
    );
    let quiet = Style {
        fg: theme.popup_dim,
        bg,
        ..theme.text
    };
    // Small words, as what explains a setting is. Short of the button's place, and cut with
    // an ellipsis, not mid-word at its edge: `elide` measures words at their full size, so
    // it's given the room these take at theirs.
    let (inset, scale) = if measure.in_cells() {
        // A cell button uses only the first line. Its note has the
        // full second line at the terminal's own font size.
        (2, 1.0)
    } else {
        (BUTTON_WIDTH + 3, 100.0 / f32::from(NOTE_SIZE))
    };
    let room = page.right().saturating_sub(inset);
    let wide = f32::from(room.saturating_sub(x)) * scale;
    let detail = crate::measures::elide(detail, wide, measure);
    grid.label_at(f32::from(x), x, top + 1, &detail, quiet, room, NOTE_SIZE);
}

/// As many columns of `rect` as a button with these words takes, from its right end: the
/// place it's clicked stays `rect`, and the chip is no wider than its words need.
/// Words cut in their middle to fit `room` columns, as a path is, so both ends say what they
/// say: "Fetches marksman-linux…into ~/.local/bin".
fn cut_middle(words: &str, room: f32, measure: &dyn Measure, font: Font) -> String {
    if measure.width(words, font) <= room {
        return words.to_string();
    }
    let letters: Vec<char> = words.chars().collect();
    for kept in (0..letters.len()).rev() {
        let (head, tail) = (kept.div_ceil(2), kept / 2);
        let cut: String = letters[..head]
            .iter()
            .chain(['…'].iter())
            .chain(&letters[letters.len() - tail..])
            .collect();
        if measure.width(&cut, font) <= room {
            return cut;
        }
    }
    String::new()
}

/// Where the words at a language server's row's end end, between cells and in cells: Found,
/// what's being installed, a button's label, and the count on the list's heading. A button's
/// label stands there at rest and pointed at, `BUTTON_ROOM` in from the page's end where its
/// chip ends, so pointing at a row only adds the chip: centred in a chip of whole columns,
/// Install moved 26 px left and Copy Command 31 (the release review of 0.12.0, 42-settings-
/// needs). On cells, a column in, where a button's word has a column of its chip after it.
fn words_end(page: Rect, measure: &dyn Measure) -> (f32, u16) {
    let cell = page.right().saturating_sub(1);
    if measure.in_cells() {
        return (f32::from(cell), cell);
    }
    (f32::from(page.right()) - crate::measures::BUTTON_ROOM, cell)
}

fn button_place(rect: Rect, label: &str, measure: &dyn Measure) -> (u16, u16) {
    if measure.in_cells() {
        return (rect.x, rect.w);
    }
    let wide = crate::measures::button_width(label, measure).min(rect.w);
    (rect.right() - wide, wide)
}

fn draw_button(
    grid: &mut Grid,
    rect: Rect,
    label: &str,
    primary: bool,
    (hover, measure): (Option<(u16, u16)>, &dyn Measure),
    theme: &Theme,
) {
    let hovered = hover.is_some_and(|h| rect.contains(h.0, h.1));
    let fill = if primary {
        theme.button
    } else {
        theme.secondary(theme.popup, hovered)
    };
    let fg = if primary {
        theme.button_text
    } else {
        theme.text.fg
    };
    let style = Style { fg, ..theme.text };
    let (x, wide) = button_place(rect, label, measure);
    // As many of its letters as its width has cells: more would widen the chip past it,
    // which stood Copy Install Command on its card's edge.
    let held: String = label.chars().take(wide as usize).collect();
    let cells = format!("{held:^width$}", width = wide as usize);
    // On the card's title line, where its switches and every other button stand, not centred
    // between the title and the line under it, which aligned the words with neither.
    grid.large_button(x, rect.y, &cells, label, fill, style);
}

/// Rectangles in hundredths of the layout, including the file where present.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Miniature {
    pub panes: Vec<Rect>,
    pub file: Option<Rect>,
}
impl Miniature {
    pub fn draw(&self, grid: &mut Grid, x: f32, y: f32, style: Style) {
        let fallback = match (self.file.is_some(), self.panes.len()) {
            (true, 1) => "▉▏",
            (true, _) => "▉▤",
            _ => "⊞⊞",
        };
        grid.put_str(
            x as u16,
            (y + 0.499).floor() as u16,
            fallback,
            Style {
                painted: true,
                ..style
            },
            x as u16 + 2,
        );
        let mut tile = |r: &Rect, color| {
            let b = Bounds::cells(
                x + r.x as f32 * 0.034,
                y + 0.25 + r.y as f32 * 0.0056,
                (r.w as f32 * 0.034 - 0.18).max(0.10),
                (r.h as f32 * 0.0056 - 0.06).max(0.04),
            );
            grid.panel(b, 5, Some(color), None);
        };
        if let Some(file) = &self.file {
            let neutral = crate::theme::mix(style.bg, style.fg, 0.10);
            tile(&Rect::new(0, 0, 17, 100), neutral);
            tile(&Rect::new(17, 0, file.w - 17, 100), neutral);
        }
        for r in &self.panes {
            tile(r, crate::theme::mix(style.bg, style.fg, 0.82));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect {
        x: 33,
        y: 0,
        w: 120,
        h: 40,
    };

    fn page(section: Section) -> SettingsPage {
        SettingsPage {
            section,
            found: Found::default(),
            ..SettingsPage::new(Found::default())
        }
    }

    /// The settings as the page draws them, with nothing picked beyond the defaults.
    fn values() -> Values<'static> {
        Values {
            theme: "dark",
            row_height: "airy",
            interface_size: 100,
            font: Default::default(),
            side_pane: "right",

            keymap: "default",
            smooth_scroll: false,
            motion: false,
            minimap: false,
            view: EditorView::default(),
            inlay_hints: false,
            format_on_save: false,
            reading_width: false,
            cursor_blink: false,
            auto_save: "off",
            compass_summaries: "off",
            notify: false,
            default_agent: "auto",
            custom_agents: &[],
            picking: None,
        }
    }

    /// What's on the machine reaches the page as values (`Found`), which the app looks for
    /// and another client is sent: a server said to need a command to copy shows Copy where
    /// one that can be installed shows Install.
    #[test]
    fn what_was_found_reaches_the_page_as_values() {
        let mut found = Found {
            servers: vec![false; SERVERS.len()],
            plans: (SERVERS.iter())
                .map(|_| Plan::Run {
                    shell: "true".to_string(),
                    says: "Runs true".to_string(),
                })
                .collect(),
            ..Found::default()
        };
        found.plans[0] = Plan::Needs {
            says: "Needs the .NET SDK".to_string(),
            copy: Some("dotnet tool install x".to_string()),
        };
        let page = SettingsPage {
            section: Section::Editor,
            ..SettingsPage::new(found)
        };
        let controls: Vec<Control> = page.controls(AREA).into_iter().map(|(_, c)| c).collect();
        assert!(controls.contains(&Control::CopyServer(0)), "{controls:?}");
        assert!(
            controls.contains(&Control::InstallServer(1)),
            "{controls:?}"
        );
        assert!(
            !controls.contains(&Control::InstallServer(0)),
            "{controls:?}"
        );
    }

    #[test]
    fn layout_caption_has_a_row_clear_of_the_first_switch_divider() {
        for w in [48, 120] {
            let mut settings = page(Section::Appearance);
            settings.layouts = vec!["Code".into(), "Pair".into(), "Agents".into()];
            let spots = settings.controls(Rect { w, h: 64, ..AREA });
            let row = |target: Control| {
                spots
                    .iter()
                    .find(|(r, c)| *c == target && r.h > 0)
                    .unwrap()
                    .0
                    .y
            };
            let caption = row(Control::LayoutDefault(2)) + 1;
            assert_eq!(row(Control::SmoothScroll), caption + 2);
        }
    }

    #[test]
    fn shortcut_keycaps_leave_eight_pixels_above_and_below_the_keys() {
        use cellix_render::{FontMeasure, Rasterizer, Rgb, SoftwareRasterizer};
        let theme = Theme::default();
        let measure = FontMeasure::new(17, 50).with_type_row(36);
        let mut raster = SoftwareRasterizer::new(17, 50).unwrap().with_type_row(36);
        let mut settings = page(Section::Keyboard);
        let area = Rect::new(1, 0, 120, 1);
        for key in ["Ctrl+Shift+P", "Page Down", "Esc"] {
            settings.shortcuts = vec![Shortcut {
                name: "File: Save",
                command: cellix_input::Command::Save,
                keys: vec![key.to_owned()],
                user: false,
            }];
            let mut grid = Grid::new(123, 1, theme.text);
            grid.roomy = true;
            let shared = keys::sharing(&settings.shortcuts);
            settings.draw_shortcut(
                &mut grid,
                area,
                (0, 0, false),
                (None, &measure, &shared),
                &theme,
            );
            let image = raster.row(&grid, 0);
            let at = |x: usize, y: usize| {
                let i = (y * image.width + x) * 3;
                Rgb(image.rgb[i], image.rgb[i + 1], image.rgb[i + 2])
            };
            let (start, end) = SettingsPage::key_columns(area);
            let side = 17 * start as usize..17 * (end - 1) as usize;
            let inside: Vec<_> = (0..image.height)
                .filter(|y| side.clone().any(|x| at(x, *y) == theme.activity.bg))
                .collect();
            let ink: Vec<_> = (0..image.height)
                .filter(|y| {
                    side.clone()
                        .any(|x| at(x, *y).0 > theme.activity.bg.0.saturating_add(75))
                })
                .collect();
            let over = ink[0] as i32 - inside[0] as i32;
            let under = *inside.last().unwrap() as i32 - *ink.last().unwrap() as i32;
            assert!(
                over >= 8 && under >= 8,
                "{key} has {over} above, {under} below"
            );
        }
    }

    #[test]
    fn discovered_runners_only_gain_a_switch_once_added() {
        let area = Rect { h: 220, ..AREA };
        let mut settings = page(Section::Integrations);
        settings.runners = vec![
            ("claude-ds".into(), "claude"),
            ("codex-experimental".into(), "codex"),
        ];
        for scope in [None, Some(Scope::Machine)] {
            settings.scope = scope;
            let controls = settings.controls(area);
            assert!(
                !controls
                    .iter()
                    .any(|(_, c)| matches!(c,Control::ToggleAgent(key) if key.is_empty()))
            );
            for i in 0..2 {
                let (rect, _) = controls
                    .iter()
                    .find(|(_, c)| *c == Control::AddFound(i))
                    .unwrap();
                assert_eq!(
                    settings.control_at(area, rect.x, rect.y),
                    Some(Control::AddFound(i))
                );
            }
            assert!(
                controls
                    .iter()
                    .any(|(_, c)| *c == Control::ToggleAgent("claude".into()))
            );
        }
    }

    #[test]
    fn scoped_settings_keep_cards_above_the_status_bar_and_reach_agent_switches() {
        let mut settings = page(Section::Appearance);
        settings.scope = Some(Scope::Machine);
        let mut saw_agent = false;
        let mut saw_card = false;
        for top in 0..settings.found_rows().len() {
            settings.found_top = top;
            let area = Rect { h: 14, ..AREA };
            let page = SettingsPage::content(area);
            for (row, y) in settings.found_layout(page) {
                if matches!(row, Row::Block(_)) {
                    assert!(y + 3 <= page.bottom(), "{row:?} at {y} in {page:?}");
                    saw_card = true;
                }
            }
            for (rect, control) in settings.controls(area) {
                if matches!(control, Control::ToggleAgent(_)) {
                    assert_eq!(settings.control_at(area, rect.x, rect.y), Some(control));
                    saw_agent = true;
                }
            }
        }
        assert!(saw_agent && saw_card);
    }

    #[test]
    fn every_control_can_be_reached_by_both_mouse_and_keys() {
        // Tall enough for all of Appearance, whose last switch a short window scrolls to
        // including both font fields and all the switches below them.
        let area = Rect { h: 56, ..AREA };
        let mut settings = page(Section::Appearance);
        let spots = settings.controls(area);
        assert_eq!(spots[4].1, Control::Scope(Scope::Window));
        assert_eq!(spots[5].1, Control::Scope(Scope::Workspace));
        assert_eq!(spots[6].1, Control::Scope(Scope::Machine));
        assert_eq!(spots[7].1, Control::Theme("auto"));
        assert!(spots.iter().any(|(_, c)| *c == Control::Motion));
        for (rect, control) in &spots {
            assert_eq!(
                settings.control_at(area, rect.x, rect.y),
                Some(control.clone())
            );
        }
        for _ in 0..spots.len() {
            settings.step(area, 1);
        }
        assert_eq!(settings.focused(area), spots.last().map(|s| s.1.clone()));
        settings.step(area, 1);
        assert_eq!(
            settings.focused(area),
            Some(spots[0].1.clone()),
            "and it wraps"
        );
    }

    #[test]
    fn interface_size_wraps_and_scrolls_in_a_short_split() {
        let area = Rect::new(25, 1, 34, 17);
        let mut settings = page(Section::Appearance);
        let theme = Theme::default();
        for filtered in [false, true] {
            if filtered {
                settings.filter.set("zoom");
                settings.focus = None;
            } else {
                // Starting at the top, Tab must scroll both lines of sizes into view.
                for _ in 0..settings.controls(area).len() {
                    settings.step(area, 1);
                    if settings.focused(area) == Some(Control::InterfaceSize(200)) {
                        break;
                    }
                }
            }
            let mut grid = Grid::new(90, 22, theme.text);
            settings.draw(
                &mut grid,
                area,
                &values(),
                (None, &cellix_render::CellMeasure),
                &theme,
            );
            let mut lines = Vec::new();
            for (r, control) in settings.controls(area) {
                if let Control::InterfaceSize(size) = control {
                    assert!(
                        r.x >= area.x
                            && r.right() <= area.right()
                            && r.h == 1
                            && r.bottom() <= area.bottom()
                    );
                    assert!(grid.row_text(r.y).contains(&format!("{size}%")));
                    assert_eq!(settings.control_at(area, r.x, r.y), Some(control));
                    lines.push(r.y);
                }
            }
            assert_eq!(lines.len(), INTERFACE_SIZES.len());
            lines.dedup();
            assert_eq!(lines.len(), 2);
        }
    }

    #[test]
    fn nothing_overlaps_in_a_narrow_pane() {
        let narrow = Rect::new(0, 0, 60, 30);
        for (_, section) in SECTIONS {
            let spots = page(section).controls(narrow);
            for (i, (a, _)) in spots.iter().enumerate() {
                assert!(a.right() <= narrow.right(), "{a:?}");
                for (b, _) in &spots[i + 1..] {
                    let apart = a.right() <= b.x
                        || b.right() <= a.x
                        || a.bottom() <= b.y
                        || b.bottom() <= a.y;
                    assert!(apart, "{a:?} and {b:?}");
                }
            }
        }
    }

    #[test]
    fn the_agent_card_keeps_one_background_below_a_dialog() {
        let measure = cellix_render::FontMeasure::new(19, 56).with_type_row(36);
        let theme = Theme::default();
        let mut grid = Grid::new(120, 40, theme.text);
        let card = Rect::new(52, 18, 62, 2);
        draw_block(
            &mut grid,
            card,
            (18, &measure),
            ("Kiro CLI", "installed", theme.git_added),
            "kiro-cli",
            96,
            &theme,
        );
        for y in 18..20 {
            for x in card.x..card.right() {
                assert_eq!(grid.cell(x, y).style.bg, theme.popup, "at {x}, {y}");
            }
            assert_eq!(grid.cell(card.x - 1, y).style.bg, theme.text.bg);
        }
    }

    /// A card's button holds its words where there are pictures: Copy Install Command ran past
    /// a chip of twelve columns, its first and last letters outside it.
    #[test]
    fn a_cards_button_holds_its_words() {
        let settings = page(Section::Integrations);
        let measure = cellix_render::FontMeasure::new(17, 50).with_type_row(36);
        let theme = Theme::default();
        let values = Values {
            theme: "dark",
            row_height: "airy",
            interface_size: 100,
            font: Default::default(),
            side_pane: "right",

            keymap: "default",
            smooth_scroll: false,
            motion: false,
            minimap: false,
            view: EditorView::default(),
            inlay_hints: false,
            format_on_save: false,
            reading_width: false,
            cursor_blink: false,
            auto_save: "off",
            compass_summaries: "off",
            notify: false,
            default_agent: "auto",
            custom_agents: &[],
            picking: None,
        };
        let mut grid = Grid::new(AREA.w, AREA.h, theme.text);
        settings.draw(&mut grid, AREA, &values, (None, &measure), &theme);
        let label = "Copy Command";
        let unit = cellix_render::UNIT as f32;
        let middle = grid.paint.iter().find_map(|p| match p {
            cellix_render::Paint::Text {
                x,
                text,
                centred: true,
                ..
            } if text == label => Some(*x as f32 / unit),
            _ => None,
        });
        let middle = middle.expect("the button's words");
        let font = cellix_render::Font {
            size: 90,
            ..cellix_render::Font::default()
        };
        let half = measure.width(label, font) / 2.0;
        let chip = grid.paint.iter().find_map(|p| match p {
            cellix_render::Paint::Panel {
                bounds,
                fill: Some(_),
                ..
            } if bounds.h < cellix_render::UNIT
                && (bounds.x as f32) / unit <= middle
                && middle <= (bounds.x + bounds.w) as f32 / unit =>
            {
                Some((bounds.x as f32 / unit, (bounds.x + bounds.w) as f32 / unit))
            }
            _ => None,
        });
        let (left, right) = chip.expect("its chip");
        assert!(
            left <= middle - half,
            "its words start {left} before {}",
            middle - half
        );
        assert!(
            right >= middle + half,
            "and end {right} after {}",
            middle + half
        );
    }

    /// Integrations lists Kiro CLI with the other agents only where `kiro-cli` is installed,
    /// or where its hooks are there to remove, with what its button does there.
    #[test]
    fn kiro_cli_is_listed_where_it_is_installed() {
        let mut settings = page(Section::Integrations);
        let kiro = |s: &SettingsPage| {
            let blocks = s.blocks();
            let block = blocks.iter().find(|b| b.name == "Kiro CLI")?;
            let offered = s.controls(AREA).iter().any(|c| c.1 == Control::Kiro);
            assert!(offered, "its button is where a click lands");
            Some((block.state, block.action.as_ref().map(|a| a.0)))
        };
        assert_eq!(kiro(&settings), None, "not here: not listed");
        settings.found.kiro = true;
        assert_eq!(
            kiro(&settings),
            Some(("Hooks not installed", Some("Install")))
        );
        // After Gemini CLI, with the other agents.
        let names: Vec<&str> = settings.blocks().iter().map(|b| b.name).collect();
        let at = |name| names.iter().position(|n| *n == name).unwrap();
        assert_eq!(at("Kiro CLI"), at("Gemini CLI") + 1, "{names:?}");
        settings.found.kiro_installed = true;
        assert_eq!(kiro(&settings), Some(("Installed", Some("Remove"))));
        settings.found.kiro = false;
        assert_eq!(
            kiro(&settings),
            Some(("Installed", Some("Remove"))),
            "gone from the PATH, its hooks can still be removed"
        );
    }

    /// Integrations has its Default agent over the cards, four choices pressed where they're
    /// drawn, and scrolls whole where the window is short: with the row over them the last
    /// cards were cut off and couldn't be reached. Remote docs stay Claude Code's.
    #[test]
    fn the_default_agent_stands_over_every_card_and_the_page_scrolls() {
        let mut settings = page(Section::Integrations);
        settings.found.claude = true;
        settings.found.ghostty_keeps_cmd_d = Some(true);
        let blocks = settings.blocks();
        let remote = blocks.iter().find(|b| b.name == "Remote docs").unwrap();
        assert_eq!(
            remote.state,
            "Read through one of Claude Code's MCP servers"
        );
        let short = Rect { h: 24, ..AREA };
        let spots = settings.controls(short);
        let agents: Vec<_> = spots
            .iter()
            .filter(|(_, c)| matches!(c, Control::DefaultAgent(_)))
            .collect();
        assert_eq!(agents.len(), 4);
        for (rect, control) in &agents {
            assert!(rect.h > 0, "{control:?} in view at the top");
            assert_eq!(
                settings.control_at(short, rect.x, rect.y),
                Some(control.clone())
            );
        }
        let last = |s: &SettingsPage| {
            let spots = s.controls(short);
            spots
                .iter()
                .find(|(_, c)| *c == Control::AddAgent)
                .unwrap()
                .0
        };
        assert_eq!(
            last(&settings).h,
            0,
            "the page's last control is under the window's foot"
        );
        assert!(
            settings.scrolled(short).is_some(),
            "so the page has a thumb"
        );
        settings.scroll_by(100, short);
        let rect = last(&settings);
        assert!(rect.h > 0 && rect.bottom() <= short.bottom(), "{rect:?}");
        assert_eq!(
            settings.control_at(short, rect.x, rect.y),
            Some(Control::AddAgent)
        );
        // Scrolled, the Default agent is out of view, and no press lands on it.
        let spots = settings.controls(short);
        assert!(
            spots
                .iter()
                .filter(|(_, c)| matches!(c, Control::DefaultAgent(_)))
                .all(|(rect, _)| rect.h == 0)
        );
        // The keys bring it back.
        settings.focus = None;
        settings.step(short, 1);
        settings.step(short, 7); // four categories and three scopes
        assert!(matches!(
            settings.focused(short),
            Some(Control::DefaultAgent(_))
        ));
        assert_eq!(settings.top, 0);
    }

    /// With agents turned off, the Default agent row offers only the ones left on, and the
    /// person's runner follows the last of those: Codex and Gemini off, a runner's segment
    /// was placed after a full track of four and ran off the page's right edge.
    #[test]
    fn a_runner_follows_the_agents_left_on() {
        let mut settings = page(Section::Integrations);
        settings.disabled = vec!["codex".to_string(), "gemini".to_string()];
        settings.custom_agents = vec!["Claude Code (DeepSeek)".to_string()];
        let page = SettingsPage::content(AREA);
        let placed = |spots: &[(Rect, Control)], control: &Control| {
            spots
                .iter()
                .find(|(_, c)| c == control)
                .unwrap_or_else(|| panic!("{control:?} has no place"))
                .0
        };
        let check = |spots: &[(Rect, Control)]| {
            let auto = placed(spots, &Control::DefaultAgent("auto"));
            let claude = placed(spots, &Control::DefaultAgent("claude"));
            let runner = placed(spots, &Control::DefaultCustom(0));
            assert!(
                !spots
                    .iter()
                    .any(|(_, c)| matches!(c, Control::DefaultAgent("codex" | "gemini"))),
                "the agents turned off are offered nowhere"
            );
            assert!(auto.x < claude.x);
            assert_eq!(
                runner.x,
                claude.right(),
                "the runner follows the agents left on"
            );
            assert_eq!(
                runner.right(),
                page.right(),
                "and the row ends where the page's cards do"
            );
        };
        check(&settings.controls(AREA));
        // The filter's rows place it the same way.
        settings.filter = TextBox::new("default");
        check(&settings.controls(AREA));
    }

    /// The Your agents card's list has a heading over it: its first row followed the plugin
    /// cards with nothing over it, so it read at a glance as another copy of the Claude Code
    /// card.
    #[test]
    fn the_agents_list_has_its_own_heading() {
        let settings = page(Section::Integrations);
        let area = Rect { h: 60, ..AREA };
        let measure = cellix_render::FontMeasure::new(17, 50).with_type_row(36);
        let theme = Theme::default();
        let mut grid = Grid::new(area.w, area.h, theme.text);
        settings.draw(&mut grid, area, &values(), (None, &measure), &theme);
        let first = settings
            .controls(area)
            .iter()
            .find(|(_, c)| matches!(c, Control::ToggleAgent(_)))
            .expect("the list's first switch")
            .0;
        assert!(first.h > 0, "the list's first row is in view");
        let y = (0..area.h)
            .find(|y| grid.row_text(*y).contains("Your agents"))
            .expect("the heading over the list");
        assert_eq!(
            y + 4,
            first.y,
            "the heading leaves two rows of air over its list"
        );
        assert!(
            grid.row_text(y + 1).contains("Turn one off"),
            "and says what a switch does: {}",
            grid.row_text(y + 1)
        );
    }

    /// A card's action stands on its title line, where its switch and every other button
    /// stands, not centred between the title and the line under it, which aligned its words
    /// with neither.
    #[test]
    fn a_cards_button_stands_on_its_title_line() {
        let theme = Theme::default();
        let measure = cellix_render::FontMeasure::new(17, 50).with_type_row(36);
        let mut grid = Grid::new(AREA.w, AREA.h, theme.text);
        let rect = Rect::new(4, 10, 12, 2);
        draw_button(&mut grid, rect, "Install", true, (None, &measure), &theme);
        let unit = cellix_render::UNIT as f32;
        let chip = grid
            .paint
            .iter()
            .find_map(|p| match p {
                cellix_render::Paint::Panel {
                    bounds,
                    fill: Some(_),
                    ..
                } => Some((
                    bounds.x as f32 / unit,
                    bounds.y as f32 / unit,
                    (bounds.y + bounds.h) as f32 / unit,
                )),
                _ => None,
            })
            .expect("its chip");
        assert!(
            chip.1 >= 10.0 && chip.2 <= 11.0,
            "the chip stands inside the title's row: {chip:?}"
        );
    }

    /// The line between the Default agent and the cards stands halfway between the note's
    /// foot and the first card's surface, which reaches 0.4 of a row above its row.
    #[test]
    fn the_line_over_the_cards_stands_between_them() {
        let settings = page(Section::Integrations);
        let measure = cellix_render::FontMeasure::new(17, 50).with_type_row(36);
        let theme = Theme::default();
        let mut grid = Grid::new(AREA.w, AREA.h, theme.text);
        settings.draw(&mut grid, AREA, &values(), (None, &measure), &theme);
        let page = SettingsPage::content(AREA);
        let unit = cellix_render::UNIT as f32;
        let line = grid
            .paint
            .iter()
            .filter_map(|p| match p {
                cellix_render::Paint::Hairline { bounds, .. }
                    if (bounds.x as f32 / unit) == f32::from(page.x) =>
                {
                    Some(bounds.y as f32 / unit)
                }
                _ => None,
            })
            .find(|y| *y > f32::from(page.y + SUMMARY_ROW))
            .expect("the line over the cards");
        // The note's ink ends 0.28 of a row over its row's foot (510 against 524 px on the
        // retaken picture, rows 50 px apart); the first card's surface starts 0.4 of a row
        // over its row, `BLOCKS_ROW` down the page.
        let note_ink = f32::from(page.y) + f32::from(SUMMARY_ROW) + 2.0 - 0.28;
        let card = f32::from(page.y) + f32::from(BLOCKS_ROW) - 0.4;
        assert!(
            (line - (note_ink + card) / 2.0).abs() < 0.05,
            "the line stands {line}, not halfway between {note_ink} and {card}"
        );
    }

    /// A note the room can't hold ends with an ellipsis rather than mid-word: the cell tier
    /// cut the Default agent's at "Vali", where the pixel tier showed it whole.
    #[test]
    fn a_cut_note_ends_with_an_ellipsis() {
        let settings = page(Section::Integrations);
        let area = Rect { w: 80, ..AREA };
        let theme = Theme::default();
        let mut grid = Grid::new(area.w, area.h, theme.text);
        settings.draw(
            &mut grid,
            area,
            &values(),
            (None, &cellix_render::CellMeasure),
            &theme,
        );
        let at = (0..area.h)
            .find(|y| grid.row_text(*y).contains("Default agent"))
            .expect("the row");
        let page = SettingsPage::content(area);
        let note = grid.row_text(at + 1);
        let shown = note[page.x as usize..].trim_end();
        assert!(shown.ends_with('…'), "cut with an ellipsis: {shown:?}");
        let room = page.right().saturating_sub(default_agent_total(&[], &[])) - page.x - 1;
        assert!(
            shown.chars().count() <= room as usize,
            "{shown:?} fits in the {room} columns before the row's track"
        );
    }

    #[test]
    fn a_button_only_shows_when_it_has_something_to_do() {
        let mut settings = page(Section::Integrations);
        let free = |s: &SettingsPage| s.controls(AREA).iter().any(|c| c.1 == Control::Ghostty);
        assert!(!free(&settings), "not in other terminals");
        settings.found.ghostty_keeps_cmd_d = Some(true);
        assert!(free(&settings));
        settings.found.ghostty_keeps_cmd_d = Some(false);
        assert!(!free(&settings), "not once it's done");
    }

    #[test]
    fn the_browser_can_be_installed_from_integrations() {
        let mut settings = page(Section::Integrations);
        let offered = |s: &SettingsPage| {
            s.controls(AREA)
                .iter()
                .any(|c| c.1 == Control::InstallBrowser)
        };
        settings.found.browser = false;
        assert!(offered(&settings));
        settings.found.browser = true;
        assert!(!offered(&settings), "not once it's there");
    }

    #[test]
    fn every_listed_key_does_what_its_row_says() {
        let bindings = keys::Bindings::default();
        for shortcut in keys::shortcuts(&Default::default()) {
            for key in &shortcut.keys {
                let mut event = keys::parse(key).unwrap();
                // The numbered tabs' keys are the digit as a terminal reports it.
                if let (cellix_input::Command::ShowTab(n), cellix_input::Key::Char(_)) =
                    (shortcut.command, event.key)
                {
                    event.key = cellix_input::Key::Number(n);
                }
                assert_eq!(bindings.command(event), Some(shortcut.command), "{key}");
            }
        }
    }
}
