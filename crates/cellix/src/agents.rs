use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use cellix_agent::hook::PLAN_WAITING;
use cellix_agent::{AgentEvent, AgentState};
use std::time::Instant;

use cellix_render::{Bounds, Font, Grid, Icon, Measure, Paint, Rect, Rgb, Style};
use cellix_review::Worktree;

use crate::integrations;
use crate::theme::Theme;

pub use cellix_components::agents::{ACP, AGENTS, SHELL, display_name, likes};

const SECTION_SIZE: u8 = 80;
const DETAIL_SIZE: u8 = 85;
/// Room between a section's heading and how many are in it, in cells.
const COUNT_GAP: f32 = 0.6;
/// Room at a row's end for a turning or done mark, and between what's doing and how long ago.
const STATE_WIDTH: f32 = 2.0;
const AGO_GAP: f32 = 0.8;
/// How far the mark of the row a helper stands under reaches down into its own row, in rows:
/// its line bent round starts 8 px under that, where it ran into the mark's foot.
const ELBOW_TOP: f32 = 0.04;
/// How far short of a helper's mark that line ends, in columns, about 9 px.
const ELBOW_END: f32 = 0.55;
/// How strong the line is, toward the words' colour: about #45474a on the dark sheet, where
/// the sheet's own hairline, 1.3 to 1, could hardly be seen.
const ELBOW_SHARE: f32 = 0.21;
/// What a worktree's row says a click on it opens, once the pointer is on it.
const REVIEW: &str = "Review";
/// How tall the icon before that word is, in rows, and the room between the two, in cells.
const REVIEW_ICON: (f32, f32) = (0.6, 0.4);
/// Cells between that word and the count of changes after it.
const REVIEW_GAP: f32 = 1.0;
/// What the side pane is for, in the order it happens. With nothing listed the steps lead,
/// over Start; with agents listed they stand at the foot, under it. The first names Start,
/// which is true in both: "below" was wrong at the foot, and "above" there, twenty rows up
/// past the roles' own marks, pointed nowhere in particular.
const STEPS: [&str; 3] = [
    "Pick an agent under Start. It runs here.",
    "Click a file on the left to open it here.",
    "Ask in the agent, or comment on what you select.",
];
/// The same, docked beside a chat with the file above: two lines, and no explorer to
/// point at.
const DOCKED_STEPS: [&str; 2] = [
    "An agent you start runs here, under the file.",
    "Select text in the file to comment or ask it.",
];

/// Whether an agent offered speaks the Agent Client Protocol.
pub fn speaks_acp(offered: &Offered) -> bool {
    offered.like == ACP.1
}

/// The name of an agent's tab for the name its hooks give it: Gemini CLI's say "Gemini",
/// Copilot CLI's "Copilot", Cursor's "Cursor" and Kiro CLI's "Kiro".
pub fn tab_name(agent: &str) -> &str {
    match agent {
        "Gemini" => "Gemini CLI",
        "Copilot" => "Copilot CLI",
        "Cursor" => "Cursor CLI",
        "Kiro" => "Kiro CLI",
        other => other,
    }
}

/// The agent a running process is, by its command's name: one of `AGENTS` by its program, or
/// Kiro CLI's chat, which may run as a process of its own (`kiro-cli-chat`) under `kiro-cli`.
/// `lsof` cuts a name to nine letters, which leaves that one `kiro-cli-`.
pub fn named_by_command(command: &str) -> Option<&'static str> {
    let named = AGENTS.iter().find(|(_, program)| *program == command);
    named
        .map(|(name, _)| *name)
        .or_else(|| command.starts_with("kiro-cli-").then_some("Kiro CLI"))
}

/// What an agent's program is given before anything else it's started with: Kiro CLI's chat
/// is a command of its program, `kiro-cli chat`.
pub fn launch_args(program: &str) -> &'static [&'static str] {
    match program {
        "kiro-cli" => &["chat"],
        _ => &[],
    }
}

/// The program a Terminal tab runs: the user's shell, or on Windows PowerShell, which every
/// Windows has. There `SHELL` is unset, or a Unix path Git Bash left behind.
pub fn shell() -> String {
    shell_for(|name| std::env::var(name).ok(), cfg!(test))
}

/// The same, from `var`. A test's Terminal is always `/bin/sh`, never the person's own shell:
/// a test's zsh read its owner's startup files, one of which ran `gh completion`, which never
/// returned, and the whole gate hung on it.
pub fn shell_for(var: impl Fn(&str) -> Option<String>, testing: bool) -> String {
    if cfg!(windows) {
        "powershell.exe".to_string()
    } else if testing {
        "/bin/sh".to_string()
    } else {
        var("SHELL").unwrap_or_else(|| "sh".to_string())
    }
}

/// What opens a file or page in the system's own program for it. On Windows that isn't
/// `cmd /c start`, because cmd would read a link's `&` as the start of another command.
pub fn opener() -> Vec<String> {
    let argv: &[&str] = if cfg!(target_os = "macos") {
        &["open"]
    } else if cfg!(windows) {
        &["rundll32", "url.dll,FileProtocolHandler"]
    } else {
        &["xdg-open"]
    };
    argv.iter().map(|word| word.to_string()).collect()
}

/// The mark that stands for a kind of agent beside its name, as its tab has it, and the one
/// character the cell tier shows for it.
pub fn mark_of(kind: &str) -> (Icon, &'static str) {
    let icon = crate::dock::program_icon(display_name(kind), false, false);
    (icon, crate::toolbar::fallback(icon))
}

/// The program of an agent the panel calls `name`.
pub fn program_of(name: &str) -> Option<&'static str> {
    AGENTS.iter().find(|(n, _)| *n == name).map(|(_, p)| *p)
}

/// What gives an agent its first prompt as it starts, put after its program. The agent takes
/// it once it's ready: after what it asks first, such as whether to trust the folder, which
/// is the person's to answer and never Cellix's. After `--`, so a prompt that starts with a
/// `-`, as a list does, isn't read as an option. None for an agent Cellix doesn't know how to
/// tell: one added to `AGENTS` says here how it takes a prompt.
pub fn first_prompt(program: &str, prompt: &str) -> Option<Vec<String>> {
    match program {
        // Kiro CLI's chat takes its first question as its argument, `kiro-cli chat [INPUT]`.
        "claude" | "codex" | "kiro-cli" => Some(vec!["--".to_string(), prompt.to_string()]),
        "gemini" => Some(vec![format!("--prompt-interactive={prompt}")]),
        _ => None,
    }
}

/// What resumes an agent's own session, put after its program and what it's always given
/// (`launch_args`): the agents that can be told which session to pick up.
pub fn resume_args(name: &str, session: &str) -> Option<Vec<String>> {
    let words: &[&str] = match name {
        // Gemini CLI's `--resume` takes a session's id as well as `latest` or a number.
        "Claude Code" | "Copilot CLI" | "Cursor CLI" | "Gemini CLI" | "Gemini" => &["--resume"],
        "Codex" => &["resume"],
        "OpenCode" => &["--session"],
        // `kiro-cli chat --resume-id <id>`, which Kiro CLI prints as it exits.
        "Kiro CLI" => &["--resume-id"],
        _ => return None,
    };
    let mut args: Vec<String> = words.iter().map(|w| w.to_string()).collect();
    args.push(session.to_string());
    Some(args)
}

/// The mark an agent's rows carry, and its colour: the one its tab has in the side pane,
/// Cellix's own and never a vendor's logo. A terminal is its prompt.
pub fn mark(program: &str, theme: &Theme) -> (Icon, Rgb) {
    let shell = program == SHELL.1;
    let icon = crate::dock::program_icon(display_name(program), shell, false);
    (icon, crate::dock::icon_colour(icon, theme))
}

/// What a click in the panel lands on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hit {
    /// The command of an agent to start.
    Start(String),
    Worktree(PathBuf),
    /// An agent's row, by its session's id.
    Agent(String),
    /// A role's row, by its place in `roles`.
    Role(usize),
    /// The row that makes a new role.
    NewRole,
    /// The harness's row: setting one up, or managing the one approved.
    Harness,
    /// The box that says whether an agent started here gets a worktree of its own.
    OwnWorktree,
    /// Words to copy for a report: what Cellix looked for agents in, and where.
    Copy(String),
}

/// What the box under START says, and under it what that means.
pub const OWN_WORKTREE: &str = "Each in its own worktree";
const OWN_WORKTREE_NOTE: &str = "A branch of its own, merged back after review";

/// What the HARNESS group says of the project's approved harness.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Harness {
    /// The approved strategy's workflow, by its id; None for a single lead.
    pub workflow: Option<String>,
    pub paused: bool,
    /// The lead's provider, as the record names it.
    pub lead: Option<String>,
    pub revision: String,
}

/// What the row with no harness approved says, what its end says, and what's under it.
pub const SET_UP_HARNESS: &str = "Set up a harness";
const NO_HARNESS: &str = "none yet";
const HARNESS_NOTE: &str = "How the agents work here and finish tasks";
/// The button at the end of an approved harness's row.
pub const MANAGE: &str = "Manage";

/// A workflow in words: how many work, and as what.
pub fn workflow_words(id: Option<&str>) -> String {
    match id {
        None | Some("single-lead") => "Single lead".to_string(),
        Some("independent-review") => "Lead + reviewer".to_string(),
        Some("native-design") => "Lead + designer".to_string(),
        Some(other) => {
            let words = other.replace(['-', '_'], " ");
            let mut chars = words.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            })
        }
    }
}

/// What's under an approved harness's row: its lead, and the revision approved.
pub fn harness_note(harness: &Harness) -> String {
    let lead = harness.lead.as_deref().map_or("not chosen", |lead| {
        crate::ask::Cli::from_setting(lead).map_or(lead, |cli| cli.name())
    });
    let short: String = harness.revision.chars().take(12).collect();
    format!("Lead {lead} · revision {short}")
}

/// How much an agent wants the person, which is the order the list keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Urgency {
    NeedsYou,
    /// Finished while nobody was looking at it, until somebody does.
    Done,
    Working,
    Idle,
}

impl Urgency {
    const ALL: [Urgency; 4] = [Self::NeedsYou, Self::Done, Self::Working, Self::Idle];

    fn heading(self) -> &'static str {
        match self {
            Self::NeedsYou => "NEEDS YOU",
            Self::Done => "DONE",
            Self::Working => "WORKING",
            Self::Idle => "IDLE",
        }
    }
}

/// A two-row item's second row, quiet and small, from `x` to the trailing words' edge
/// `right`, drawn up toward its first row where there are pixels.
fn note_row(
    grid: &mut Grid,
    (x, right): (u16, u16),
    y: u16,
    note: &str,
    style: Style,
    measure: &dyn Measure,
) {
    let from = grid.painted_so_far();
    let fitted;
    let note = if measure.in_cells() {
        let compact = match note {
            HARNESS_NOTE => "How the agents work here",
            OWN_WORKTREE_NOTE => "Merge its branch after review",
            other => other,
        };
        fitted = crate::agent_task::fit(compact, f32::from(right.saturating_sub(x)), |text| {
            measure.width(text, Font::default())
        });
        &*fitted
    } else {
        note
    };
    grid.label_at(x as f32, x, y, note, style, right, DETAIL_SIZE);
    grid.lift_since(from, NOTE_LIFT);
}

/// What the end of the row saying no agent was found offers: a press copies it.
const COPY: &str = "copy";

/// `text` as it fits in `cells` at `font`: whole, or cut with a "…" where it ends.
fn fit(text: &str, cells: f32, measure: &dyn Measure, font: Font) -> String {
    if measure.width(text, font) <= cells {
        return text.to_string();
    }
    let mut kept: Vec<char> = text.chars().collect();
    while kept.pop().is_some() {
        let cut = format!("{}…", kept.iter().collect::<String>().trim_end());
        if measure.width(&cut, font) <= cells {
            return cut;
        }
    }
    "…".to_string()
}

/// One agent in the list: its program's mark, its name, how long since what it's doing
/// changed, and what that is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub icon: Icon,
    pub name: String,
    pub urgency: Urgency,
    /// When what it's doing last changed, if it ever said.
    pub since: Option<Instant>,
    /// What it's asking, on the row under it while it needs you.
    pub detail: String,
    /// Its own session's id, which a helper names as its parent.
    pub session: String,
    /// The agent that started it, by session id: its row stands under that one's, in that
    /// one's section, however it is itself. None for one the person started.
    pub parent: Option<String>,
    /// How full its context is and what its session has used, where its transcript says.
    pub usage: Option<crate::transcript::Usage>,
    /// What `detail` says is a warning, as where it meets another agent: said in the
    /// warning colour, not the quiet one.
    pub warn: bool,
    /// What its tab is called, its conversation's title or the name the person gave it,
    /// said quietly after `name`, which is the one other agents reach it by (#199). Empty
    /// where that's the name itself.
    pub title: String,
    pub family: Family,
}

/// How a row stands among a lead and its helpers (#250).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Family {
    /// The colour of the lead over it, on the line it hangs from: none under a heading, or
    /// under nothing.
    pub hangs: Option<u8>,
    /// Its own colour, where it's a lead with helpers and stands under none itself.
    pub leads: Option<u8>,
    /// Whether its helpers are folded away under it; none where it has none to fold.
    pub folded: Option<bool>,
    /// It's no agent but the quiet line over those whose starter isn't here (`ENDED_ROW`).
    pub heading: bool,
    /// Folded, and speaking for a helper that needs the person: what that one wants, read from
    /// its own words before its name goes before them (`as_shown`).
    pub asks: Option<cellix_components::want::Want>,
}

