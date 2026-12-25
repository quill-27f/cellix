//! `cellix server` on a workspace's machine, run by Desktop over its own connection there: the
//! CLI beside Desktop here, or on another machine the Cellix Desktop installs there, as its
//! sessions are listed. Restart Workspace Server runs it (#116); #107's list of a machine's
//! servers, and its Stop, run it too.
//! Closing a window lets its workspace go on; the machine page lists what still runs, what it
//! costs, and stops it.
use crate::{Bookmark, Kind, bootstrap, folders};
use std::collections::HashMap;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How often an open machine page lists its servers again.
const EVERY: Duration = Duration::from_secs(3);

/// How long a run on another machine may take: it may install Cellix first, as discovery does,
/// and a restart waits for a hung server to go.
const WAIT: Duration = Duration::from_secs(125);

/// What `cellix server` said: its exit code (`cellix::server_cli::code`), what it printed, and
/// the reason it gave when it failed, its last `cellix server: ` line.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Ran {
    pub code: i32,
    pub out: Vec<u8>,
    pub said: String,
}

/// The exit codes `cellix server` gives, as `cellix::server_cli::code` says them.
pub(super) mod code {
    pub const DONE: i32 = 0;
    pub const NOT_RUNNING: i32 = 3;
    pub const HUNG: i32 = 5;
    /// It runs what can't move to a new server, as an agent's conversation over ACP, and
    /// ending that wasn't confirmed (1.29): what would end is named on standard output.
    pub const STAYING: i32 = 6;
}

/// `cellix server ARGS [FOLDER]` on `machine`.
pub(super) fn command(machine: &Bookmark, args: &[&str], folder: Option<&str>) -> Option<Command> {
    let mut command = match machine.kind {
        Kind::Local => {
            let mut command = Command::new(crate::local_cli());
            // The folder after `--`, so one named like a flag is only ever a folder.
            command
                .arg("server")
                .args(args)
                .args(folder.map(|f| ["--", f]).into_iter().flatten());
            command.stdout(Stdio::piped());
            command
        }
        Kind::Ssh | Kind::Vitrine | Kind::RemoteCommand => {
            folders::batch_command(machine, &bootstrap::server_command(args, folder))?
        }
        Kind::Shell | Kind::Custom => return None,
    };
    // Never a person's input: where it would ask, as a restart of a server that doesn't answer
    // does in a terminal, it says so and ends instead, and Desktop asks.
    command.stdin(Stdio::null());
    Some(command)
}

/// Runs `cellix server ARGS [FOLDER]` as `command` made it for a machine, and gives what it
/// said; the reason it couldn't be run, or reach the machine, otherwise. It may run on a thread
/// of its own; the command is made on the calling thread, where a test's hooks are
/// (`crate::TEST_CLI`).
pub(super) fn run_command(command: Option<Command>) -> Result<Ran, String> {
    let mut command = command.ok_or("Cellix doesn't run servers on this machine.")?;
    // Its reasons go to a file, read once it ends: a pipe nobody read could fill and hold it.
    let mut errors = tempfile::tempfile().map_err(|e| e.to_string())?;
    command.stderr(errors.try_clone().map_err(|e| e.to_string())?);
    let never = AtomicBool::new(false);
    let (status, out) =
        folders::batch_output(command, &never, WAIT).map_err(|e| match e.kind() {
            std::io::ErrorKind::TimedOut => {
                "The machine didn't answer in time. Check the connection.".to_string()
            }
            _ => "Couldn't reach the machine. Check the connection and sign-in.".to_string(),
        })?;
    let mut text = String::new();
    use std::io::Seek;
    let _ = errors.rewind();
    let _ = errors.read_to_string(&mut text);
    Ok(Ran {
        code: status.code().unwrap_or(-1),
        out,
        said: reason(&text),
    })
}

/// The reason `cellix server` gave, its last line that says one, without its name.
fn reason(errors: &str) -> String {
    errors
        .lines()
        .rev()
        .find_map(|line| line.trim().strip_prefix("cellix server: "))
        .unwrap_or_default()
        .to_string()
}

