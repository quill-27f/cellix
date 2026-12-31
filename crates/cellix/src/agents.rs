use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use cellix_agent::hook::PLAN_WAITING;
use cellix_agent::{AgentEvent, AgentState};
use std::time::Instant;

use cellix_render::{Grid, Icon, Measure, Rect};
use cellix_review::Worktree;

use crate::integrations;
use crate::theme::Theme;

pub use cellix_components::agents::{ACP, AGENTS, SHELL, display_name, likes};
use cellix_components::agents_list::{self as list, List, View};
pub use cellix_components::agents_list::{
    ENDED_ROW, Family, HELPER, HELPER_GAP, PUT_UNDER, Row, Urgency, ago, all_under, as_shown,
    draw_fold, draw_needs_you, on_its_own, ordered, paint_thread, said_width, steps_in, threads,
    want_of,
};
#[cfg(test)]
pub use cellix_components::agents_list::{MANAGE, NEW_ROLE, OWN_WORKTREE, SET_UP_HARNESS};
pub use cellix_components::program_tabs::lead_bar;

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

pub use cellix_components::agents::mark;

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

    /// All of the list but its agents, in the words its rows say.
    pub fn list(&self) -> List {
        let starter = |offered: &Offered| {
            let shell = offered.program == SHELL.1;
            // An ACP agent's command is a whole command line, which would push its name off
            // the row: it says what it speaks instead.
            let runs = if shell {
                "shell"
            } else if speaks_acp(offered) {
                "ACP"
            } else {
                &offered.program
            };
            list::Starter {
                name: offered.name.clone(),
                like: offered.like.clone(),
                runs: runs.to_string(),
                shell,
            }
        };
        let tree = |tree: &Worktree| list::Tree {
            branch: tree.branch.clone(),
            folder: (tree.path.file_name()).map(|n| n.to_string_lossy().into_owned()),
            changes: u32::try_from(tree.changes).unwrap_or(u32::MAX),
        };
        let role = |(index, role): (usize, &crate::roles::Role)| {
            let (program, installed) = self.role_program(role);
            list::Role {
                name: role.name.clone(),
                like: program.map(str::to_string),
                installed,
                note: self.role_note(index),
                place: role.source.word().to_string(),
            }
        };
        let none_found = self.looked.none_found.clone().map(|shown| {
            let path = std::env::var("PATH").unwrap_or_default();
            #[cfg(test)]
            let path = (self.pretend_env.as_ref()).map_or(path, |(p, _)| p.clone());
            (shown, self.looked_for(&path))
        });
        List {
            starters: self.installed.iter().map(starter).collect(),
            trees: self.worktrees.iter().map(tree).collect(),
            roles: self.roles.iter().enumerate().map(role).collect(),
            harness: self.harness.as_ref().map(|harness| list::HarnessRow {
                title: workflow_words(harness.workflow.as_deref()),
                note: harness_note(harness),
                paused: harness.paused,
            }),
            own_worktree: self.own_worktree,
            none_found,
            shell_failed: self.looked.shell_failed.is_some(),
            docked: self.docked,
        }
    }

    #[cfg(test)]
    fn lines(&self, rows: &[Row]) -> Vec<list::Line> {
        View::new(&self.list(), false).lines(rows)
    }

    /// The furthest the panel scrolls, in lines of it.
    pub fn last_top(&self, height: u16, agents: &[Row]) -> usize {
        View::new(&self.list(), false).last_top(height, agents)
    }

    /// Whether (`x`, `y`) is on the chevron of the lead whose row is `id`, as last drawn.
    pub fn on_fold(&self, x: u16, y: u16, id: &str) -> bool {
        (self.folds.borrow().iter()).any(|(cells, of)| of == id && cells.contains(x, y))
    }

    /// What's at row `y`, with the first `scrolled` lines of the panel above its top.
    pub fn hit(&self, area: Rect, y: u16, scrolled: usize, agents: &[Row]) -> Option<Hit> {
        let list = self.list();
        Some(
            match View::new(&list, false).hit(area, y, scrolled, agents)? {
                list::Hit::Start(index) => Hit::Start(self.installed[index].program.clone()),
                list::Hit::Tree(index) => Hit::Worktree(self.worktrees[index].path.clone()),
                list::Hit::Agent(id) => Hit::Agent(id),
                list::Hit::Role(index) => Hit::Role(index),
                list::Hit::NewRole => Hit::NewRole,
                list::Hit::Harness => Hit::Harness,
                list::Hit::OwnWorktree => Hit::OwnWorktree,
                list::Hit::Copy => Hit::Copy(list.none_found?.1),
            },
        )
    }

    /// Draws the panel with its first `scrolled` lines above the top.
    pub fn draw(
        &self,
        grid: &mut Grid,
        area: Rect,
        shown: (usize, &[Row], f32),
        hover: Option<(u16, u16)>,
        look: (&dyn Measure, &Theme),
    ) {
        let list = self.list();
        let view = View::new(&list, crate::app::row_allows());
        view.draw(grid, area, shown, hover, look);
        // Only this list's: Desktop's agents layout draws another beside it.
        let mut folds = self.folds.borrow_mut();
        folds.retain(|(cells, _)| !area.contains(cells.x, cells.y));
        folds.append(&mut view.folds.borrow_mut());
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

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_render::{Paint, Style};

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
                ago: None,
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
            ago: None,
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
            ago: None,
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
                    list::Line::Group(urgency, count) => {
                        found.push((format!("{} {count}", list::heading_of(urgency)), Vec::new()));
                    }
                    list::Line::Agent(at) => {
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