/// What the id of the line over an ended lead's helpers starts with.
pub const ENDED_ROW: &str = "ended:";

/// What that line offers at its end.
pub(crate) const PUT_UNDER: &str = "Put Under…";

/// Whether `row` is an agent nothing here is shown over: one the person started, or one whose
/// starter isn't here, which only a heading stands over.
pub fn on_its_own(row: &Row, rows: &[Row]) -> bool {
    !row.family.heading && parent_of(row, rows).is_none_or(|over| over.family.heading)
}

/// Every row under `row`, at any depth.
pub fn all_under<'a>(row: &Row, rows: &'a [Row]) -> Vec<&'a Row> {
    let mut found: Vec<&Row> = Vec::new();
    let mut over = vec![row.session.as_str()];
    while let Some(id) = over.pop() {
        for child in rows.iter().filter(|c| c.parent.as_deref() == Some(id)) {
            if child.session != row.session && !found.iter().any(|f| f.session == child.session) {
                over.push(&child.session);
                found.push(child);
            }
        }
    }
    found
}

/// The row as it's drawn: folded, a lead says the most urgent of what it and those under it
/// say, and whose words those are where it's one of theirs.
pub(crate) fn as_shown(row: &Row, rows: &[Row]) -> Row {
    let mut shown = row.clone();
    if row.family.folded == Some(true)
        && let Some(most) = all_under(row, rows).into_iter().min_by_key(|r| r.urgency)
        && most.urgency < row.urgency
    {
        shown.urgency = most.urgency;
        shown.warn = most.warn;
        shown.family.asks = (most.urgency == Urgency::NeedsYou).then(|| want_of(most));
        shown.detail = match most.detail.as_str() {
            _ if !most.tells() => String::new(),
            "" => most.name.clone(),
            said => format!("{}: {said}", most.name),
        };
    }
    shown
}

/// The most steps in a helper stands: one deeper stands at this step, under its own starter
/// still. In a list narrower than `NARROW_LIST` columns every helper stands one step in.
const STEPS_IN: u8 = 2;
const NARROW_LIST: u16 = 28;

/// How many steps in a row `depth` deep is drawn in a list `width` columns wide.
pub(crate) fn steps_in(depth: u8, width: u16) -> u8 {
    depth.min(if width < NARROW_LIST { 1 } else { STEPS_IN })
}

/// For each step over the row at `at` of a list drawn `steps` in, first to last, whether the
/// line at that step goes on under it to a row further down.
pub(crate) fn threads(steps: &[u8], at: usize) -> Vec<bool> {
    (1..=steps[at])
        .map(|step| {
            (steps[at + 1..].iter())
                .take_while(|s| **s >= step)
                .any(|s| *s == step)
        })
        .collect()
}

/// What hooks say that's no more than the state a row's mark already shows.
const PLAIN: [&str; 7] = [
    "",
    "Working",
    "Finished",
    "Ready",
    "Idle",
    "Waiting for you",
    "Ended",
];

impl Row {
    /// Whether it has something to say on the row under it: what it's asking, while it needs
    /// you, and otherwise what it says that's more than its state's own word, as a program's
    /// "Working · 40%".
    pub fn tells(&self) -> bool {
        self.urgency == Urgency::NeedsYou || !PLAIN.contains(&self.detail.as_str())
    }
}

/// The agent a row's agent was started by, where that one is in the list too.
pub fn parent_of<'a>(row: &Row, rows: &'a [Row]) -> Option<&'a Row> {
    let parent = row.parent.as_deref()?;
    rows.iter().find(|other| other.session == parent)
}

/// Whether a helper stands under the agent that started it: always, where that one is in the
/// list too, with its own state's mark at its row's end, as peek's header says it. Stood in a
/// section of its own whenever it was doing something else than its agent, a helper read as
/// one more agent, and the list no longer showed what started it (0.11.0's release review,
/// 172 to 174).
fn nested(row: &Row, rows: &[Row]) -> bool {
    parent_of(row, rows).is_some()
}

/// The section an agent and its helpers stand in: its own state's, or where a helper of it
/// needs the person, "NEEDS YOU", so what asks is never under a quieter heading. The line over
/// an ended lead's helpers is no agent and has no state: they stand where the one that wants
/// the person most would.
fn family_urgency(row: &Row, rows: &[Row]) -> Urgency {
    let under = all_under(row, rows);
    if row.family.heading {
        let most = under.iter().map(|r| r.urgency).min();
        most.unwrap_or(row.urgency)
    } else if under.iter().any(|r| r.urgency == Urgency::NeedsYou) {
        Urgency::NeedsYou
    } else {
        row.urgency
    }
}

/// The rows in the list's order: by urgency, the most first, and in the order they came
/// within that; each row's helpers straight under it, deeper by one, in the same order, so a
/// section holds agents and their helpers stand with them. Returns each row with how deep it
/// stands. Each is there once, however deep, but one folded away under its lead: only how far
/// in a row is drawn has an end (`steps_in`). Past a depth, rows were left out (codex-review
/// on #250).
pub fn ordered(rows: &[Row]) -> Vec<(&Row, u8)> {
    let mut seen = vec![false; rows.len()];
    let mut families: Vec<Vec<(&Row, u8)>> = Vec::new();
    // Those nothing stands over, then any the records have under one another in a ring.
    let tops = (0..rows.len()).filter(|i| !nested(&rows[*i], rows));
    for top in tops.chain(0..rows.len()) {
        let mut family = Vec::new();
        let mut next = vec![(top, 0u8, false)];
        while let Some((at, depth, hidden)) = next.pop() {
            if std::mem::replace(&mut seen[at], true) {
                continue;
            }
            let row = &rows[at];
            if !hidden {
                family.push((row, depth));
            }
            let hidden = hidden || row.family.folded == Some(true);
            let under = (0..rows.len()).rev();
            next.extend(
                under
                    .filter(|i| rows[*i].parent.as_deref() == Some(&row.session))
                    .map(|i| (i, depth.saturating_add(1), hidden)),
            );
        }
        if !family.is_empty() {
            families.push(family);
        }
    }
    families.sort_by_key(|family| family_urgency(family[0].0, rows));
    families.into_iter().flatten().collect()
}

/// The line at the top of an asking agent's pane, from who asks and what its news says it
/// asks: "Claude Code is asking to run cargo publish", "Codex is asking: Which port?". A red
/// dot on its tab didn't say the agent was waiting on the person (to-do 64).
pub fn asking_line(agent: &str, asked: &str) -> String {
    let asked = asked.trim();
    let generic = asked.is_empty()
        || asked == "Needs your attention"
        || asked.ends_with("needs you")
        || asked.ends_with("needs your permission")
        || asked.ends_with("needs your attention");
    if generic {
        return format!("{agent} is asking for your answer below");
    }
    // Claude Code's own words: "Claude needs your permission to use Bash".
    if let Some((_, rest)) = asked.split_once("needs your permission ") {
        return format!("{agent} is asking {rest}");
    }
    // Its news names it its own way ("Kiro asks to run …" for Kiro CLI): what follows "asks"
    // is what's asked.
    if let Some((_, question)) = asked.split_once(" asks:") {
        return format!("{agent} is asking:{question}");
    }
    if let Some((_, rest)) = asked.split_once(" asks ") {
        return format!("{agent} is asking {rest}");
    }
    format!("{agent} is asking: {asked}")
}

/// What an agent's row under USAGE says: how full its context is, and what its session took in
/// and gave out. "62% · 1.2M in · 84k out".
pub fn usage_words(usage: &crate::transcript::Usage) -> String {
    let flow = format!(
        "{} in · {} out",
        crate::transcript::tokens(usage.input),
        crate::transcript::tokens(usage.output)
    );
    match usage.percent() {
        Some(p) if p >= crate::transcript::WARN => format!("{p}%, compacts soon · {flow}"),
        Some(p) => format!("{p}% · {flow}"),
        None => flow,
    }
}

/// How long ago, as the list says it: under a minute, then minutes, hours and days.
pub fn ago(at: Instant) -> String {
    let seconds = at.elapsed().as_secs();
    match seconds {
        0..60 => "<1m".to_string(),
        60..3600 => format!("{}m", seconds / 60),
        3600..86_400 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86_400),
    }
}

/// A row or two of the panel.
enum Line {
    Section(&'static str),
    /// A section of agents, by how much they want the person, with how many are in it.
    Group(Urgency, usize),
    Gap,
    /// The note that takes the running list's place.
    Step(usize),
    /// An index into the rows in their order.
    Agent(usize),
    /// An index into `worktrees`.
    Tree(usize),
    /// An index into `installed`.
    Start(usize),
    /// A row with a line across its middle, between the terminal and the agents to start, as
    /// the + menu has; a blank row on cells, which have no hairline.
    Rule,
    /// Nothing to start but the terminal: every agent is off or uninstalled, and this says
    /// where to turn them on.
    NoneOn,
    /// No agent Cellix knows is on PATH: what it looked for and where, which a press copies.
    NoneFound,
    /// The login shell's PATH couldn't be read, so agents it alone has may be missing.
    ShellNote,
    /// An index into `roles`.
    Role(usize),
    /// The row that makes a new role, after the roles.
    NewRole,
    /// The harness: one to set up, or the one approved, to manage.
    Harness,
    /// Whether an agent started here gets a worktree of its own, ticked or not.
    OwnWorktree,
    /// How much of its context an agent has used and what its session took in and gave out,
    /// by its index in the rows' order.
    Usage(usize),
    /// What every agent listed here has used together: the project's.
    UsageTotal,
}

/// What the row that makes a role says.
pub const NEW_ROLE: &str = "New Role…";
/// How far a two-row item's second row is drawn up toward its first, in rows: halfway
/// between its own name and the next, "keeps the docs true" read as the next role's as easily
/// as its own (the review of the ROLES group, 1). About 22 px under its name, 44 over the next.
const NOTE_LIFT: f32 = 0.2;

/// An agent Cellix offers to start: one of `AGENTS`, or the person's own runner from the
/// `agents` setting, treated everywhere as the agent its `like` names (that one's marks,
/// flags and treatment). Cellix only ever runs the command; it never reads the runner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offered {
    /// What the panel and every list calls it: the built-in's name, or the name given.
    pub name: String,
    /// The command that runs it: a built-in's program, or the runner's command, a name on
    /// the PATH or a path.
    pub program: String,
    /// The program of `AGENTS` it works like: a built-in's own, a custom runner's `like`.
    /// Empty where the like isn't an agent Cellix knows, which is offered nowhere but
    /// Settings, which says what's wrong.
    pub like: String,
    /// One the person added, as against a built-in.
    pub custom: bool,
}

impl Offered {
    /// One of `AGENTS`, by its table row.
    pub fn built_in(name: &'static str, program: &'static str) -> Self {
        Self {
            name: name.to_string(),
            program: program.to_string(),
            like: program.to_string(),
            custom: false,
        }
    }
}

/// The program of the agent an `Offered` works like, for the parts keyed by program.
pub fn like_of(offered: &Offered) -> &str {
    if offered.like.is_empty() {
        &offered.program
    } else {
        &offered.like
    }
}

/// The Agents panel: who's running, who needs you, and where work is happening.
#[derive(Default)]
pub struct Agents {
    pub running: Vec<AgentEvent>,
    /// Where each lead's chevron was last drawn, and the lead's row's id.
    pub folds: std::cell::RefCell<Vec<(Rect, String)>>,
    pub worktrees: Vec<Worktree>,
    /// The worktrees being listed, off the main thread: each takes a `git status` of its own,
    /// and a repository with a hundred of them held the Agents tab for seconds as it opened.
    listing: Option<std::sync::mpsc::Receiver<Vec<Worktree>>>,
    /// The folder to list again once the listing under way ends: asked for meanwhile, as after
    /// a worktree is made or taken away, which the listing under way may have missed.
    again: Option<PathBuf>,
    /// The tabs Manage harness's Team opened, as the role's file name, the tab's serial and
    /// the agent it runs: what tells Team a role is open already.
    pub team_tabs: Vec<(String, u64, &'static str)>,
    /// Agents found running in this folder that haven't reported through a plugin.
    seen: Arc<Mutex<Vec<String>>>,
    /// The agents offered here, built-ins installed and the person's own runners, in order.
    installed: Vec<Offered>,
    /// Tests say which agents are installed, rather than whatever this machine has.
    #[cfg(test)]
    pretend: Option<Vec<&'static str>>,
    /// And what PATH and `shell_path::VAR` say, rather than this process's.
    #[cfg(test)]
    pretend_env: Option<(String, Option<String>)>,
    /// What looking for agents has to say beyond who's there: whether the login shell's PATH
    /// couldn't be read, and where no agent Cellix knows was found, where it looked.
    looked: Looked,
    /// When an agent here last finished its turn, until one starts working again.
    pub finished: Option<std::time::Instant>,
    /// Docked beside a chat: short how-to, and one row for each agent.
    pub docked: bool,
    /// When what each agent is doing last changed, by its session's id.
    pub since: std::collections::HashMap<String, Instant>,
    /// The roles START lists after the agents, as the + menu does, read as the panel opens.
    pub roles: Vec<crate::roles::Role>,
    /// The project's approved harness, read as the panel opens; None where there's none.
    pub harness: Option<Harness>,
    /// Agents that finished a turn nobody has looked at since, by their session's id.
    pub unseen: std::collections::HashSet<String>,
    /// What each session's workers are asking and haven't been answered, by session id: who
    /// asked, and what. Its agent needs the person while any of these waits.
    asking: std::collections::HashMap<String, Vec<(String, String)>>,
    /// Whether an agent started from the list gets a worktree and branch of its own, as the
    /// project says; None outside a repository, where there's no box to tick.
    pub own_worktree: Option<bool>,
}

/// Whether a process is still there.
#[cfg(unix)]
fn alive(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };
    // SAFETY: signal 0 sends nothing; it only asks whether the process exists. A process
    // that exists but isn't ours answers EPERM, which still means it's there.
    let sent = unsafe { libc::kill(pid, 0) };
    sent == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(not(unix))]