/// A workspace server as `cellix server ls --json` says it. Every fact but the folder may be
/// missing, from a server older than the listing.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
pub(super) struct Server {
    pub folder: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub windows: Option<usize>,
    #[serde(default)]
    pub running: Vec<String>,
    /// The server itself said `running` is all a stop ends; from an older one, unknown.
    #[serde(default)]
    pub running_known: Option<bool>,
    /// Those of `running` a stop may not reach (#347).
    #[serde(default)]
    pub may_run_on: Vec<String>,
    /// Names what a stop ends, to stop it only while that's what was shown (`--expect`).
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub memory_kb: Option<u64>,
    #[serde(default)]
    pub cpu: Option<f32>,
    #[serde(default)]
    pub uptime: Option<u64>,
}

impl Server {
    /// The token that names what stopping it ends, where its server said: only then can it be
    /// stopped from here, since only then does the stop end nothing but what was shown
    /// (Codex's recheck of #107, 11).
    pub fn token(&self) -> Option<&str> {
        let known = self.running_known == Some(true);
        (self.token.as_deref()).filter(|token| known && !token.is_empty())
    }

    /// Whether this is the server `asked` was, as it was: the same token.
    pub fn same_stop(&self, asked: &Server) -> bool {
        self.folder == asked.folder && self.token().is_some() && self.token() == asked.token()
    }

    /// The folder's own name.
    pub fn name(&self) -> &str {
        let trimmed = self.folder.trim_end_matches('/');
        trimmed
            .rsplit('/')
            .next()
            .filter(|n| !n.is_empty())
            .unwrap_or(trimmed)
    }

    /// What runs and what's attached: "2 windows · claude-1 running".
    pub fn detail(&self) -> String {
        let mut said = Vec::new();
        match self.windows {
            Some(0) => said.push("No windows".to_string()),
            Some(1) => said.push("1 window".to_string()),
            Some(n) => said.push(format!("{n} windows")),
            None => {}
        }
        let (idle, running): (Vec<_>, Vec<_>) =
            self.running.iter().cloned().partition(|name| idle(name));
        if !running.is_empty() {
            said.push(format!("{} running", and_list(&running)));
        }
        if !idle.is_empty() {
            said.push(and_list(&idle));
        }
        said.join("  ·  ")
    }

    /// What it costs: "212 MB  ·  3% CPU".
    pub fn usage(&self) -> String {
        let mut said = Vec::new();
        if let Some(kb) = self.memory_kb {
            said.push(if kb >= 1 << 20 {
                format!("{:.1} GB", kb as f64 / f64::from(1 << 20))
            } else {
                format!("{} MB", (kb + 512) / 1024)
            });
        }
        if let Some(cpu) = self.cpu {
            said.push(format!("{}% CPU", cpu.round() as u32));
        }
        said.join("  ·  ")
    }

    /// What stopping it ends, all of it, said before it does with how many: none only when
    /// nothing runs and no window shows it, so it stops without asking (Codex on #107, 12, and
    /// its recheck, 12). Only for a server that can be stopped from here (`token`).
    pub fn stop_ends(&self) -> Option<String> {
        let closes = match self.windows {
            Some(0) | None => None,
            Some(1) => Some("closes its window".to_string()),
            Some(n) => Some(format!("closes its {n} windows")),
        };
        // What it may not reach is never promised to end (#347).
        let mut ends = self.running.clone();
        for name in &self.may_run_on {
            if let Some(at) = ends.iter().rposition(|end| end == name) {
                ends.remove(at);
            }
        }
        let stops = match ends.len() {
            0 => None,
            1 => Some(format!("stops {}", ends[0])),
            _ if ends.iter().any(|name| idle(name)) => Some(format!("stops {}", and_list(&ends))),
            n => Some(format!("stops all {n} running: {}", and_list(&ends))),
        };
        let runs_on = (!self.may_run_on.is_empty()).then(|| {
            let they = if self.may_run_on.len() == 1 {
                "it hasn't"
            } else {
                "they haven't"
            };
            format!(
                "{} may run on: {they} answered yet.",
                and_list(&self.may_run_on)
            )
        });
        let said = match (stops, closes) {
            (None, None) => None,
            (Some(stops), Some(closes)) => Some(format!("This {stops}, and {closes}.")),
            (Some(one), None) | (None, Some(one)) => Some(format!("This {one}.")),
        };
        match (said, runs_on) {
            (Some(said), Some(runs_on)) => Some(format!("{said} {runs_on}")),
            (said, runs_on) => said.or(runs_on),
        }
    }
}