fn alive(_pid: u32) -> bool {
    true
}

/// Names of the agents whose working folder is `root`, from `lsof -Fcn` output.
fn agents_in(output: &str, root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut command = "";
    for line in output.lines() {
        if let Some(name) = line.strip_prefix('c') {
            command = name;
        } else if let Some(folder) = line.strip_prefix('n')
            && Path::new(folder).starts_with(root)
        {
            let named = named_by_command(command);
            found.push(named.map_or_else(|| command.to_string(), str::to_string));
        }
    }
    found
}

impl Agents {
    /// Squares news with what the session's workers are asking. One asking holds the session
    /// at "needs you" until that worker goes on, whatever the others finish meanwhile: a
    /// helper's tool finishing read as the question answered, and the agent showed working
    /// while its question waited. News of the whole session, as a prompt or the end of a
    /// turn, answers them all. Says whether the news is to be taken at all: word that a
    /// helper ended matters only if it was asking.
    pub fn settle(&mut self, event: &mut AgentEvent) -> bool {
        let asks = self.asking.entry(event.session.clone()).or_default();
        let mut take = true;
        match (&event.by, event.state) {
            (Some(by), AgentState::NeedsYou) => {
                asks.retain(|(who, _)| who != by);
                asks.push((by.clone(), event.detail.clone()));
            }
            (Some(by), _) => {
                let was = asks.len();
                asks.retain(|(who, _)| who != by);
                if event.detail == cellix_agent::hook::HELPER_ENDED {
                    take = asks.len() < was;
                    event.detail = "Working".to_string();
                }
                if let Some((_, asked)) = asks.last() {
                    event.state = AgentState::NeedsYou;
                    event.detail.clone_from(asked);
                }
            }
            // Asking, with no word of who, as Claude Code's notification six seconds after
            // its dialog shows: what the worker said it asks says more than its "Claude needs
            // your permission".
            (None, AgentState::NeedsYou) => {
                if let Some((_, asked)) = asks.last() {
                    event.detail.clone_from(asked);
                }
            }
            (None, _) => asks.clear(),
        }
        if asks.is_empty() {
            self.asking.remove(&event.session);
        }
        take
    }

    /// What the workers of `session` ask now, the newest last: who, and in what words.
    pub fn workers_ask(&self, session: &str) -> &[(String, String)] {
        self.asking.get(session).map_or(&[], Vec::as_slice)
    }

    pub fn update(&mut self, event: AgentEvent) {
        match event.state {
            AgentState::Working | AgentState::NeedsYou => self.finished = None,
            AgentState::Idle if event.detail == "Finished" => {
                self.finished = Some(std::time::Instant::now());
            }
            _ => {}
        }
        // One process at a time is one session: news under a new id, as after /clear,
        // replaces what the old one said.
        let same = |a: &AgentEvent| {
            a.session == event.session || (event.pid.is_some() && a.pid == event.pid)
        };
        // How long ago counts from when what it's doing last changed, not from each word.
        let before = self.running.iter().find(|a| same(a));
        let changed = before.is_none_or(|a| (a.state, &a.detail) != (event.state, &event.detail));
        if changed {
            self.since.insert(event.session.clone(), Instant::now());
        }
        match event.state {
            AgentState::Idle if event.detail == "Finished" => {
                self.unseen.insert(event.session.clone());
            }
            AgentState::Idle => {}
            AgentState::Working | AgentState::NeedsYou => {
                self.unseen.remove(&event.session);
            }
            AgentState::Ended => {
                self.unseen.remove(&event.session);
                self.since.remove(&event.session);
            }
        }
        self.running.retain(|a| !same(a));
        if event.state != AgentState::Ended {
            self.running.push(event);
        }
    }

    /// Which agent's plan is waiting, by its name.
    pub fn plan_author(&self) -> Option<&str> {
        let waiting = self.running.iter().rev().find(|a| a.detail == PLAN_WAITING);
        waiting.map(|a| a.agent.as_str())
    }

    /// The answer went back, so the agent is working again before any hook says so.
    pub fn plan_answered(&mut self) {
        let waiting = self.running.iter_mut().filter(|a| a.detail == PLAN_WAITING);
        for agent in waiting {
            agent.state = AgentState::Working;
            agent.detail = "Working".to_string();
        }
    }

    /// The agent working on this project outside the pane, if there is one. It hears about
    /// comments through its hooks, with its next prompt.
    pub fn outside(&self) -> Option<String> {
        // A program that only says how it is has no hooks to hand it a comment.
        let hooked = self.running.iter().find(|a| !crate::program::reported(a));
        let reporting = hooked.map(|a| a.agent.clone());
        reporting.or_else(|| self.silent().into_iter().next())
    }

    /// Lets go of agents whose process has gone without saying so, as when one is killed,
    /// and gives their sessions. Without a process to look at, an agent stays.
    pub fn prune(&mut self) -> Vec<String> {
        let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.running)
            .into_iter()
            .partition(|a| a.pid.is_some_and(|pid| !alive(pid)));
        self.running = kept;
        gone.into_iter().map(|a| a.session).collect()
    }

    /// How many agents' news says they're asking, with a tab here or not. What's counted for
    /// the person is `App::needing_you`, of agents with a tab here.
    #[cfg(test)]
    pub fn needing_you(&self) -> usize {
        let waiting = |a: &&AgentEvent| a.state == AgentState::NeedsYou;
        self.running.iter().filter(waiting).count()
    }

    /// Looks for agents running here, off the main thread: `lsof` can take a moment, and
    /// agents that came up without the plugin never tell Cellix they exist.
    pub fn scan(&self, root: &Path) {
        let seen = self.seen.clone();
        let root = root.to_path_buf();
        std::thread::spawn(move || {
            let output = std::process::Command::new("lsof")
                .args(["-a", "-d", "cwd", "-c", "claude", "-c", "codex"])
                .args(["-c", "gemini", "-c", "opencode", "-c", "copilot"])
                .args(["-c", "cursor-agent", "-c", "kiro-cli", "-Fcn"])
                .output();
            if let (Ok(output), Ok(mut seen)) = (output, seen.lock()) {
                *seen = agents_in(&String::from_utf8_lossy(&output.stdout), &root);
            }
        });
    }

    /// Lists `root`'s worktrees off the main thread, or once more after the listing under
    /// way; the list shown stays until the new one comes (`take_worktrees`).
    pub fn list_worktrees(&mut self, root: &Path) {
        if self.listing.is_some() {
            self.again = Some(root.to_path_buf());
            return;
        }
        let (send, heard) = crate::wake::channel();
        let root = root.to_path_buf();
        std::thread::spawn(move || {
            let _ = send.send(cellix_review::worktrees(&root));
        });
        self.listing = Some(heard);
    }

    /// Takes the worktrees a listing found, once it has; true when what's shown changed.
    pub fn take_worktrees(&mut self) -> bool {
        use std::sync::mpsc::TryRecvError;
        let Some(heard) = &self.listing else {
            return false;
        };
        let changed = match heard.try_recv() {
            Ok(found) => {
                let changed = found != self.worktrees;
                self.worktrees = found;
                changed
            }
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => false,
        };
        self.listing = None;
        if let Some(root) = self.again.take() {
            self.list_worktrees(&root);
        }
        changed
    }

    /// Whether worktrees are being listed, as a test waits on.
    #[cfg(test)]
    pub fn listing_worktrees(&self) -> bool {
        self.listing.is_some()
    }

    /// Waits for a listing under way to end and lets what it found go, so a test that sets
    /// the worktrees itself isn't overwritten by it.
    #[cfg(test)]
    pub fn settle_worktrees(&mut self) {
        self.again = None;
        if let Some(heard) = self.listing.take() {
            let _ = heard.recv();
        }
    }

    /// What the list shows that can change between events, as a number for the tick: those
    /// running, those found by looking, the worktrees and the agents installed.
    pub fn mark(&self) -> (usize, usize, usize, usize) {
        let seen = self.seen.lock().map_or(0, |s| s.len());
        let worktrees = self.worktrees.len();
        (self.running.len(), seen, worktrees, self.installed.len())
    }

    /// What a look at the folder found running, as a test has it.
    #[cfg(test)]
    pub fn found_by_looking(&self, names: &[&str]) {
        if let Ok(mut seen) = self.seen.lock() {
            *seen = names.iter().map(ToString::to_string).collect();
        }
    }

    /// Agents found running here that the plugin isn't reporting, by name. They hear about
    /// comments, and aren't in the list: there's nothing of theirs here to bring forward.
    fn silent(&self) -> Vec<String> {
        let seen = self.seen.lock().map(|s| s.clone()).unwrap_or_default();
        let hooked = self.running.iter().filter(|a| !crate::program::reported(a));
        seen.into_iter().skip(hooked.count()).collect()
    }

    /// The panel, top to bottom. Drawing and clicking share this. With nothing running, it
    /// says what this is for and how it goes; either way a way to start comes next.
    fn lines(&self, rows: &[Row]) -> Vec<Line> {
        // The pane's tab already says what this is.
        let mut lines = vec![Line::Gap];
        if rows.is_empty() {
            lines.push(Line::Section("HOW IT WORKS"));
            let steps = if self.docked {
                DOCKED_STEPS.len()
            } else {
                STEPS.len()
            };
            lines.extend((0..steps).map(Line::Step));
        }
        // Who wants the person most comes first, a section each with how many agents are in
        // it, and a section with nobody in it isn't there. A helper stands under its agent, in
        // that one's section, and isn't counted in it: "WORKING 2" over one agent and the
        // helper under it read as two agents at work.
        let order = ordered(rows);
        let mut sections = Vec::with_capacity(order.len());
        let mut current = Urgency::Idle;
        for (row, depth) in &order {
            if *depth == 0 {
                current = family_urgency(row, rows);
            }
            sections.push(current);
        }
        for urgency in Urgency::ALL {
            let section: Vec<usize> = (0..order.len())
                .filter(|at| sections[*at] == urgency)
                .collect();
            if section.is_empty() {
                continue;
            }
            if lines.len() > 1 {
                lines.push(Line::Gap);
            }
            let agents = (section.iter().filter(|at| on_its_own(order[**at].0, rows))).count();
            lines.push(Line::Group(urgency, agents));
            lines.extend(section.into_iter().map(Line::Agent));
        }
        // What each agent's context holds and its session has used, and the project's all
        // told, where their transcripts say: a quota or a compaction came as a surprise
        // (to-do 27). A press on one brings its tab forward, as its row above does.
        let used: Vec<usize> = (0..order.len())
            .filter(|at| on_its_own(order[*at].0, rows) && order[*at].0.usage.is_some())
            .collect();
        if !used.is_empty() {
            lines.push(Line::Gap);
            lines.push(Line::Section("USAGE"));
            let many = used.len() > 1;
            lines.extend(used.into_iter().map(Line::Usage));
            if many {
                lines.push(Line::UsageTotal);
            }
        }
        // How the agents here work comes first of what can be started: setting a harness up,
        // or the one approved, to manage.
        if !self.installed.is_empty() {
            lines.push(Line::Gap);
            lines.push(Line::Section("HARNESS"));
            lines.push(Line::Harness);
        }
        // Starting one comes before the worktrees, which can be a long list to scroll past.
        // In the + menu's order, one row each: the terminal first, which isn't an agent, then
        // a rule, then the agents.
        if !self.installed.is_empty() {
            lines.push(Line::Gap);
            lines.push(Line::Section("START"));
            let shell = |(_, offered): &(usize, &Offered)| offered.program == SHELL.1;
            let (terminal, agents): (Vec<_>, Vec<_>) =
                self.installed.iter().enumerate().partition(shell);
            lines.extend(terminal.iter().map(|(index, _)| Line::Start(*index)));
            if agents.is_empty() && self.looked.none_found.is_some() {
                lines.push(Line::NoneFound);
            } else if agents.is_empty() {
                lines.push(Line::NoneOn);
            } else {
                if !terminal.is_empty() {
                    lines.push(Line::Rule);
                }
                lines.extend(agents.iter().map(|(index, _)| Line::Start(*index)));
                // Whether what's started here works apart, under what it applies to,
                // apart from them by a rule: it is a choice, not one more thing to start.
                if self.own_worktree.is_some() {
                    lines.extend([Line::Rule, Line::OwnWorktree]);
                }
            }
            // Said where the agents are, not left to look like none are installed.
            if self.looked.shell_failed.is_some() {
                lines.push(Line::ShellNote);
            }
        }
        // Roles start agents too, so they come next, with where each lives, and a row that
        // makes one more.
        if !self.installed.is_empty() {
            lines.push(Line::Gap);
            lines.push(Line::Section("ROLES"));
            lines.extend((0..self.roles.len()).map(Line::Role));
            // Apart from the roles, as the + menu sets New Worktree… apart: it read as one more.
            lines.push(Line::Rule);
            lines.push(Line::NewRole);
        }
        if !self.worktrees.is_empty() {
            lines.push(Line::Gap);
            lines.push(Line::Section("WORKTREES"));
            lines.extend((0..self.worktrees.len()).map(Line::Tree));
        }
        // With agents listed, how it goes still stands at the foot, where it's found again:
        // with none it leads, above.
        if !rows.is_empty() {
            lines.push(Line::Gap);
            lines.push(Line::Section("HOW IT WORKS"));
            let steps = if self.docked {
                DOCKED_STEPS.len()
            } else {
                STEPS.len()
            };
            lines.extend((0..steps).map(Line::Step));
        }
        lines
    }

    /// The furthest the panel scrolls, in lines of it: where the last of them just fits in
    /// `height` rows.
    pub fn last_top(&self, height: u16, agents: &[Row]) -> usize {
        let lines = self.lines(agents);
        let order = ordered(agents);
        let mut room = height;
        let mut fit = 0;
        for line in lines.iter().rev() {
            let rows = self.height(line, &order, agents);
            if rows > room {
                break;
            }
            room -= rows;
            fit += 1;
        }
        lines.len() - fit
    }

    /// Whether (`x`, `y`) is on the chevron of the lead whose row is `id`, as last drawn.
    pub fn on_fold(&self, x: u16, y: u16, id: &str) -> bool {
        (self.folds.borrow().iter()).any(|(cells, of)| of == id && cells.contains(x, y))
    }

    /// What's at row `y`, with the first `scrolled` lines of the panel above its top.
    pub fn hit(&self, area: Rect, y: u16, scrolled: usize, agents: &[Row]) -> Option<Hit> {
        let mut top = area.y;
        let scrolled = scrolled.min(self.last_top(area.h, agents));
        let order = ordered(agents);
        for line in self.lines(agents).into_iter().skip(scrolled) {
            let rows = self.height(&line, &order, agents);
            if y >= top && y < top + rows {
                return match line {
                    Line::Start(index) => Some(Hit::Start(self.installed[index].program.clone())),
                    Line::Tree(index) => Some(Hit::Worktree(self.worktrees[index].path.clone())),
                    Line::Agent(at) | Line::Usage(at) => {
                        Some(Hit::Agent(order[at].0.session.clone()))
                    }
                    Line::Role(index) => Some(Hit::Role(index)),
                    Line::NewRole => Some(Hit::NewRole),
                    Line::Harness => Some(Hit::Harness),
                    Line::OwnWorktree => Some(Hit::OwnWorktree),
                    Line::NoneFound => {
                        let path = std::env::var("PATH").unwrap_or_default();
                        #[cfg(test)]
                        let path = (self.pretend_env.as_ref()).map_or(path, |(p, _)| p.clone());
                        Some(Hit::Copy(self.looked_for(&path)))
                    }
                    _ => None,
                };
            }
            top += rows;
        }
        None
    }

    fn height(&self, line: &Line, order: &[(&Row, u8)], rows: &[Row]) -> u16 {
        if self.docked {
            return 1;
        }
        match line {
            // What one that needs you is asking is on the row under it, and so is anything
            // else one says that's more than its state's own word.
            Line::Agent(at) if as_shown(order[*at].0, rows).tells() => 2,
            Line::Agent(_) => 1,
            // One worktree is just this folder, so it needs no second line to tell them apart.
            Line::Tree(_) if self.worktrees.len() > 1 => 2,
            // What a role is for, under its name, where it says.
            Line::Role(index) if !self.role_note(*index).is_empty() => 2,
            Line::Harness | Line::OwnWorktree => 2,
            Line::ShellNote => 2,
            _ => 1,
        }
    }

    /// Draws the panel with its first `scrolled` lines above the top.
    pub fn draw(
        &self,
        grid: &mut Grid,
        area: Rect,
        (scrolled, agents, edge): (usize, &[Row], f32),
        hover: Option<(u16, u16)>,
        (measure, theme): (&dyn Measure, &Theme),
    ) {
        grid.fill(area, theme.sidebar);
        // The band behind a pointed row, as far in from the sheet's line on both sides.
        let band = |row: Rect| crate::measures::band(row, edge, 0.055, measure);
        let end = crate::measures::row_end(area, edge, measure);
        let scrolled = scrolled.min(self.last_top(area.h, agents));
        let order = ordered(agents);
        // Whether any row shows a state at its end, so the rows keep that column's room.
        let states = agents.iter().any(|row| row.urgency != Urgency::Idle);
        let steps: Vec<u8> = (order.iter().map(|(_, depth)| steps_in(*depth, area.w))).collect();
        // Only this list's: Desktop's agents layout draws another beside it.
        (self.folds.borrow_mut()).retain(|(cells, _)| !area.contains(cells.x, cells.y));
        let dim = Style {
            fg: theme.gutter.fg,
            ..theme.sidebar
        };
        let side = area.x + 2;
        let mut y = area.y;
        for line in self.lines(agents).into_iter().skip(scrolled) {
            let rows = self.height(&line, &order, agents);
            if y + rows > area.bottom() {
                break;
            }
            let row = Rect::new(area.x, y, area.w, rows);
            let hovered = hover.is_some_and(|h| row.contains(h.0, h.1));
            match line {
                Line::Gap => {}
                Line::Section(text) => {
                    // Small, bold and quiet, as a section's heading is in every panel.
                    let heading = Style { bold: true, ..dim };
                    grid.label_at(
                        side as f32,
                        side,
                        y,
                        text,
                        heading,
                        area.right(),
                        SECTION_SIZE,
                    );
                }
                // Captions in the quiet colour, smaller, as a role's note is: in the rows'
                // white they read as more rows to press.
                Line::Step(index) if self.docked => {
                    let words = DOCKED_STEPS[index];
                    let right = area.right();
                    grid.label_at(side as f32, side, y, words, dim, right, DETAIL_SIZE);
                }
                Line::Step(index) => {
                    let number = (index + 1).to_string();
                    let at = side + 2;
                    grid.label_at(side as f32, side, y, &number, dim, at, DETAIL_SIZE);
                    let right = area.right();
                    let steps = if measure.in_cells() {
                        [
                            "Pick an agent under Start.",
                            "Click a file on the left.",
                            "Ask or comment on selected text.",
                        ]
                    } else {
                        STEPS
                    };
                    grid.label_at(at as f32, at, y, steps[index], dim, right, DETAIL_SIZE);
                }
                Line::Group(urgency, count) => {
                    // Small, bold and quiet, as a section's heading is in every panel, with
                    // how many are in it after it, plain.
                    let heading = Style { bold: true, ..dim };
                    let text = urgency.heading();
                    grid.label_at(
                        side as f32,
                        side,
                        y,
                        text,
                        heading,
                        area.right(),
                        SECTION_SIZE,
                    );
                    let font = Font {
                        bold: true,
                        size: SECTION_SIZE,
                        ..Font::default()
                    };
                    let after = side as f32 + measure.width(text, font) + COUNT_GAP;
                    let cell = side + text.chars().count() as u16 + 1;
                    let count = count.to_string();
                    grid.label_at(after, cell, y, &count, dim, area.right(), SECTION_SIZE);
                }
                Line::Agent(at) => {
                    use cellix_render::{RegionKind, region};
                    let start = grid.painted_so_far();
                    let (row, depth) = order[at];
                    if hovered {
                        let wash = band(Rect::new(area.x, y, area.w, 1));
                        grid.panel(wash, 18, Some(theme.row_hover), None);
                    }
                    // A helper stands under its agent while it's doing what that one does;
                    // doing something else, it stands in its own section and says who
                    // started it.
                    let from = parent_of(row, agents).filter(|_| depth == 0);
                    let from = from.map(|parent| parent.name.as_str());
                    let goes = threads(&steps, at);
                    let depth = steps[at];
                    let under = Family {
                        hangs: row.family.hangs,
                        ..Family::default()
                    };
                    let places = |step: u8| {
                        let cell = area.x + 2 + 2 * u16::from(step);
                        ((f32::from(cell) + 0.9, f32::from(cell + 2)), cell)
                    };
                    let look = (measure, theme);
                    paint_thread(
                        grid,
                        (y, rows),
                        &places,
                        (&goes, under),
                        look,
                        theme.sidebar,
                    );
                    let shown = as_shown(row, agents);
                    if row.family.heading {
                        draw_heading(grid, (area, y, end), &row.name, look);
                    } else {
                        if let Some(slot) = row.family.leads {
                            let x = f32::from(area.x) + 1.1;
                            lead_bar(grid, (x, area.x + 1), y, slot, look, theme.sidebar);
                        }
                        let count =
                            (row.family.folded == Some(true)).then(|| all_under(row, agents).len());
                        let at = (area, y, end, states);
                        let fold = draw_row(grid, at, (&shown, depth, from), count, look);
                        if let Some(cells) = fold {
                            self.folds.borrow_mut().push((cells, row.session.clone()));
                        }
                    }
                    grid.tag(
                        start,
                        RegionKind::ListRow,
                        band(Rect::new(area.x, y, area.w, 1)),
                        region::key(("agents", &row.session, &row.name)),
                        if hovered { region::HOVER } else { 0 },
                        Some(&row.name),
                    );
                    if rows > 1 {
                        let x = side + 2 + 2 * u16::from(depth);
                        let at = x as f32;
                        // Where it meets another agent is said in the warning colour, as the
                        // attention lines are.
                        let style = if shown.warn {
                            Style {
                                fg: theme.warning(),
                                ..dim
                            }
                        } else {
                            dim
                        };
                        let font = Font {
                            size: DETAIL_SIZE,
                            ..Font::default()
                        };
                        let room = f32::from(area.right()) - at;
                        let met = crate::clash::fit(&shown.detail, room, font, measure);
                        grid.label_at(
                            at,
                            x,
                            y + 1,
                            met.as_deref().unwrap_or(&shown.detail),
                            style,
                            area.right(),
                            DETAIL_SIZE,
                        );
                    }
                }
                Line::Tree(index) => {
                    if hovered {
                        let wash = band(row);
                        grid.panel(wash, 18, Some(theme.row_hover), None);
                    }
                    let row = (y, rows, hovered);
                    self.draw_worktree(grid, (area, end), row, index, (measure, theme));
                }
                Line::Start(index) => {
                    if hovered {
                        let wash = band(row);
                        grid.panel(wash, 18, Some(theme.row_hover), None);
                    }
                    // As the + menu has it: the program's own mark, its name, and what it
                    // runs at the end of its one row.
                    let offered = &self.installed[index];
                    let (icon, color) = mark(&offered.like, theme);
                    let fallback = crate::toolbar::fallback(icon);
                    grid.glyph(side as f32, y, icon, color, fallback, theme.sidebar);
                    // An ACP agent's command is a whole command line, which would push its
                    // name off the row: it says what it speaks instead.
                    let shown = if offered.program == SHELL.1 {
                        "shell"
                    } else if speaks_acp(offered) {
                        "ACP"
                    } else {
                        &offered.program
                    };
                    let right = area.right().saturating_sub(2);
                    let font = Font {
                        size: DETAIL_SIZE,
                        ..Font::default()
                    };
                    let wide = measure.width(shown, font).ceil() as u16;
                    let stop = right.saturating_sub(wide + 1).max(side + 3);
                    grid.label(side + 2, y, &offered.name, theme.sidebar, stop);
                    grid.label_right_at(end, right, y, shown, dim, DETAIL_SIZE);
                }
                Line::Role(index) => {
                    if hovered {
                        let wash = band(row);
                        grid.panel(wash, 18, Some(theme.row_hover), None);
                    }
                    self.draw_role(grid, (area, end), (y, rows), index, (measure, theme));
                }
                Line::Harness => {
                    if hovered {
                        let wash = band(row);
                        grid.panel(wash, 18, Some(theme.row_hover), None);
                    }
                    let row = (y, rows, hovered);
                    self.draw_harness(grid, (area, end), row, (measure, theme));
                }
                Line::OwnWorktree => {
                    if hovered {
                        let wash = band(row);
                        grid.panel(wash, 18, Some(theme.row_hover), None);
                    }
                    let on = self.own_worktree == Some(true);
                    self.draw_own_worktree(grid, area, (y, rows), on, (measure, theme));
                }
                Line::NewRole => {
                    if hovered {
                        let wash = band(row);
                        grid.panel(wash, 18, Some(theme.row_hover), None);
                    }
                    // Where a role's mark stands, a page's, quiet, and a + on cells, where a
                    // page is the tree's bullet; then what it does.
                    grid.glyph(side as f32, y, Icon::File, dim.fg, "+", theme.sidebar);
                    grid.label(side + 2, y, NEW_ROLE, theme.sidebar, area.right());
                }
                Line::NoneFound => {
                    if hovered {
                        let wash = band(row);
                        grid.panel(wash, 18, Some(theme.row_hover), None);
                    }
                    // What was looked for and where, in the notes' grey, as the fact the
                    // section has to tell; cut with a "…" where the rows' ends end, and
                    // "copy" at its end where Terminal's says "shell": a press copies it
                    // whole, for a report.
                    let path = self.looked.none_found.as_deref().unwrap_or_default();
                    let words = format!("No claude, codex or other agent in {path}");
                    let right = area.right().saturating_sub(2);
                    let font = Font {
                        size: DETAIL_SIZE,
                        ..Font::default()
                    };
                    let wide = measure.width(COPY, font).ceil() as u16;
                    let stop = right.saturating_sub(wide + 2).max(side + 3);
                    let room = f32::from(stop - side);
                    let words = if measure.in_cells() && room < 39.0 {
                        "No agents found on PATH".into()
                    } else {
                        words
                    };
                    let words = fit(&words, room, measure, Font::default());
                    grid.label(side, y, &words, dim, stop);
                    grid.label_right_at(end, right, y, COPY, dim, DETAIL_SIZE);
                }
                Line::ShellNote => {
                    // A warning, in the colour of what's changed, not an error's: agents
                    // may be missing. Its consequence under it, as close as a role's note.
                    let note = Style {
                        fg: theme.warning(),
                        ..theme.sidebar
                    };
                    let right = area.right().saturating_sub(2);
                    let (first, second) = crate::shell_path::NOTE
                        .split_once(": ")
                        .unwrap_or((crate::shell_path::NOTE, ""));
                    if rows > 1 {
                        grid.label_at(side as f32, side, y, first, note, right, DETAIL_SIZE);
                        let mut letters = second.chars();
                        let second: String = (letters.next().into_iter())
                            .flat_map(char::to_uppercase)
                            .chain(letters)
                            .collect();
                        let room = f32::from(right.saturating_sub(side));
                        let font = Font {
                            size: DETAIL_SIZE,
                            ..Font::default()
                        };
                        let words = [
                            second.as_str(),
                            "Agents from nvm may be missing",
                            "Some agents may be missing",
                        ]
                        .into_iter()
                        .find(|words| measure.width(words, font) <= room)
                        .unwrap_or("Agents may be missing");
                        note_row(grid, (side, right), y + 1, words, dim, measure);
                    } else {
                        let all = crate::shell_path::NOTE;
                        grid.label_at(side as f32, side, y, all, note, right, DETAIL_SIZE);
                    }
                }
                Line::NoneOn => {
                    // Small and quiet, as a hint is, naming where the switches are.
                    let hint = Style {
                        fg: crate::theme::mix(theme.gutter.fg, theme.sidebar.bg, 0.35),
                        ..theme.sidebar
                    };
                    grid.label(
                        side,
                        y,
                        "No agents turned on · Settings › Integrations",
                        hint,
                        area.right(),
                    );
                }
                Line::Usage(at) => {
                    if hovered {
                        let wash = band(Rect::new(area.x, y, area.w, 1));
                        grid.panel(wash, 18, Some(theme.row_hover), None);
                    }
                    let (row, _) = order[at];
                    let usage = row.usage.clone().unwrap_or_default();
                    let said = usage_words(&usage);
                    let colour = match usage.percent() {
                        Some(p) if p >= crate::transcript::FULL => theme.error,
                        Some(p) if p >= crate::transcript::WARN => theme.attention,
                        _ => dim.fg,
                    };
                    let quiet = Style { fg: colour, ..dim };
                    let right = area.right().saturating_sub(2);
                    let font = Font {
                        size: DETAIL_SIZE,
                        ..Font::default()
                    };
                    let wide = measure.width(&said, font).ceil() as u16;
                    let stop = right.saturating_sub(wide + 1).max(side + 3);
                    let fallback = crate::toolbar::fallback(row.icon);
                    let mark = crate::dock::icon_colour(row.icon, theme);
                    grid.glyph(side as f32, y, row.icon, mark, fallback, theme.sidebar);
                    grid.label(side + 2, y, &row.name, theme.sidebar, stop);
                    grid.label_right_at(end, right, y, &said, quiet, DETAIL_SIZE);
                }
                Line::UsageTotal => {
                    let (input, output) = (order.iter())
                        .filter(|(row, depth)| *depth == 0 && row.usage.is_some())
                        .filter_map(|(row, _)| row.usage.as_ref())
                        .fold((0, 0), |(i, o), u| (i + u.input, o + u.output));
                    let said = format!(
                        "{} in · {} out",
                        crate::transcript::tokens(input),
                        crate::transcript::tokens(output)
                    );
                    let right = area.right().saturating_sub(2);
                    grid.label(side + 2, y, "This project", dim, right);
                    grid.label_right_at(end, right, y, &said, dim, DETAIL_SIZE);
                }
                Line::Rule => {
                    // In the middle of its own row, from where the rows' marks start to where
                    // what stands at their ends ends, so nothing comes within 8 px of it: it
                    // stopped 6 px short of the rows (the release review of 0.12.0, 14).
                    let across = end - f32::from(side);
                    let rule = Bounds::cells(side as f32, y as f32 + 0.5, across, 0.0);
                    grid.hairline(rule, theme.border);
                }
            }
            // The pixel panel is behind the labels. On a console their
            // backgrounds are opaque, so change the sidebar ground last.
            if hovered && measure.in_cells() && self.hit(area, y, scrolled, agents).is_some() {
                grid.set_style(row, |mut style| {
                    if style.bg == theme.sidebar.bg {
                        style.bg = theme.row_hover;
                    }
                    style
                });
            }
            y += rows;
        }
    }

    /// The program of the agent a role names, or with none named the first installed, and
    /// whether it's installed here to start. None where it names one Cellix doesn't start.
    pub fn role_program(&self, role: &crate::roles::Role) -> (Option<&'static str>, bool) {
        // Roles are for the agents the role names, which are Cellix's own.
        let programs: Vec<&'static str> = self
            .installed
            .iter()
            .filter(|o| !o.custom)
            .filter_map(|o| {
                AGENTS
                    .iter()
                    .find(|(_, p)| *p == o.program)
                    .map(|(_, p)| *p)
            })
            .collect();
        let program = role.program(&AGENTS, &programs);
        let installed = program.is_some_and(|p| self.installed.iter().any(|o| o.program == p));
        (program, installed)
    }

    /// What a role's second row says: what it's for, after "not installed" where its agent
    /// isn't.
    fn role_note(&self, index: usize) -> String {
        let role = &self.roles[index];
        let (_, installed) = self.role_program(role);
        match (installed, role.description.is_empty()) {
            (true, _) => role.description.clone(),
            (false, true) => "not installed".to_string(),
            (false, false) => format!("not installed · {}", role.description),
        }
    }

    /// One role: its agent's mark, its name, where it lives at the row's end, and what it's
    /// for under them. One whose agent isn't installed is dimmed, mark and all, as the +
    /// menu has it.
    fn draw_role(
        &self,
        grid: &mut Grid,
        (area, end): (Rect, f32),
        (y, rows): (u16, u16),
        index: usize,
        (measure, theme): (&dyn Measure, &Theme),
    ) {
        let dim = Style {
            fg: theme.gutter.fg,
            ..theme.sidebar
        };
        let side = area.x + 2;
        let role = &self.roles[index];
        let (program, installed) = self.role_program(role);
        let (icon, color) = program.map_or((Icon::File, theme.disabled), |p| mark(p, theme));
        // One not installed is dimmed: its mark, its name and where it lives. What's under it
        // stays quiet but readable, as the + menu's "not installed" is, since it says why a
        // press does nothing: dimmed too, it was 2.6 to 1 on the light sheet.
        let (color, words, lives) = if installed {
            (color, theme.sidebar, dim)
        } else {
            let quiet = Style {
                fg: theme.disabled,
                ..theme.sidebar
            };
            (theme.disabled, quiet, quiet)
        };
        let fallback = crate::toolbar::fallback(icon);
        grid.glyph(side as f32, y, icon, color, fallback, theme.sidebar);
        let right = area.right().saturating_sub(2);
        let font = Font {
            size: DETAIL_SIZE,
            ..Font::default()
        };
        let place = role.source.word();
        let wide = measure.width(place, font).ceil() as u16;
        let stop = right.saturating_sub(wide + 1).max(side + 3);
        grid.label(side + 2, y, &role.name, words, stop);
        grid.label_right_at(end, right, y, place, lives, DETAIL_SIZE);
        if rows > 1 {
            let note = self.role_note(index);
            note_row(grid, (side + 2, right), y + 1, &note, dim, measure);
        }
    }

    /// The box that gives each agent started here a worktree of its own, where its mark would
    /// be, its words where an agent's name is, and what it means under them, quietly.
    fn draw_own_worktree(
        &self,
        grid: &mut Grid,
        area: Rect,
        (y, rows): (u16, u16),
        on: bool,
        (measure, theme): (&dyn Measure, &Theme),
    ) {
        let dim = Style {
            fg: theme.gutter.fg,
            ..theme.sidebar
        };
        let side = area.x + 2;
        let right = area.right().saturating_sub(2);
        let colour = if on { theme.accent } else { theme.gutter.fg };
        let shown = Style {
            fg: colour,
            painted: true,
            ..theme.sidebar
        };
        grid.put_str(side, y, if on { "☑" } else { "☐" }, shown, side + 1);
        if !measure.in_cells() {
            // A rounded box a mark's size, as a to-do's is, with a tick in it when it's on.
            let mark = 16.0 / 37.0;
            let top = y as f32 + (1.0 - mark) / 2.0;
            let size = 16.0 / 17.0;
            grid.panel(
                Bounds::cells(side as f32, top, size, mark),
                8,
                None,
                Some(colour),
            );
            if on {
                grid.paint.push(Paint::Icon {
                    bounds: Bounds::cells(side as f32, top, size, mark),
                    icon: Icon::Check,
                    color: colour,
                });
            }
        }
        grid.label(side + 2, y, OWN_WORKTREE, theme.sidebar, right);
        if rows > 1 {
            note_row(
                grid,
                (side + 2, right),
                y + 1,
                OWN_WORKTREE_NOTE,
                dim,
                measure,
            );
        }
    }

    /// The harness's row: with none approved, setting one up, "none yet" at its end; with one,
    /// its workflow in words, whether it runs, and a Manage button. What's under it says what
    /// a harness is, or who leads and the revision approved.
    fn draw_harness(
        &self,
        grid: &mut Grid,
        (area, end): (Rect, f32),
        (y, rows, hovered): (u16, u16, bool),
        (measure, theme): (&dyn Measure, &Theme),
    ) {
        let dim = Style {
            fg: theme.gutter.fg,
            ..theme.sidebar
        };
        let side = area.x + 2;
        let right = area.right().saturating_sub(2);
        let font = Font {
            size: DETAIL_SIZE,
            ..Font::default()
        };
        let fallback = crate::toolbar::fallback(Icon::Harness);
        grid.glyph(
            side as f32,
            y,
            Icon::Harness,
            theme.activity.fg,
            fallback,
            theme.sidebar,
        );
        let (title, note) = match &self.harness {
            None => {
                let wide = measure.width(NO_HARNESS, font).ceil() as u16;
                let stop = right.saturating_sub(wide + 1).max(side + 3);
                grid.label(side + 2, y, SET_UP_HARNESS, theme.sidebar, stop);
                grid.label_right_at(end, right, y, NO_HARNESS, dim, DETAIL_SIZE);
                return self.harness_note_row(grid, area, (y, rows), HARNESS_NOTE, dim, measure);
            }
            Some(harness) => (
                workflow_words(harness.workflow.as_deref()),
                harness_note(harness),
            ),
        };
        // The button at the row's end, a quiet one, lighter under the pointer, as every
        // button at the end of a row is.
        let cells = crate::measures::button_cells(MANAGE, measure);
        let wide = cells.chars().count() as u16;
        let x = right.saturating_sub(wide);
        let ground = if hovered {
            theme.row_hover
        } else {
            theme.sidebar.bg
        };
        let quiet = theme.quiet_button(ground);
        let fill = if hovered {
            theme.quiet_button(quiet)
        } else {
            quiet
        };
        let style = Style {
            fg: theme.sidebar.fg,
            bg: if measure.in_cells() {
                fill
            } else {
                theme.sidebar.bg
            },
            ..theme.sidebar
        };
        let from = grid.painted_so_far();
        grid.row_button((x, y), &cells, MANAGE, fill, style);
        grid.lift_since(from, crate::measures::row_button_foot_lift(measure));
        // Whether it runs, quiet, before the button.
        let state = match &self.harness {
            Some(h) if h.paused => "paused",
            _ => "running",
        };
        let state_end = x.saturating_sub(crate::measures::BUTTON_GAP);
        let state_wide = measure.width(state, font).ceil() as u16;
        grid.label_right_at(state_end as f32, state_end, y, state, dim, DETAIL_SIZE);
        let stop = state_end.saturating_sub(state_wide + 1).max(side + 3);
        grid.label(side + 2, y, &title, theme.sidebar, stop);
        self.harness_note_row(grid, area, (y, rows), &note, dim, measure);
    }

    /// The harness row's second line, quiet, under its words.
    fn harness_note_row(
        &self,
        grid: &mut Grid,
        area: Rect,
        (y, rows): (u16, u16),
        note: &str,
        dim: Style,
        measure: &dyn Measure,
    ) {
        if rows > 1 {
            let right = area.right().saturating_sub(2);
            note_row(grid, (area.x + 4, right), y + 1, note, dim, measure);
        }
    }

    /// One worktree: its branch, how much has changed in it, and under the pointer what a
    /// click on it opens, before that count.
    fn draw_worktree(
        &self,
        grid: &mut Grid,
        (area, row_end): (Rect, f32),
        (y, rows, hovered): (u16, u16, bool),
        index: usize,
        (measure, theme): (&dyn Measure, &Theme),
    ) {
        let dim = Style {
            fg: theme.gutter.fg,
            ..theme.sidebar
        };
        let side = area.x + 2;
        let worktree = &self.worktrees[index];
        let path = &worktree.path;
        let folder = path.file_name().map(|n| n.to_string_lossy().into_owned());
        let detached = worktree.branch == "detached";
        let title = if detached {
            folder.clone().unwrap_or_else(|| worktree.branch.clone())
        } else {
            worktree.branch.clone()
        };
        let right = area.right().saturating_sub(2);
        // Where what stands at the row's end starts, which the branch's name stops short of.
        let mut end = row_end;
        if worktree.changes > 0 {
            let count = format!("{} changed", worktree.changes);
            let badge = Style {
                fg: theme.git_modified,
                ..theme.sidebar
            };
            grid.label_right_at(row_end, right, y, &count, badge, DETAIL_SIZE);
            let font = Font {
                size: DETAIL_SIZE,
                ..Font::default()
            };
            end -= measure.width(&count, font) + REVIEW_GAP;
        }
        if hovered {
            let ground = theme.sidebar;
            let (tall, gap) = REVIEW_ICON;
            let words = end - measure.width(REVIEW, Font::default());
            let icon = words - gap - tall * 2.0;
            if icon > side as f32 + 4.0 {
                let top = y as f32 + (1.0 - tall) / 2.0;
                grid.paint.push(Paint::Icon {
                    bounds: Bounds::cells(icon, top, tall * 2.0, tall),
                    icon: Icon::Diff,
                    color: theme.sidebar.fg,
                });
                let cell = words.floor() as u16;
                let shown = Style {
                    painted: true,
                    ..ground
                };
                grid.put_str(cell.saturating_sub(2), y, "±", shown, cell);
                grid.label_at(words, cell, y, REVIEW, ground, right, 100);
                end = icon;
            }
        }
        let stop = (end.floor() as u16).saturating_sub(1).max(side);
        grid.label(side, y, &title, theme.sidebar, stop);
        if rows > 1 {
            let place = if detached {
                "Detached HEAD".to_string()
            } else {
                folder.unwrap_or_default()
            };
            let x = side as f32;
            grid.label_at(x, side, y + 1, &place, dim, area.right(), DETAIL_SIZE);
        }
    }

    /// Whether anyone has looked for what can be started yet.
    pub fn looked(&self) -> bool {
        !self.installed.is_empty()
    }

    /// Finds which agents can be started, which only changes when the panel opens: the
    /// built-ins installed here, and the person's own runners whose command is there, each
    /// with the agent its `like` names; the terminal last. `disabled` turns agents off,
    /// a built-in's by its command, a runner's by its name.
    pub fn look_for_agents(
        &mut self,
        added: &[crate::settings::CustomAgent],
        disabled: &[String],
        path: &std::ffi::OsString,
    ) {
        #[cfg(test)]
        let pretend_env = self.pretend_env.clone();
        let var = |name: &str| {
            #[cfg(test)]
            if let Some((path, said)) = &pretend_env {
                return match name {
                    "PATH" => Some(path.clone()),
                    crate::shell_path::VAR => said.clone(),
                    _ => None,
                };
            }
            std::env::var(name).ok()
        };
        #[cfg(test)]
        let pretend = self.pretend.clone();
        let found = |program: &str| {
            #[cfg(test)]
            if let Some(pretend) = &pretend {
                return pretend.contains(&program);
            }
            integrations::on_path(program, var)
        };
        let custom_found = |command: &str, like: &str| {
            // An ACP agent's command is a whole command line, `npx -y some-agent --acp`: its
            // first word is what must be there.
            let program = if like == ACP.1 {
                crate::acp::split_command(command)
                    .into_iter()
                    .next()
                    .unwrap_or_default()
            } else {
                command.to_string()
            };
            crate::ask::find(&program, path).is_some() || Path::new(&program).is_file()
        };
        let like_known = |like: &str| likes().any(|(_, program)| program == like);
        let off = |name: &str| disabled.iter().any(|d| d == name);
        self.installed = AGENTS
            .iter()
            .copied()
            .filter(|(_, program)| found(program) && !off(program))
            .map(|(name, program)| Offered::built_in(name, program))
            .chain(added.iter().filter_map(|agent| {
                let known = like_known(&agent.like)
                    && custom_found(&agent.command, &agent.like)
                    && !off(&agent.name);
                known.then(|| Offered {
                    name: if agent.name.is_empty() {
                        agent.command.clone()
                    } else {
                        agent.name.clone()
                    },
                    program: agent.command.clone(),
                    like: agent.like.clone(),
                    custom: true,
                })
            }))
            .chain([Offered::built_in(SHELL.0, SHELL.1)])
            .collect();
        // Where none Cellix knows is found, whether turned on or not, where it looked; and
        // whether the shell's PATH, which most have, was missing from it.
        let none = !AGENTS.iter().any(|(_, program)| found(program));
        let path = var("PATH").unwrap_or_default();
        let home = var("HOME");
        let said = var(crate::shell_path::VAR);
        self.looked = Looked {
            shell_failed: said
                .as_deref()
                .and_then(|s| s.strip_prefix(crate::shell_path::FAILED))
                .map(str::to_string),
            none_found: none.then(|| shown_path(&path, home.as_deref())),
        };
    }

    /// What a press on the row saying no agent was found copies: what Cellix looked for and
    /// where, whole, for a report.
    fn looked_for(&self, path: &str) -> String {
        let programs: Vec<&str> = AGENTS.iter().map(|(_, program)| *program).collect();
        let mut said = format!("Cellix looked for {} in PATH: {path}", programs.join(", "));
        if let Some(why) = &self.looked.shell_failed {
            said.push_str(&format!(". Your shell's PATH couldn't be read ({why})."));
        }
        said
    }

    /// The agents offered here, as last looked for, with the terminal last.
    pub fn installed_agents(&self) -> &[Offered] {
        &self.installed
    }

    /// Says what PATH and `shell_path::VAR` hold when agents are next looked for.
    #[cfg(test)]
    pub fn pretend_env(&mut self, path: &str, said: Option<&str>) {
        self.pretend_env = Some((path.to_string(), said.map(str::to_string)));
    }

    /// Says which agents count as installed from now on, whatever this machine has.
    #[cfg(test)]
    pub fn pretend_installed(&mut self, programs: &[&'static str]) {
        self.pretend = Some(programs.to_vec());
        self.look_for_agents(&[], &[], &std::ffi::OsString::new());
    }
}