/// Whether a stop's list names a notebook's kernel with nothing to run, which goes with its
/// variables: words of its own, not something that's running.
fn idle(name: &str) -> bool {
    name.ends_with("'s idle kernel with its variables")
}

fn and_list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// What `cellix server restart --json` or `stop --json` said of its folder, from its last
/// line that's JSON, with its first word made a capital.
fn said(out: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(out);
    let line = text.lines().rev().find(|line| line.starts_with('{'))?;
    let said: serde_json::Value = serde_json::from_str(line).ok()?;
    let words = said.get("said")?.as_str()?.trim();
    let mut chars = words.chars();
    let first = chars.next()?;
    Some(first.to_uppercase().chain(chars).collect())
}

/// The servers in what `cellix server ls --json` printed: its last line that's a JSON array,
/// after whatever an install said on the way.
pub(super) fn parse(bytes: &[u8]) -> Result<Vec<Server>, String> {
    let text = String::from_utf8_lossy(bytes);
    let line = text
        .lines()
        .rev()
        .find(|line| line.trim_start().starts_with('['))
        .ok_or_else(|| "Cellix there didn't list its servers. Update Cellix on it.".to_string())?;
    serde_json::from_str(line)
        .map_err(|_| "Cellix there listed its servers in a way this Desktop can't read.".into())
}

/// What a press on a row asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Restart,
    Stop,
}

impl Act {
    pub fn doing(self) -> &'static str {
        match self {
            Self::Restart => "Restarting…",
            Self::Stop => "Stopping…",
        }
    }
}

/// One machine's servers, as last listed, and what's being done to one of them.
#[derive(Default)]
pub(super) struct Listing {
    pub rows: Vec<Server>,
    pub error: Option<String>,
    /// Listed at least once: until then the page says nothing rather than "none".
    pub listed: bool,
    /// The last listing failed: the rows are as they were, and nothing is done to them until
    /// they're listed again (Codex on #107, 11).
    pub stale: bool,
    /// The server whose Stop waits for a second press, as it was when it said what it ends:
    /// a second press stops it only while it's still that.
    pub confirming: Option<Server>,
    pub acting: Option<(String, Act)>,
    at: Option<Instant>,
    listing: Option<mpsc::Receiver<Result<Vec<Server>, String>>>,
    doing: Option<mpsc::Receiver<Result<(), String>>>,
}

impl Listing {
    /// Takes in a listing. A Stop waiting for its second press is forgotten where its server
    /// is gone or no longer what it was when it said what it ends; one that failed leaves the
    /// rows stale, and nothing is done to them (Codex on #107, 11).
    pub fn take(&mut self, listed: Result<Vec<Server>, String>) {
        self.listed = true;
        match listed {
            Ok(rows) => {
                if self.acting.is_none() {
                    self.error = None;
                }
                self.stale = false;
                if (self.confirming.as_ref())
                    .is_some_and(|asked| !rows.iter().any(|row| row.same_stop(asked)))
                {
                    self.confirming = None;
                }
                self.rows = rows;
            }
            Err(error) => {
                self.error = Some(error);
                self.stale = true;
                self.confirming = None;
            }
        }
    }
}

/// Every machine's servers, listed while its page is open.
#[derive(Default)]
pub(super) struct Servers {
    machines: HashMap<(u8, String), Listing>,
}

impl Servers {
    /// `machine`'s servers, listed again when due, with what came back since taken in.
    pub fn poll(&mut self, machine: &Bookmark, ctx: &egui::Context) -> &mut Listing {
        let listing = self.machines.entry(machine.machine_key()).or_default();
        if let Some(rx) = &listing.doing
            && let Ok(done) = rx.try_recv()
        {
            listing.doing = None;
            listing.acting = None;
            listing.error = done.err();
            listing.confirming = None;
            // What it did shows at once.
            listing.at = None;
        }
        if let Some(rx) = &listing.listing
            && let Ok(listed) = rx.try_recv()
        {
            listing.listing = None;
            listing.take(listed);
        }
        let due = listing.at.is_none_or(|at| at.elapsed() >= EVERY);
        if due && listing.listing.is_none() && listing.doing.is_none() {
            listing.at = Some(Instant::now());
            let (tx, rx) = mpsc::channel();
            let (machine, ctx) = (machine.clone(), ctx.clone());
            let command = command(&machine, &["ls", "--json"], None);
            std::thread::spawn(move || {
                let listed = run_command(command).and_then(|ran| {
                    if ran.code == code::DONE {
                        parse(&ran.out)
                    } else {
                        Err("Cellix there couldn't list its servers. Update Cellix on it.".into())
                    }
                });
                let _ = tx.send(listed);
                ctx.request_repaint();
            });
            listing.listing = Some(rx);
        }
        ctx.request_repaint_after(EVERY);
        listing
    }