/// What looking for agents found to say beyond who's there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Looked {
    /// The login shell's PATH couldn't be read, so agents it alone has are missing.
    shell_failed: Option<String>,
    /// No agent Cellix knows is on PATH: the PATH looked in.
    none_found: Option<String>,
}

/// PATH as a person reads it: the home folder as `~`.
fn shown_path(path: &str, home: Option<&str>) -> String {
    std::env::split_paths(path)
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| {
            let text = dir.display().to_string();
            match home
                .filter(|h| h.len() > 1)
                .and_then(|h| text.strip_prefix(h))
            {
                Some("") => "~".to_string(),
                Some(rest) if rest.starts_with('/') => format!("~{rest}"),
                _ => text,
            }
        })
        .collect::<Vec<_>>()
        .join(":")
}

/// One agent's row: its program's mark, its name, and at the row's end how long since what
/// it's doing changed and what that is: turning while it works, a chip while it needs you, a
/// green dot when it's done and nobody has looked, and nothing while it's idle. How long ago
/// stands in one column down the list, before room as wide as the "needs you" chip. A helper
/// stands two columns in for each agent over it, with a line bent round from that one's mark;
/// one in a section of its own says who started it, `from`. What stands at its end ends at
/// `row_end` (`row_end`).
fn draw_row(
    grid: &mut Grid,
    (area, y, row_end, states): (Rect, u16, f32, bool),
    (row, depth, from): (&Row, u8, Option<&str>),
    folded: Option<usize>,
    (measure, theme): (&dyn Measure, &Theme),
) -> Option<Rect> {
    let side = area.x + 2 + 2 * u16::from(depth);
    let color = crate::dock::icon_colour(row.icon, theme);
    // Any other program's square has its initial, the letter itself on cells.
    if let Some(letter) = crate::dock::initial(row.icon, &row.name) {
        let size = cellix_render::GLYPH;
        let bounds = Bounds::cells(
            side as f32 - cellix_render::GLYPH_LEAD,
            y as f32 + (1.0 - size) / 2.0,
            2.0,
            size,
        );
        crate::dock::paint_program_mark(
            grid,
            bounds,
            (row.icon, color, Some(letter)),
            theme.sidebar.bg,
        );
        let style = Style {
            painted: true,
            ..theme.sidebar
        };
        grid.put_str(
            side,
            y,
            letter.encode_utf8(&mut [0; 4]),
            style,
            grid.width(),
        );
    } else {
        grid.glyph(
            side as f32,
            y,
            row.icon,
            color,
            crate::toolbar::fallback(row.icon),
            theme.sidebar,
        );
    }
    let right = area.right().saturating_sub(2);
    // The state at the very end, and how long ago before it. Where there are pictures, its
    // ink ends where the row's end is, as the "needs you" chip does: the green dot ended
    // 11 px short of the chip, 36 px from the band under the pointer (m2).
    let size = crate::dock::MARK_SIZE;
    let square = size * crate::measures::rows_to_columns(measure) / measure.row_air();
    let at = |ink: f32| {
        if measure.in_cells() {
            right as f32 - STATE_WIDTH + 0.3
        } else {
            row_end - square * ink / 24.0
        }
    };
    match row.urgency {
        Urgency::Working => {
            // The ring's ink ends 1.4 of its square's 24 parts before the square does.
            grid.spinner(at(22.6), y, size, theme.accent, theme.sidebar);
        }
        Urgency::Done => {
            // A dot's ink is 12 of the 24, from the 6th.
            grid.dot(at(18.0), y, size, theme.git_added, theme.sidebar);
        }
        Urgency::NeedsYou | Urgency::Idle => {}
    }
    if row.urgency == Urgency::NeedsYou {
        let look = (measure, theme);
        draw_needs_you(grid, (row_end, y), want_of(row), look, theme.sidebar.bg);
    }
    // Every row keeps the chip's room for its state, an idle row's empty, so how long ago is
    // one column down the list: one kind of value to a column. At an idle row's end, its time
    // stood 139 px right of every other row's, in the column the states are in (the release
    // review of 0.12.0, m2-agents-urgency). Its letters keep the cells they had, before the
    // chip's own. Where no row shows a state, there's no such column, and the times end at
    // the row's end with every other row's last word: they stood 130 px short of it (#126,
    // 14-agents).
    let room = if states {
        chip_width(measure) + AGO_GAP
    } else {
        0.0
    };
    let end = row_end - room;
    let mut cells = f32::from(right) - room;
    let dim = Style {
        fg: theme.gutter.fg,
        ..theme.sidebar
    };
    if let Some(since) = row.since {
        let said = ago(since);
        let font = Font {
            size: DETAIL_SIZE,
            ..Font::default()
        };
        let wide = measure.width(&said, font);
        grid.label_right_at(end, cells.floor() as u16, y, &said, dim, DETAIL_SIZE);
        cells -= wide + AGO_GAP;
    }
    // A name is in the words' own colour, for a press on its row brings its tab forward: in
    // the quiet colour an idle one's read as the menus' "not installed", which does nothing.
    // How long ago is what's quiet. An agent doing something is bold; one idle, and a helper,
    // which stands under the agent it works for, aren't: a helper as bold as its agent read
    // as its equal (0.11.0's review of `next`, m2 and 172).
    let helper = depth > 0 || from.is_some();
    let name = Style {
        bold: row.urgency != Urgency::Idle && !helper,
        ..theme.sidebar
    };
    let stop = (cells.floor() as u16).max(side + 3);
    let text = crate::context::elide(&row.name, f32::from(stop - side - 2), measure);
    // On the line of the quieter words after it and of how long ago.
    let named = grid.painted_so_far();
    let mut after = grid.label(side + 2, y, &text, name, stop);
    grid.lift_since(named, crate::measures::rise_to(DETAIL_SIZE, measure));
    let bold = Font {
        bold: name.bold,
        ..Font::default()
    };
    let mut x = (side + 2) as f32 + measure.width(&text, bold) + HELPER_GAP;
    let mut fold = None;
    if row.family.folded.is_some() {
        let at = (x - 0.4, after);
        let (cells, next) = draw_fold(grid, at, y, (folded, stop), measure, dim);
        (x, after) = next;
        fold = Some(cells);
    }
    // After its name, quietly: what its tab is called, its conversation's title or the
    // name the person gave it, cut to the room there is and gone first in a narrow pane,
    // so the name stays whole (#199). A helper with no such title says it is one, under its
    // agent "helper", and in a section of its own who started it, as peek's header says.
    let said = match from {
        _ if !row.title.is_empty() => row.title.clone(),
        Some(parent) => format!("from {parent}"),
        None if depth > 0 => HELPER.to_string(),
        None => return fold,
    };
    if text != row.name {
        return fold;
    }
    let font = Font {
        size: DETAIL_SIZE,
        ..Font::default()
    };
    let room = f32::from(stop) - x;
    // As `elide_in` cuts, to the room or less: on cells a title cut to fit fills the room
    // exactly, and taking only what's narrower than it dropped every cut title there.
    let fits = |words: &str| measure.width(words, font) <= room;
    let shown = if fits(&said) {
        said
    } else if row.title.is_empty() {
        return fold;
    } else {
        // Cut where it's said in the smaller letters, and only where enough stays to read.
        let cut = cellix_components::measures::elide_in(&said, room, font, measure);
        if cut.chars().count() < TITLE_LEAST || !fits(&cut) {
            return fold;
        }
        cut
    };
    grid.label_at(x, after + 1, y, &shown, dim, stop, DETAIL_SIZE);
    fold
}

/// The fewest letters of an agent's title its row shows, its "…" among them: fewer read as
/// nothing, and it gives way whole (#199).
const TITLE_LEAST: usize = 6;

/// The lines a helper's row hangs from, on the `rows` rows from `y`: at its own step, down from
/// under its agent's mark and across to its own, and on down where another stands under the
/// same agent; at each step over that, down past it where that agent has more. `places` gives a
/// step's line's column and where it ends across, and its cell. In the lead's colour, or the
/// quiet one under a heading; "├", "└" and "│" on cells. Both lists of agents draw it so.
pub(crate) fn paint_thread(
    grid: &mut Grid,
    (y, rows): (u16, u16),
    places: &dyn Fn(u8) -> ((f32, f32), u16),
    (goes, family): (&[bool], Family),
    (measure, theme): (&dyn Measure, &Theme),
    ground: Style,
) {
    let line = match family.hangs {
        Some(slot) => theme.lead(slot),
        None => mix(theme.text.fg, ground.bg, ELBOW_SHARE),
    };
    for (i, on) in goes.iter().enumerate() {
        let own = i + 1 == goes.len();
        let ((from, to), cell) = places(i as u8);
        if measure.in_cells() {
            let style = Style { fg: line, ..ground };
            let mark = match (own, on) {
                (true, true) => "├",
                (true, false) => "└",
                (false, true) => "│",
                (false, false) => continue,
            };
            grid.put_str(cell, y, mark, style, cell + 1);
            for under in (y + 1..y + rows).filter(|_| *on) {
                grid.put_str(cell, under, "│", style, cell + 1);
            }
            continue;
        }
        if !own && !on {
            continue;
        }
        let top = f32::from(y) - ELBOW_TOP;
        let middle = f32::from(y) + 0.5;
        let foot = if *on { f32::from(y + rows) } else { middle };
        grid.hairline(Bounds::cells(from, top, 0.0, foot - top), line);
        if own {
            let across = (to - ELBOW_END - from).max(0.2);
            grid.hairline(Bounds::cells(from, middle, across, 0.0), line);
        }
    }
}