    /// Two servers on `machine` for Desktop's scenes, one with an agent running and a window,
    /// listed now and not again while the scene is taken; with `stop`, its Stop asks first.
    #[cfg(feature = "visual")]
    pub fn preview(&mut self, machine: &Bookmark, stop: bool) {
        let listing = self.machines.entry(machine.machine_key()).or_default();
        let server = |folder: &str, windows, running: &[&str], memory_kb, cpu| Server {
            folder: folder.into(),
            version: Some(env!("CARGO_PKG_VERSION").into()),
            pid: Some(4242),
            windows: Some(windows),
            running: running.iter().map(|r| r.to_string()).collect(),
            memory_kb: Some(memory_kb),
            cpu: Some(cpu),
            uptime: Some(7200),
            running_known: Some(true),
            may_run_on: Vec::new(),
            token: Some(format!("{folder}:{windows}")),
        };
        listing.rows = vec![
            server("/home/dev/orchard", 1, &["claude-1"], 217_088, 3.4),
            server("/home/dev/notes", 0, &[], 65_536, 0.0),
        ];
        listing.listed = true;
        listing.at = Some(Instant::now() + Duration::from_secs(3600));
        // What a Stop ends, long enough to wrap: it's said whole, never cut. The row asked
        // about alone, so the whole card is in the picture.
        if stop {
            listing.rows.truncate(1);
            listing.rows[0].running = [
                "claude-1",
                "npm run watch:integration-tests",
                "docs-preview",
            ]
            .map(String::from)
            .to_vec();
        }
        listing.confirming = stop.then(|| listing.rows[0].clone());
    }

    /// Restarts or stops `server` on `machine`, without asking: the page asked. A stop ends
    /// it only while it's as it was listed, its windows and what runs the same.
    pub fn act(&mut self, machine: &Bookmark, server: &Server, act: Act, ctx: &egui::Context) {
        let listing = self.machines.entry(machine.machine_key()).or_default();
        if listing.doing.is_some() || listing.stale {
            return;
        }
        listing.confirming = None;
        let folder = server.folder.clone();
        listing.acting = Some((folder.clone(), act));
        let (tx, rx) = mpsc::channel();
        // Stopped only by what it was listed as: one whose server can't say isn't (Codex's
        // recheck of #107, 11).
        let expect = server.token().map(|token| format!("--expect={token}"));
        if act == Act::Stop && expect.is_none() {
            listing.acting = None;
            return;
        }
        // A CLI that gives tokens says why too.
        let json = server.token().is_some();
        let mut args = match act {
            Act::Restart => vec!["restart"],
            Act::Stop => vec!["stop", "--yes"],
        };
        if act == Act::Stop {
            args.extend(expect.as_deref());
        }
        if json {
            args.push("--json");
        }
        // Made here, where a test's hooks are (`crate::TEST_CLI`).
        let command = command(machine, &args, Some(&folder));
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let done = run_command(command).and_then(|ran| match ran.code {
                // Gone already is as good as stopped.
                code::DONE | code::NOT_RUNNING => Ok(()),
                // A stop's 6: what it would end changed since it was listed.
                code::STAYING if act == Act::Stop => Err(format!(
                    "{folder} changed since it was listed, so it wasn't stopped. Look again."
                )),
                // What the server said, as why it stays, said whole (Codex's recheck of #107,
                // 14): in its line of JSON, or its last reason.
                _ => Err(said(&ran.out)
                    .or_else(|| (!ran.said.is_empty()).then(|| ran.said.clone()))
                    .unwrap_or_else(|| match act {
                        Act::Restart => format!("Couldn't restart the server of {folder}."),
                        Act::Stop => format!("Couldn't stop the server of {folder}."),
                    })),
            });
            let _ = tx.send(done);
            ctx.request_repaint();
        });
        listing.doing = Some(rx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// It runs where the workspace is: the local CLI, or over the machine's own connection
    /// through the Cellix Desktop installs there, naming the folder as a shell there takes it.
    #[test]
    fn a_server_command_runs_where_the_workspace_is() {
        let local = Bookmark {
            kind: Kind::Local,
            directory: "/work/orchard".into(),
            ..Default::default()
        };
        let local = command(&local, &["restart"], Some("/work/orchard")).unwrap();
        let args: Vec<_> = local
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, ["server", "restart", "--", "/work/orchard"]);

        let far = Bookmark {
            kind: Kind::Ssh,
            host: "far".into(),
            directory: "~/my orchard".into(),
            ..Default::default()
        };
        let far = command(&far, &["restart", "--force"], Some("~/my orchard")).unwrap();
        assert_eq!(far.get_program(), "ssh");
        let script = far
            .get_args()
            .last()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert!(script.contains("server"), "{script}");
        assert!(script.contains("--force"), "{script}");
        assert!(script.contains("\"$HOME\"/"), "{script}");
        assert!(
            script.contains("cellix server restart"),
            "the Cellix there must have it, or Desktop's is installed: {script}"
        );

        let shell = Bookmark {
            kind: Kind::Shell,
            ..Default::default()
        };
        assert!(command(&shell, &["restart"], None).is_none());
    }

    /// The folder is always the one word after `--`, however it's spelled: a far bookmark's
    /// folder called `--all` restarted every server on that machine (Codex's restart review, 1).
    /// A Cellix there from before `--` fails on it rather than take it for a flag.
    #[test]
    fn a_folder_named_like_a_flag_is_passed_after_two_dashes() {
        let local = Bookmark {
            kind: Kind::Local,
            directory: "--all".into(),
            ..Default::default()
        };
        let local = command(&local, &["restart"], Some("--all")).unwrap();
        let args: Vec<_> = local
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, ["server", "restart", "--", "--all"]);
        let far = Bookmark {
            kind: Kind::Ssh,
            host: "far".into(),
            directory: "--force".into(),
            ..Default::default()
        };
        let far = command(&far, &["restart"], Some("--force")).unwrap();
        let script = far
            .get_args()
            .last()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert!(script.contains("'restart' '--' '--force'"), "{script}");
        for kind in [Kind::Local, Kind::Ssh] {
            let entry = Bookmark {
                kind,
                host: "far".into(),
                directory: "--all".into(),
                ..Default::default()
            };
            let copied = crate::restart::next_step(&entry);
            assert!(copied.contains("restart -- "), "{copied}");
        }
    }

    /// The reason is the CLI's own last line, whatever ssh or an install said before it.
    #[test]
    fn the_reason_is_what_cellix_server_said_last() {
        let said = "Warning: Permanently added 'far' to the list of known hosts.\n\
                    cellix server: the server for /w (process 9) doesn't answer.\n";
        assert_eq!(
            reason(said),
            "the server for /w (process 9) doesn't answer."
        );
        assert_eq!(reason("ssh: connect to host far: Connection refused\n"), "");
    }

    #[test]
    fn a_listing_reads_past_an_install_and_tolerates_an_older_server() {
        let printed = b"Installing Cellix 0.39.0 for this account\xe2\x80\xa6\n\
            [{\"folder\":\"/home/me/orchard\",\"runtime\":\"ab\",\"version\":\"0.39.0\",\"pid\":42,\
            \"windows\":2,\"running\":[\"claude-1\",\"tests\"],\"running_known\":true,\
            \"memory_kb\":217088,\"cpu\":3.4,\"uptime\":7200},{\"folder\":\"/home/me/old\",\
            \"runtime\":\"cd\",\"version\":null,\"pid\":null,\"windows\":null,\"running\":[],\
            \"memory_kb\":null,\"cpu\":null,\"uptime\":null},{\"folder\":\"/home/me/idle\",\
            \"runtime\":\"ef\",\"pid\":7,\"windows\":0,\"running\":[],\"running_known\":true}]\n";
        let rows = parse(printed).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].name(), "orchard");
        assert_eq!(rows[0].detail(), "2 windows  ·  claude-1 and tests running");
        // A notebook's idle kernel isn't called running (#322).
        let mut row = rows[0].clone();
        row.windows = None;
        row.running = vec![
            "claude-1".into(),
            "analysis.ipynb's idle kernel with its variables".into(),
        ];
        assert_eq!(
            row.detail(),
            "claude-1 running  ·  analysis.ipynb's idle kernel with its variables"
        );
        assert_eq!(
            row.stop_ends().unwrap(),
            "This stops claude-1 and analysis.ipynb's idle kernel with its variables."
        );
        assert_eq!(rows[0].usage(), "212 MB  ·  3% CPU");
        assert_eq!(
            rows[0].stop_ends().as_deref(),
            Some("This stops all 2 running: claude-1 and tests, and closes its 2 windows.")
        );
        assert_eq!(rows[1].detail(), "");
        assert_eq!(rows[1].usage(), "");
        // One whose server didn't name what a stop ends isn't stopped from here (Codex's
        // recheck of #107, 11).
        assert_eq!(rows[1].token(), None);
        assert_eq!(rows[2].stop_ends(), None, "nothing to lose: no question");
        let mut unsure = rows[0].clone();
        unsure.may_run_on = vec!["tests".into()];
        assert_eq!(
            unsure.stop_ends().as_deref(),
            Some(
                "This stops claude-1, and closes its 2 windows. tests may run on: it hasn't \
                 answered yet."
            )
        );
        assert!(parse(b"cellix: unknown command\n").is_err());
    }

    /// A Stop waiting for its second press holds while its server is as it was, whatever its
    /// CPU does; it's forgotten once its windows or what runs change, or a listing fails,
    /// which also leaves the rows stale until one succeeds (Codex on #107, 11).
    #[test]
    fn a_stop_waiting_to_be_confirmed_holds_only_while_its_server_is_as_shown() {
        let row = |token: &str, cpu| Server {
            folder: "/home/me/orchard".into(),
            pid: Some(42),
            windows: Some(1),
            running: vec!["claude-1".into()],
            running_known: Some(true),
            token: Some(token.into()),
            cpu: Some(cpu),
            ..Server::default()
        };
        let mut listing = Listing::default();
        listing.take(Ok(vec![row("a", 1.0)]));
        listing.confirming = Some(listing.rows[0].clone());
        listing.take(Ok(vec![row("a", 9.0)]));
        assert!(listing.confirming.is_some(), "only its CPU moved");
        listing.take(Ok(vec![row("b", 9.0)]));
        assert!(listing.confirming.is_none(), "another window or job");

        listing.confirming = Some(listing.rows[0].clone());
        listing.take(Err("Couldn't reach the machine.".into()));
        assert!(listing.stale && listing.confirming.is_none());
        listing.take(Ok(vec![row("b", 9.0)]));
        assert!(!listing.stale);
    }

    /// What a restart or stop that didn't happen says is shown in its own words: why the
    /// server stays, not only that it does (Codex's recheck of #107, 14).
    #[test]
    fn a_refusal_is_said_in_the_servers_own_words() {
        let out = b"Installing Cellix for this account\xe2\x80\xa6\n\
            {\"folder\":\"/home/me/orchard\",\"code\":1,\"said\":\"/home/me/orchard not \
            restarted: claude-1 runs in this server itself\"}\n";
        assert_eq!(
            said(out).as_deref(),
            Some("/home/me/orchard not restarted: claude-1 runs in this server itself")
        );
        assert_eq!(said(b"cellix: unknown command\n"), None);
    }

    #[test]
    fn a_remote_server_command_quotes_the_folder_and_refuses_an_old_cli() {
        let script = bootstrap::server_command(&["stop", "--yes"], Some("~/dev/it's"));
        assert!(
            script.ends_with(r#"'server' 'stop' '--yes' '--' "$HOME"/'dev/it'\''s'"#),
            "{script}"
        );
        // A CLI from before `cellix server` would open `server` and `ls` as files.
        assert!(script.contains("cellix server restart"), "{script}");
    }
}