/// How wide a lead's bar is, of a column, and how much of its row it stands in. Counted in
/// pixels it was half as wide on a dense screen, and read as a tick, not as a colour.
const BAR_WIDTH: f32 = 0.28;
const BAR_TALL: f32 = 0.6;

/// The upright bar in a lead's colour at column `x` of row `y`: before the lead's own row, and
/// at the start of each of its helpers' tabs. "▎" in `cell` on cells.
pub(crate) fn lead_bar(
    grid: &mut Grid,
    (x, cell): (f32, u16),
    y: u16,
    slot: u8,
    (measure, theme): (&dyn Measure, &Theme),
    ground: Style,
) {
    let fg = theme.lead(slot);
    if measure.in_cells() {
        grid.put_str(cell, y, "▎", Style { fg, ..ground }, cell + 1);
        return;
    }
    // What's shorter than a row keeps the height it has on the terminal's own line, so a
    // taller row is asked for by as much more.
    let tall = BAR_TALL * measure.row_air();
    grid.paint.push(cellix_render::Paint::Panel {
        bounds: Bounds::cells(x, f32::from(y) + (1.0 - tall) / 2.0, BAR_WIDTH, tall),
        radius: 4,
        fill: Some(fg),
        border: None,
        shadow: false,
        dashed: false,
        inset: true,
    });
}

/// The chevron after a lead's name, pointing right with how many are under it while they're
/// folded away. Gives the cells a press on it finds, and where what follows stands.
pub(crate) fn draw_fold(
    grid: &mut Grid,
    (x, cell): (f32, u16),
    y: u16,
    (folded, stop): (Option<usize>, u16),
    measure: &dyn Measure,
    dim: Style,
) -> (Rect, (f32, u16)) {
    let (icon, fallback) = if folded.is_some() {
        (Icon::ChevronRight, "▸")
    } else {
        (Icon::ChevronDown, "▾")
    };
    // Its letter stands a column after the name's own cells: from where it's painted, it took
    // the place of one of the name's letters, and on cells it read as its last.
    let letter = cell + 1;
    let at = if measure.in_cells() {
        f32::from(letter)
    } else {
        x
    };
    if letter < stop {
        let painted = Style {
            painted: !measure.in_cells(),
            ..dim
        };
        grid.put_str(letter, y, fallback, painted, stop);
    }
    if !measure.in_cells() && at.ceil() as u16 + 2 <= stop {
        let size = cellix_render::SMALL_GLYPH;
        grid.paint.push(cellix_render::Paint::Icon {
            bounds: Bounds::cells(at, f32::from(y) + (1.0 - size) / 2.0, 2.0, size),
            icon,
            color: dim.fg,
        });
    }
    let press = Rect::new((at.floor() as u16).saturating_sub(1), y, 4, 1);
    let (mut next, mut next_cell) = (at + 2.2, letter + 2);
    if let Some(count) = folded {
        let said = count.to_string();
        let font = Font {
            size: DETAIL_SIZE,
            ..Font::default()
        };
        if measure.in_cells() {
            next = f32::from(next_cell);
        }
        next_cell = grid.label_at(next, next_cell, y, &said, dim, stop, DETAIL_SIZE) + 1;
        next += measure.width(&said, font) + HELPER_GAP;
    }
    (press, (next, next_cell))
}

/// The quiet line over an ended lead's helpers, with what it offers at its end where there's
/// room for both.
fn draw_heading(
    grid: &mut Grid,
    (area, y, end): (Rect, u16, f32),
    name: &str,
    (measure, theme): (&dyn Measure, &Theme),
) {
    let dim = Style {
        fg: theme.gutter.fg,
        ..theme.sidebar
    };
    let accent = Style {
        fg: theme.accent,
        ..theme.sidebar
    };
    let font = Font {
        size: DETAIL_SIZE,
        ..Font::default()
    };
    let side = area.x + 2;
    let offer = measure.width(PUT_UNDER, font);
    let room = end - f32::from(side);
    let both = measure.width(name, font) + offer + 2.0 <= room;
    let stop = if both { end - offer - 1.0 } else { end };
    let said = cellix_components::measures::elide_in(name, stop - f32::from(side), font, measure);
    grid.label_at(
        f32::from(side),
        side,
        y,
        &said,
        dim,
        stop.ceil() as u16,
        DETAIL_SIZE,
    );
    if both {
        grid.label_right_at(end, end.floor() as u16, y, PUT_UNDER, accent, DETAIL_SIZE);
    }
}

/// The word after a helper's name, and the room before it, in cells.
pub(crate) const HELPER: &str = "helper";
pub(crate) const HELPER_GAP: f32 = 1.0;

/// What an agent that needs the person wants: an answer where it asks a question ("Claude
/// asks: ..."), an approval otherwise; the pill a notification of it wears (#154).
pub(crate) fn want_of(row: &Row) -> cellix_components::want::Want {
    use cellix_components::want::Want;
    (row.family.asks).unwrap_or_else(|| match row.detail.find(" asks: ") {
        Some(at) if at <= 24 => Want::Question,
        _ => Want::Approval,
    })
}

/// How wide the pill that says an agent needs the person is, in columns: a notification's.
fn chip_width(measure: &dyn Measure) -> f32 {
    crate::above::want_pill_at(measure, 0.0, cellix_components::want::Want::Approval).width()
}

/// How wide that pill is at a row's end, saying what `want` does. On cells it's what it says,
/// so it ends where the row's other words do: a notification's stands from the left of the
/// longest verb's room, and "ASKS" from there ended three cells short.
pub(crate) fn said_width(want: cellix_components::want::Want, measure: &dyn Measure) -> f32 {
    if measure.in_cells() {
        crate::above::said_pill(measure, 0.0, want).said_cells()
    } else {
        chip_width(measure)
    }
}

/// The pill that says what an agent needs of the person, at the end of its row: the one a
/// notification of it has, with its shape, its verb and the approval amber.
pub(crate) fn draw_needs_you(
    grid: &mut Grid,
    (end, y): (f32, u16),
    want: cellix_components::want::Want,
    (measure, theme): (&dyn Measure, &Theme),
    ground: Rgb,
) {
    let left = end - said_width(want, measure);
    crate::above::said_pill(measure, left, want).draw(grid, y, theme, ground);
}

/// `color` over `ground` at `share` of its strength.
fn mix(color: Rgb, ground: Rgb, share: f32) -> Rgb {
    let one = |a: u8, b: u8| (f32::from(a) * share + f32::from(b) * (1.0 - share)).round() as u8;
    Rgb(
        one(color.0, ground.0),
        one(color.1, ground.1),
        one(color.2, ground.2),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A helper's line goes on past it only where another hangs from the same step, and a
    /// deeper one keeps the step over it going; steps stop at two, and at one in a narrow list.
    #[test]
    fn a_helpers_line_goes_on_only_to_the_next_one() {
        let steps = [0, 1, 2, 2, 1, 0, 1];
        assert_eq!(threads(&steps, 0), Vec::<bool>::new());
        assert_eq!(threads(&steps, 1), [true]);
        assert_eq!(threads(&steps, 2), [true, true]);
        assert_eq!(threads(&steps, 3), [true, false]);
        assert_eq!(
            threads(&steps, 4),
            [false],
            "the next lead's helper isn't its"
        );
        assert_eq!(threads(&steps, 6), [false]);
        assert_eq!([0, 1, 2, 3].map(|d| steps_in(d, 40)), [0, 1, 2, 2]);
        assert_eq!([0, 1, 2, 3].map(|d| steps_in(d, 24)), [0, 1, 1, 1]);
    }

    #[test]
    fn the_asking_line_says_what_is_asked() {
        assert_eq!(
            asking_line("Claude Code", "Claude Code asks to run cargo publish"),
            "Claude Code is asking to run cargo publish"
        );
        assert_eq!(
            asking_line("Codex", "Codex asks: Which port?"),
            "Codex is asking: Which port?"
        );
        assert_eq!(
            asking_line("Kiro CLI", "Kiro asks to run cargo publish"),
            "Kiro CLI is asking to run cargo publish"
        );
        assert_eq!(
            asking_line("Claude Code", "Allow sqlx migrate run?"),
            "Claude Code is asking: Allow sqlx migrate run?"
        );
        assert_eq!(
            asking_line("Claude Code", "Claude needs your permission to use Bash"),
            "Claude Code is asking to use Bash"
        );
        assert_eq!(
            asking_line("Claude Code", "Claude Code needs your permission"),
            "Claude Code is asking for your answer below"
        );
    }

    const OUTPUT: &str = "p1\ncclaude\nfcwd\nn/work/project\n\
p2\ncclaude\nfcwd\nn/work/other\n\
p3\nccodex\nfcwd\nn/work/project/sub\n";

    #[test]
    fn only_agents_in_this_folder_count() {
        let found = agents_in(OUTPUT, Path::new("/work/project"));
        assert_eq!(found, ["Claude Code", "Codex"]);
    }

    /// Kiro CLI is known by its command, and by its chat's own process, which `lsof` cuts to
    /// nine letters; it starts as `kiro-cli chat` and resumes a session by its id after that,
    /// as Kiro CLI says to as it exits; its hooks' "Kiro" is its tab's "Kiro CLI".
    #[test]
    fn kiro_cli_is_known_by_its_command_and_resumes_its_chat_by_id() {
        for command in ["kiro-cli", "kiro-cli-chat", "kiro-cli-"] {
            assert_eq!(named_by_command(command), Some("Kiro CLI"), "{command}");
        }
        assert_eq!(named_by_command("kiro"), None);
        let lsof = "p4\nckiro-cli-\nfcwd\nn/work/project\n";
        assert_eq!(agents_in(lsof, Path::new("/work/project")), ["Kiro CLI"]);
        assert_eq!(launch_args("kiro-cli"), ["chat"]);
        assert!(launch_args("claude").is_empty());
        assert_eq!(
            resume_args("Kiro CLI", "f2946a26"),
            Some(vec!["--resume-id".to_string(), "f2946a26".to_string()])
        );
        assert_eq!(tab_name("Kiro"), "Kiro CLI");
        assert_eq!(display_name("kiro-cli"), "Kiro CLI");
    }

    #[test]
    fn plain_console_agents_highlight_the_pointed_row() {
        let agents = Agents {
            installed: vec![Offered::built_in("Codex", "codex")],
            ..Agents::default()
        };
        let area = Rect::new(0, 0, 40, 36);
        let theme = Theme::default();
        let mut grid = Grid::new(area.w, area.h, theme.sidebar);
        let y = (0..area.h)
            .find(|y| matches!(agents.hit(area, *y, 0, &[]), Some(Hit::Start(_))))
            .unwrap();
        agents.draw(
            &mut grid,
            area,
            (0, &[], 0.0),
            Some((4, y)),
            (&cellix_render::CellMeasure, &theme),
        );
        assert!(grid.row_text(y).contains("Codex"));
        assert_eq!(grid.cell(4, y).style.bg, theme.row_hover);
        assert_eq!(grid.cell(4, y - 1).style.bg, theme.sidebar.bg);
    }

    #[test]
    fn a_click_finds_the_agent_to_start_below_the_worktrees() {
        let agents = Agents {
            installed: vec![Offered::built_in("Codex", "codex")],
            worktrees: vec![Worktree {
                path: PathBuf::from("/work"),
                branch: "main".to_string(),
                changes: 0,
            }],
            ..Agents::default()
        };
        let area = Rect::new(0, 0, 30, 40);
        let at = |hit: &Hit| (0..40).find(|y| agents.hit(area, *y, 0, &[]).as_ref() == Some(hit));
        let start = at(&Hit::Start("codex".to_string())).unwrap();
        let tree = at(&Hit::Worktree(PathBuf::from("/work"))).unwrap();
        assert!(
            start < tree,
            "with nothing running, starting one comes first"
        );
        assert_eq!(agents.hit(area, 0, 0, &[]), None, "the title does nothing");
    }

    #[test]
    fn starting_an_agent_stays_in_reach_beside_many_worktrees() {
        let agents = Agents {
            installed: vec![
                Offered::built_in("Claude Code", "claude"),
                Offered::built_in(SHELL.0, SHELL.1),
            ],
            worktrees: (0..11)
                .map(|i| Worktree {
                    path: PathBuf::from(format!("/work/tree-{i}")),
                    branch: format!("claude/tree-{i}"),
                    changes: 0,
                })
                .collect(),
            ..Agents::default()
        };
        // As tall as a side pane in a laptop's window: the worktrees don't all fit. Six agents
        // in tabs, idle.
        let area = Rect::new(0, 0, 40, 36);
        let rows: Vec<Row> = (0..6)
            .map(|i| Row {
                icon: crate::dock::program_icon("Claude Code", false, false),
                name: "Claude Code".to_string(),
                urgency: Urgency::Idle,
                since: None,
                detail: String::new(),
                session: format!("s{i}"),
                parent: None,
                usage: None,
                warn: false,
                title: String::new(),
                family: Default::default(),
            })
            .collect();
        let found = (0..area.h)
            .find(|y| agents.hit(area, *y, 0, &rows) == Some(Hit::Start("claude".to_string())));
        assert!(found.is_some(), "Claude Code can be started");
        let theme = Theme::default();
        let look: (&dyn Measure, &Theme) = (&cellix_render::CellMeasure, &theme);
        let mut grid = Grid::new(40, 36, Style::default());
        agents.draw(&mut grid, area, (0, &rows, 0.0), None, look);
        assert!(grid.text().contains("START"), "{}", grid.text());

        // The worktrees that don't fit are a scroll away, and it stops at the last of them.
        assert!(!grid.text().contains("claude/tree-10"), "{}", grid.text());
        let last = agents.last_top(area.h, &rows);
        assert!(last > 0);
        let mut grid = Grid::new(40, 36, Style::default());
        agents.draw(&mut grid, area, (usize::MAX, &rows, 0.0), None, look);
        assert!(grid.text().contains("claude/tree-10"), "{}", grid.text());
        let tree = Hit::Worktree(PathBuf::from("/work/tree-10"));
        let found = (0..area.h).find(|y| agents.hit(area, *y, last, &rows) == Some(tree.clone()));
        assert!(found.is_some(), "and the last one can be clicked");
    }

    /// A row's name is in the words' own colour, since a press on any row brings its tab
    /// forward: bold while its agent does something, and at regular weight while it's idle or
    /// is a helper under its agent. An idle row was in the quiet colour of "not installed",
    /// and a helper as bold as its agent read as its equal (0.11.0's review of `next`, m2,
    /// 172).
    #[test]
    fn names_read_as_rows_that_do_something() {
        let agents = Agents {
            installed: vec![Offered::built_in(SHELL.0, SHELL.1)],
            ..Agents::default()
        };
        let row = |name: &str, urgency, parent: Option<&str>| Row {
            icon: crate::dock::program_icon("Codex", false, false),
            name: name.to_string(),
            urgency,
            since: None,
            detail: String::new(),
            session: name.to_string(),
            parent: parent.map(str::to_string),
            usage: None,
            warn: false,
            title: String::new(),
            family: Default::default(),
        };
        let rows = vec![
            row("lead", Urgency::Working, None),
            row("reviewer", Urgency::Working, Some("lead")),
            row("quiet one", Urgency::Idle, None),
        ];
        let theme = Theme::default();
        let measure = cellix_render::FontMeasure::new(17, 50).with_type_row(36);
        let area = Rect::new(0, 0, 50, 30);
        let mut grid = Grid::new(50, 30, Style::default());
        agents.draw(&mut grid, area, (0, &rows, 0.5), None, (&measure, &theme));
        let name = |words: &str| {
            let found = grid.paint.iter().find_map(|p| match p {
                Paint::Text {
                    text, color, font, ..
                } if text == words => Some((*color, font.bold)),
                _ => None,
            });
            found.unwrap_or_else(|| panic!("{words}: {}", grid.text()))
        };
        let words = theme.sidebar.fg;
        assert_eq!(name("lead"), (words, true), "doing something");
        assert_eq!(name("reviewer"), (words, false), "a helper");
        assert_eq!(name("quiet one"), (words, false), "idle");
    }

    /// The line over an ended lead's helpers has no state of its own: they stand in the section
    /// of the one among them that wants the person most, and that section counts them and not
    /// the line. It stood under IDLE, whatever they did (claude-1's verify of #250). A lead
    /// that's here stands by its own state, but for a helper of it that asks.
    #[test]
    fn an_ended_leads_helpers_stand_where_the_strongest_of_them_would() {
        let agents = Agents {
            installed: vec![Offered::built_in(SHELL.0, SHELL.1)],
            ..Agents::default()
        };
        let row = |name: &str, urgency, parent: Option<&str>| Row {
            icon: crate::dock::program_icon("Codex", false, false),
            name: name.to_string(),
            urgency,
            since: None,
            detail: String::new(),
            session: name.to_string(),
            parent: parent.map(str::to_string),
            usage: None,
            warn: false,
            title: String::new(),
            family: Default::default(),
        };
        // The sections as they're listed, each with its number, and the rows of each.
        let sections = |rows: &[Row]| -> Vec<(String, Vec<String>)> {
            let mut found: Vec<(String, Vec<String>)> = Vec::new();
            for line in agents.lines(rows) {
                match line {
                    Line::Group(urgency, count) => {
                        found.push((format!("{} {count}", urgency.heading()), Vec::new()));
                    }
                    Line::Agent(at) => {
                        let name = ordered(rows)[at].0.name.clone();
                        found.last_mut().expect("under a heading").1.push(name);
                    }
                    _ => {}
                }
            }
            found
        };
        use Urgency::{Done, Idle, NeedsYou, Working};
        for (states, heading) in [
            (vec![NeedsYou], "NEEDS YOU 1"),
            (vec![Working], "WORKING 1"),
            (vec![Done], "DONE 1"),
            (vec![Idle], "IDLE 1"),
            (vec![Idle, Working], "WORKING 2"),
            (vec![Working, NeedsYou], "NEEDS YOU 2"),
            (vec![Working, Done], "DONE 2"),
        ] {
            let mut line = row("Started by lead, not here now", Idle, None);
            line.family.heading = true;
            let mut rows = vec![line.clone()];
            let names = ["kid", "other"];
            for (name, state) in names.iter().zip(&states) {
                rows.push(row(name, *state, Some(&line.session)));
            }
            let mut listed = vec![line.name.clone()];
            listed.extend(names[..states.len()].iter().map(|n| n.to_string()));
            assert_eq!(
                sections(&rows),
                [(heading.to_string(), listed)],
                "{states:?}"
            );
        }
        // Beside others: before one that's idle, and with one that works.
        let mut line = row("ended", Idle, None);
        line.family.heading = true;
        let rows = [
            row("quiet", Idle, None),
            line,
            row("kid", Working, Some("ended")),
            row("busy", Working, None),
        ];
        let said = |heading: &str, names: &[&str]| {
            let names = names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
            (heading.to_string(), names)
        };
        assert_eq!(
            sections(&rows),
            [
                said("WORKING 2", &["ended", "kid", "busy"]),
                said("IDLE 1", &["quiet"])
            ]
        );
        for (helper, heading) in [(Working, "IDLE 1"), (NeedsYou, "NEEDS YOU 1")] {
            let rows = [row("lead", Idle, None), row("kid", helper, Some("lead"))];
            assert_eq!(sections(&rows), [said(heading, &["lead", "kid"])]);
        }
    }

    /// What can be started is listed as the + menu lists it: the terminal first, a rule, then
    /// the agents, one row each with its mark and what it runs at the row's end.
    #[test]
    fn the_terminal_stands_apart_from_the_agents() {
        let agents = Agents {
            installed: vec![
                Offered::built_in("Claude Code", "claude"),
                Offered::built_in("Codex", "codex"),
                Offered::built_in(SHELL.0, SHELL.1),
            ],
            ..Agents::default()
        };
        let area = Rect::new(0, 0, 40, 30);
        let rows = |program: &str| -> Vec<u16> {
            let hit = Some(Hit::Start(program.to_string()));
            (0..area.h)
                .filter(|y| agents.hit(area, *y, 0, &[]) == hit)
                .collect()
        };
        let (claude, codex, shell) = (rows("claude"), rows("codex"), rows(SHELL.1));
        assert_eq!(
            (claude.len(), codex.len(), shell.len()),
            (1, 1, 1),
            "a row each"
        );
        assert_eq!(
            claude[0],
            shell[0] + 2,
            "the terminal first, and a rule's row"
        );
        assert_eq!(codex[0], claude[0] + 1, "one agent right under the other");
        assert_eq!(agents.hit(area, shell[0] + 1, 0, &[]), None, "the rule");
        let theme = Theme::default();
        let look: (&dyn Measure, &Theme) = (&cellix_render::CellMeasure, &theme);
        let mut grid = Grid::new(40, 30, Style::default());
        agents.draw(&mut grid, area, (0, &[], 0.0), None, look);
        let said = |y: u16| grid.row_text(y);
        assert!(
            said(shell[0]).trim_start().starts_with("> Terminal"),
            "{}",
            said(shell[0])
        );
        assert!(
            said(shell[0]).trim_end().ends_with("shell"),
            "{}",
            said(shell[0])
        );
        assert!(said(claude[0]).trim_start().starts_with("✻ Claude Code"));
        assert!(said(claude[0]).trim_end().ends_with("claude"));
        assert!(said(codex[0]).trim_start().starts_with("⬡ Codex"));
        assert!(!grid.text().contains("Starts here"), "{}", grid.text());

        // With no agent installed there's nothing to stand apart from.
        let alone = Agents {
            installed: vec![Offered::built_in(SHELL.0, SHELL.1)],
            ..Agents::default()
        };
        let theme = Theme::default();
        let look: (&dyn Measure, &Theme) = (&cellix_render::CellMeasure, &theme);
        let mut grid = Grid::new(40, 30, Style::default());
        alone.draw(&mut grid, area, (0, &[], 0.0), None, look);
        let text = grid.text();
        let lines: Vec<&str> = text.lines().collect();
        let start = lines.iter().position(|l| l.contains("START")).unwrap();
        assert!(lines[start + 1].contains("Terminal"), "{text}");
    }

    #[test]
    fn a_folder_with_a_similar_name_isnt_this_one() {
        assert!(agents_in(OUTPUT, Path::new("/work/proj")).is_empty());
    }
}

/// Runners found on `path` that nothing has added: executables named like an agent's
/// command (`claude-*`, `codex-*` and the rest), never the agents' own programs or ones
/// already added. Only each name and its executable bit are read, never a runner's
/// contents. Each comes with the agent its name's prefix says it wraps.
pub fn found_runners(
    path: &std::ffi::OsString,
    added: &[crate::settings::CustomAgent],
) -> Vec<(String, &'static str)> {
    let prefixes: [(&str, &'static str); 6] = [
        ("claude-", "claude"),
        ("codex-", "codex"),
        ("gemini-", "gemini"),
        ("opencode-", "opencode"),
        ("copilot-", "copilot"),
        ("kiro-cli-", "kiro-cli"),
    ];
    let taken = |name: &str| {
        AGENTS.iter().any(|(_, program)| *program == name)
            || added.iter().any(|agent| agent.command == name)
    };
    let executable = |entry: &std::fs::DirEntry| {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            entry
                .metadata()
                .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
        }
        #[cfg(not(unix))]
        {
            entry.metadata().map_or(false, |m| m.is_file())
        }
    };
    let mut found = Vec::new();
    for dir in std::env::split_paths(path) {
        let Ok(read) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in read.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some((_, like)) = prefixes.iter().find(|(prefix, _)| name.starts_with(prefix))
            else {
                continue;
            };
            if taken(&name) || !executable(&entry) {
                continue;
            }
            found.push((name, *like));
        }
    }
    found.sort();
    found.dedup();
    found
}

#[cfg(test)]
mod found_tests {
    use super::*;
    use std::fs;

    /// The scan reads only names and the executable bit: executables named like an agent's
    /// command, never the agents' own programs or ones already added, never a file's
    /// contents.
    #[test]
    fn the_found_runners_are_names_that_run_and_nothing_adds_itself() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        fs::create_dir(&bin).unwrap();
        for name in ["claude-ds", "codex-fast", "gemini-2", "claude-zz"] {
            crate::test_program::write_program(&bin.join(name), "#!/bin/sh\n").unwrap();
        }
        // A runner's file that can't run, and one already added: neither is offered.
        fs::write(bin.join("opencode-frozen"), "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(
                bin.join("opencode-frozen"),
                fs::Permissions::from_mode(0o644),
            )
            .unwrap();
        }
        let added = vec![crate::settings::CustomAgent {
            name: "Mine".to_string(),
            command: "gemini-2".to_string(),
            like: "gemini".to_string(),
        }];
        let path = std::ffi::OsString::from(bin.to_string_lossy().into_owned());
        let mut found = found_runners(&path, &added);
        found.sort();
        assert_eq!(
            found,
            vec![
                ("claude-ds".to_string(), "claude"),
                ("claude-zz".to_string(), "claude"),
                ("codex-fast".to_string(), "codex"),
            ],
        );
        // The scan never reads what a runner is: nothing of the stand-ins' contents.
    }
}
