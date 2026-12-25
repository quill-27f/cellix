//! `cellix server`: the workspace servers on this machine, and restarting or stopping them, as
//! after an update the server of a workspace still runs the old program (#116).
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;

pub const HELP: &str = "\
Usage: cellix server ls [FOLDER] [--json]
  cellix server restart [FOLDER | --all] [--start] [--anyway] [--force [--expect=ID]]
                        [--runtime=RUNTIME] [--json]
  cellix server stop [FOLDER | --all] [--yes] [--expect=TOKEN] [--json]

  ls        Each workspace server on this machine: its folder, Cellix version, process,
            windows, agents and jobs running, memory, CPU and how long it has run. It lists
            those that keep their sessions in this command's cache folder, and names what it
            finds beside them; with FOLDER, it asks that folder's server, wherever it keeps them
  restart   Starts the folder's server again from the Cellix installed now. Unsaved edits,
            undo and running agents are kept, and its windows reconnect by themselves. A
            server that doesn't answer is ended only once that's confirmed, or with --force:
            the edits it hadn't saved are lost, and its agents keep running. With
            --expect=ID, it's ended only while it's still the server exit 5 named. With
            --runtime, a server that answers is restarted only if it's that runtime. One
            running what can't move to a new server, an agent's conversation over ACP or a
            terminal no host holds, is restarted only once ending those is confirmed, or with
            --anyway. --start starts this Cellix's server as the old one goes, before a
            window of an older Cellix can start that Cellix's again as it reconnects
  stop      Ends the folder's server and what runs in it. Asks first while agents or jobs
            run, or when the server can't say what does. With --yes it doesn't ask, and ends
            everything in it, also where that can't be listed. With --expect=TOKEN it ends
            only what `ls --json` listed under that token: a server where that changed, or
            that can't say what it would end, is left running

  --all takes the servers that keep their sessions in this command's cache folder, and names
  those it leaves out. One of a Cellix too old to say where it keeps them is taken where this
  cache names its folder, and said to be; one that doesn't say anything of itself is left out.
  Every word after `--` is a folder.

  FOLDER is the current folder when it isn't given. After --, a word is always a folder,
  as one named --all is. With --json, restart and stop say what came of each folder as a
  line of JSON: its folder, exit code and words.

Exit codes: 0 done, 1 failed, 2 usage, 3 no server runs there,
            4 not stopped: agents or jobs run and it wasn't confirmed,
            5 not restarted or stopped: its server doesn't answer, and ending it
              wasn't confirmed, or it didn't say it went; a restart names it on
              standard output, as JSON: hung's pid, started, socket and id. With --all,
              also where a server that didn't answer was left out, named on standard
              error alone,
            6 not restarted: restarting ends what can't move to a new server, and that
              wasn't confirmed; what would end is on standard output, as JSON: ending.
              Not stopped: what it would end changed since it was listed
";

#[cfg(unix)]
mod ending;

/// Exit codes a script can rely on.
pub mod code {
    pub const DONE: u8 = 0;
    pub const FAILED: u8 = 1;
    pub const USAGE: u8 = 2;
    pub const NOT_RUNNING: u8 = 3;
    pub const NOT_CONFIRMED: u8 = 4;
    pub const HUNG: u8 = 5;
    /// `stop`: what it would end changed since it was listed.
    pub const CHANGED: u8 = 6;
    /// `restart`: it ends what can't move to a new server, and that wasn't confirmed.
    pub const STAYING: u8 = 6;
}

/// A workspace server as `ls` shows it.
#[derive(Debug, serde::Serialize)]
pub struct Server {
    pub folder: PathBuf,
    pub runtime: String,
    /// None for a server from before it said these.
    pub version: Option<String>,
    pub pid: Option<u32>,
    pub windows: Option<usize>,
    /// What runs in its side pane, by name: agents and jobs. None where that isn't known, and
    /// then left out of the JSON: Desktop up to 0.41.1 reads a list there, refuses all of the
    /// answer at a null, and takes nothing said for nothing said (#285).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub running: Option<Vec<String>>,
    /// Whether `running` is all stopping it ends, as the server itself said: if not, only
    /// the jobs under a host could be seen (Codex on #107, 12).
    pub running_known: bool,
    /// Those of `running` a stop may not reach: still starting, or not answering.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub may_run_on: Vec<String>,
    /// Names what stopping it would end: the server, each of its windows and each of what
    /// runs. A stop given it ends nothing that wasn't listed (`stop --expect`). Empty where
    /// the server didn't say, which can't be stopped by what it was listed as.
    pub token: String,
    /// Resident memory, in kilobytes, and CPU now, in percent of a core.
    pub memory_kb: Option<u64>,
    pub cpu: Option<f32>,
    /// Seconds since it started.
    pub uptime: Option<u64>,
    /// Where it keeps its sessions, as it said.
    #[cfg(unix)]
    #[serde(skip)]
    kept: Kept,
}

/// Where a server keeps its sessions, by its own word (`ServerFacts::kept`), which alone decides
/// whose cache it's in: a project marker here only says where to ask, and an old one still leads
/// to the folder's one socket once another cache's server listens there (codex-review on #285).
#[cfg(unix)]
#[derive(Clone, Debug, PartialEq, Eq)]
enum Kept {
    /// In this command's own cache, by whatever path that's spelled.
    Here,
    /// In another cache, in this folder, which is one to look in (`told`).
    Another(PathBuf),
    /// In a folder this command doesn't look in.
    Refused,
    /// It answered and doesn't say: one up to 0.41.1.
    Unsaid,
    /// It didn't answer when asked.
    Unheard,
}

#[cfg(unix)]
impl Kept {
    /// What `facts` says, of the server at `socket`, whose sessions this command would keep in
    /// `ours`.
    fn of(
        socket: &Path,
        ours: Option<&Path>,
        facts: Option<&cellix_agent::route::ServerFacts>,
    ) -> Kept {
        let Some(facts) = facts else {
            return Kept::Unheard;
        };
        let Some(said) = facts.kept.as_deref() else {
            return Kept::Unsaid;
        };
        if ours.is_some_and(|ours| same_folder(Path::new(said), ours)) {
            return Kept::Here;
        }
        told(socket, said).map_or(Kept::Refused, Kept::Another)
    }

    /// Whether `--all` and the list leave its server out: only one that said it's elsewhere.
    fn elsewhere(&self) -> bool {
        matches!(self, Kept::Another(_) | Kept::Refused)
    }

    /// Why what its server left running can't be seen, where it can't.
    fn unseen(&self) -> Option<&'static str> {
        match self {
            Kept::Here | Kept::Another(_) => None,
            Kept::Refused => {
                Some("the folder it names for its sessions isn't a private one of yours")
            }
            Kept::Unsaid => Some("it didn't say where it keeps its sessions"),
            Kept::Unheard => Some("it didn't answer when asked where it keeps its sessions"),
        }
    }
}

/// Whether the two are one real folder, by what the system says they are, not how they're
/// spelled.
#[cfg(unix)]
fn same_folder(one: &Path, other: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    let folder = |path: &Path| {
        let meta = std::fs::symlink_metadata(path).ok()?;
        meta.is_dir().then(|| (meta.dev(), meta.ino()))
    };
    one.is_absolute() && folder(one).is_some_and(|one| Some(one) == folder(other))
}

/// How long `cellix server` gives each server to answer a look.
#[cfg(unix)]
const PROBE: std::time::Duration = std::time::Duration::from_secs(2);

/// The servers on this machine, as `ls` and both `--all` take them: decided once, here.
#[cfg(unix)]
#[derive(Default)]
struct Found {
    /// This cache's, and those it names that don't say whose they are, as up to 0.41.1.
    listed: Vec<Server>,
    /// Those left out, a line each.
    out: Vec<String>,
    /// The folders this cache names whose server is left out.
    elsewhere: Vec<PathBuf>,
}

#[cfg(unix)]
fn found() -> Found {
    let mut found = Found::default();
    // A server on a busy machine can take a moment to answer: a one-off list waits for it.
    for (folder, runtime) in crate::hold::sessions_answering(PROBE).unwrap_or_default() {
        let folder = PathBuf::from(folder);
        let mut server = server_at(folder.clone(), runtime.clone());
        if server.kept == Kept::Unheard {
            // A busy one may miss one look: asked once more.
            server = server_at(folder, runtime);
        }
        if server.kept.elsewhere() {
            (found.out).push(left_out(Some(&server.folder), server.pid, &server.kept));
            found.elsewhere.push(server.folder);
        } else {
            found.listed.push(server);
        }
    }
    let answered: Vec<PathBuf> = (found.listed.iter().map(|s| &s.folder))
        .chain(&found.elsewhere)
        .map(|folder| cellix_agent::socket_path(folder))
        .collect();
    // One this cache names that didn't answer is said by `unseen`.
    let marked: Vec<PathBuf> = (crate::hold::sessions_folders().unwrap_or_default().iter())
        .filter_map(|(_, project)| Some(cellix_agent::socket_path(project.as_deref()?)))
        .collect();
    // Those that say nothing to tell one from another by are counted.
    let (mut unsaid, mut unheard, mut untold) = (0, 0, 0);
    let every = cellix_agent::route::every_server().unwrap_or_else(|e| {
        (found.out).push(format!(
            "the servers of other cache folders can't be counted: the sockets folder couldn't be \
             read ({e})"
        ));
        Vec::new()
    });
    for one in every {
        let (socket, facts) = (one.socket, one.facts);
        if answered.contains(&socket) || marked.contains(&socket) {
            continue;
        }
        if facts.is_none() && !cellix_agent::route::held_at(&socket) {
            match listens(one.connected, &socket, Path::new(ending::LOOK)) {
                // Left behind by one that was killed.
                Quiet::None => continue,
                Quiet::Unknown(_) => {
                    untold += 1;
                    continue;
                }
                Quiet::Holds | Quiet::Listens => {}
            }
        }
        let kept = Kept::of(&socket, None, facts.as_ref());
        let project = match &kept {
            Kept::Another(folder) => project_told(&socket, folder),
            Kept::Unsaid => {
                unsaid += 1;
                continue;
            }
            Kept::Unheard => {
                unheard += 1;
                continue;
            }
            _ => None,
        };
        let pid = facts.as_ref().map(|facts| facts.pid);
        found.out.push(left_out(project.as_deref(), pid, &kept));
    }
    found.out.sort();
    let runs = |n: usize| if n == 1 { "runs" } else { "run" };
    if unsaid > 0 {
        found.out.push(format!(
            "{unsaid} more {}, of an earlier Cellix that doesn't say its folder: not listed, and \
             --all leaves it out",
            runs(unsaid)
        ));
    }
    if unheard > 0 {
        found.out.push(format!(
            "{unheard} more {}, and didn't answer when asked its folder: not listed, and --all \
             leaves it out",
            runs(unheard)
        ));
    }
    if untold > 0 {
        found.out.push(format!(
            "whether {untold} more {} can't be told: not listed, and --all leaves out what does",
            runs(untold)
        ));
    }
    found
}

/// The project the server at `socket` keeps its sessions in `folder` for, as that folder names
/// it: only one whose socket that is, so no server is taken for another project's, and only a
/// path that can be printed.
#[cfg(unix)]
fn project_told(socket: &Path, folder: &Path) -> Option<PathBuf> {
    let project = crate::hold::project_of(folder)?;
    let path = PathBuf::from(&project);
    (path.is_absolute()
        && !project.chars().any(char::is_control)
        && cellix_agent::socket_path(&path) == socket)
        .then_some(path)
}

/// The line for a server neither the list nor `--all` takes: with its folder, how to ask it;
/// without one that can be named, nothing that server said but its process.
#[cfg(unix)]
fn left_out(folder: Option<&Path>, pid: Option<u32>, kept: &Kept) -> String {
    let process = pid.map_or_else(String::new, |pid| format!(" (process {pid})"));
    let Some(folder) = folder else {
        return format!(
            "a folder that can't be named: its server{process} runs, and this command's cache \
             folder doesn't know it, so it isn't listed and --all leaves it out"
        );
    };
    let place = match kept {
        Kept::Another(at) => format!(
            "keeps its sessions in {}, another cache folder than this command's",
            at.parent().unwrap_or(at).display()
        ),
        _ => "names a folder for its sessions that isn't a private one of yours".into(),
    };
    let ask = by_name(folder, "ls").unwrap_or_else(|gone| format!("; {gone}"));
    format!(
        "{}: its server{process} runs, and {place}, so it isn't listed and --all leaves it out{ask}",
        folder.display()
    )
}

/// How the server for `folder` is asked by its name, with `verb`, as a sentence to add: said only
/// here, and only where that path is that folder now, as a command names a folder by where it
/// leads. Gone, it would be refused, and as a link, another workspace's server be asked: then,
/// that it's so (codex-review on #285).
#[cfg(unix)]
fn by_name(folder: &Path, verb: &str) -> Result<String, &'static str> {
    if !(folder.canonicalize()).is_ok_and(|p| p.as_os_str() == folder.as_os_str()) {
        return Err("its folder isn't at that path any more");
    }
    let name = folder.display().to_string();
    if plain(&name) != name {
        return Ok(". Named by itself, it can be asked".into());
    }
    Ok(format!(
        ". `cellix server {verb} -- {}` asks it",
        crate::handoff::quote(&name)
    ))
}

/// What the server for `folder`, which answered as `runtime`, says of itself.
#[cfg(unix)]
fn server_at(folder: PathBuf, runtime: String) -> Server {
    let facts = cellix_agent::route::server_facts(&folder);
    let kept = Kept::of(
        &cellix_agent::socket_path(&folder),
        Some(&crate::hold::folder_of(&folder)),
        facts.as_ref(),
    );
    // The server's own count, when it gives one; else the jobs whose hosts answer where it says
    // it keeps its sessions, which leave out what runs in its pane alone: some is some, and none
    // isn't known to be none. Never what this cache has where the server doesn't say.
    let said = facts.as_ref().and_then(|f| f.running.clone());
    let running_known = said.is_some();
    let looked = || {
        let found = match &kept {
            Kept::Here => running_in(&folder),
            Kept::Another(at) => names_in(at),
            _ => Vec::new(),
        };
        (!found.is_empty()).then_some(found)
    };
    let running = said.or_else(looked);
    let pid = facts.as_ref().map(|f| f.pid);
    let (memory_kb, cpu) = pid.and_then(usage).unzip();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let windows = facts.as_ref().map(|f| f.desktop + f.terminal);
    let members = facts.as_ref().and_then(|f| f.members.as_deref());
    let token = match members {
        Some(members) if running_known => {
            let running = running.as_deref();
            cellix_agent::route::stop_token(&runtime, pid, windows, running, Some(members))
        }
        _ => String::new(),
    };
    Server {
        token,
        runtime,
        version: facts.as_ref().map(|f| crate::hold::shown(&f.version)),
        pid,
        windows,
        running_known,
        may_run_on: (facts.iter())
            .flat_map(|f| f.may_run_on.iter().map(|n| crate::hold::shown(n)))
            .collect(),
        uptime: facts.as_ref().map(|f| now.saturating_sub(f.started)),
        running: running.map(|names| names.iter().map(|n| crate::hold::shown(n)).collect()),
        memory_kb,
        cpu,
        kept,
        folder,
    }
}

/// A process's resident memory in kilobytes and its CPU, as `ps` says them.
#[cfg(unix)]
fn usage(pid: u32) -> Option<(u64, f32)> {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=,%cpu=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut words = text.split_whitespace();
    Some((
        words.next()?.parse().ok()?,
        words.next()?.replace(',', ".").parse().ok()?,
    ))
}

/// `1h 4m`, `12m`, `40s`.
fn lasted(seconds: u64) -> String {
    match seconds {
        s if s >= 86_400 => format!("{}d {}h", s / 86_400, s % 86_400 / 3600),
        s if s >= 3600 => format!("{}h {}m", s / 3600, s % 3600 / 60),
        s if s >= 60 => format!("{}m", s / 60),
        s => format!("{s}s"),
    }
}

pub fn command(args: &[&str]) -> ExitCode {
    #[cfg(not(unix))]
    {
        let _ = args;
        eprintln!("cellix server: a workspace's server needs Unix");
        return ExitCode::from(code::FAILED);
    }
    #[cfg(unix)]
    match args {
        ["ls", rest @ ..] => {
            let asked = match parse(rest, &["--json"]) {
                Ok(asked) if !asked.flags.contains(&"--all") => asked,
                Ok(_) => return misused("`ls` lists every server without --all"),
                Err(why) => return misused(&why),
            };
            let json = asked.flags.contains(&"--json");
            let Some(word) = asked.folder else {
                let found = found();
                let (unseen, _) = unseen(&found);
                if !json {
                    print!("{}", ls_text(&found, unseen));
                    return ExitCode::from(code::DONE);
                }
                show(&found.listed, true);
                // Said beside the list, never as `cellix server: `, which Desktop reads for the
                // reason a command failed (desktop/src/servers.rs, `reason`).
                for line in found.out.iter().chain(&unseen) {
                    eprintln!("cellix server ls: not listed: {}", plain(line));
                }
                return ExitCode::from(code::DONE);
            };
            let folder = match named_folder(Path::new(word)) {
                Ok(folder) => folder,
                Err(code) => return ExitCode::from(code),
            };
            match running_here(&folder) {
                Ok(runtime) => {
                    show(&[server_at(folder, runtime)], json);
                    ExitCode::from(code::DONE)
                }
                Err((code, said)) => {
                    eprintln!("cellix server: {}", plain(&said));
                    ExitCode::from(code)
                }
            }
        }
        ["restart", rest @ ..] => {
            match targets(
                "restart",
                rest,
                &[
                    "--force",
                    "--expect=",
                    "--runtime=",
                    "--anyway",
                    "--start",
                    "--json",
                ],
            ) {
                Ok((folders, flags, passed)) => {
                    let force = flags.contains(&"--force");
                    let anyway = flags.contains(&"--anyway");
                    let start = flags.contains(&"--start");
                    let expect = flags.iter().find_map(|f| f.strip_prefix("--expect="));
                    let runtime = flags.iter().find_map(|f| f.strip_prefix("--runtime="));
                    let json = flags.contains(&"--json");
                    each(&folders, json, passed, |folder, meant| {
                        restart(folder, (force, anyway), expect, (runtime, meant), start)
                    })
                }
                Err(code) => ExitCode::from(code),
            }
        }
        ["stop", rest @ ..] => match targets("stop", rest, &["--yes", "--json", "--expect="]) {
            Ok((folders, flags, passed)) => {
                let yes = flags.contains(&"--yes");
                let expect = flags.iter().find_map(|f| f.strip_prefix("--expect="));
                let json = flags.contains(&"--json");
                each(&folders, json, passed, |folder, meant| {
                    stop(folder, yes, expect, meant)
                })
            }
            Err(code) => ExitCode::from(code),
        },
        ["--help" | "-h" | "help"] | [] => {
            print!("{HELP}");
            ExitCode::from(code::DONE)
        }
        _ => {
            eprint!("{HELP}");
            ExitCode::from(code::USAGE)
        }
    }
}

/// What `cellix server ls` says, whole: the servers that answer, then what runs with no server
/// to answer for it and what couldn't be seen, so it never says nothing runs where something
/// does (#132).
#[cfg(unix)]
fn ls_text(found: &Found, unseen: Vec<String>) -> String {
    let servers = &found.listed;
    let unseen: Vec<String> = (found.out.iter().cloned()).chain(unseen).collect();
    let mut text = match (servers.is_empty(), unseen.is_empty()) {
        (true, false) => {
            "No workspace server answered for a folder of this command's cache. Found besides:\n"
                .into()
        }
        (false, false) => table(servers) + "\nFound without a server listed above:\n",
        _ => table(servers),
    };
    for line in unseen {
        text += &format!("  {}\n", plain(&line));
    }
    text
}

/// What `server ls` found beside the servers that answered: each sessions folder with no
/// listed server where something runs, didn't answer, or couldn't be read, and a server's
/// socket that didn't answer. Looked at only: nothing there is changed. With them, the exit code
/// of an `--all` that passes over a server that's there: done where none is.
#[cfg(unix)]
fn unseen(found: &Found) -> (Vec<String>, u8) {
    let refused = cellix_agent::sockets_refused();
    let mut passed = if refused.is_some() {
        code::FAILED
    } else {
        code::DONE
    };
    let mut said: Vec<String> = (refused.iter())
        .map(|why| format!("any server can't be asked: {why}"))
        .collect();
    let folders = match crate::hold::sessions_folders() {
        Ok(folders) => folders,
        Err(e) => {
            said.push(format!(
                "{} couldn't be read ({e}), so what runs there can't be told",
                crate::hold::sessions_base().display()
            ));
            return (said, code::FAILED);
        }
    };
    for (folder, project) in folders {
        if (project.as_ref()).is_some_and(|p| found.listed.iter().any(|s| s.folder == *p)) {
            continue;
        }
        let mut parts = Vec::new();
        let asked = (project.as_deref())
            .filter(|_| refused.is_none())
            .filter(|project| !found.elsewhere.iter().any(|folder| folder == project));
        if let Some(asked) = asked {
            match quiet(asked) {
                Quiet::None => {
                    let left = cellix_agent::socket_path(asked);
                    if std::fs::symlink_metadata(left).is_ok() {
                        parts.push("its server ended and left its socket behind".into());
                    }
                }
                Quiet::Unknown(why) => {
                    passed = code::FAILED;
                    parts.push(format!("whether its server runs can't be told: {why}"));
                }
                // Never asked for the list, by where its marker is or what it names: it may well
                // answer (codex-review on #285).
                Quiet::Holds | Quiet::Listens
                    if !crate::hold::stored(&folder) || !crate::hold::listable(asked) =>
                {
                    passed = code::FAILED;
                    parts.push(unlisted(&folder, asked));
                }
                Quiet::Holds | Quiet::Listens => {
                    if passed == code::DONE {
                        passed = code::HUNG;
                    }
                    parts.push(format!(
                        "its server is there but didn't answer within {} s",
                        PROBE.as_secs()
                    ));
                }
            }
        }
        let place = project.as_deref().unwrap_or(&folder);
        if let Some(else_) = elsewhere(&crate::hold::look_running(&folder)) {
            parts.push(else_);
        }
        if !parts.is_empty() {
            said.push(format!("{}: {}", place.display(), parts.join("; ")));
        }
    }
    (said, passed)
}

/// What's said of the server for `asked`, which is there and was never asked for the list, marked
/// in the sessions folder `kept`: why, and how to ask it, only where its path still names it.
#[cfg(unix)]
fn unlisted(kept: &Path, asked: &Path) -> String {
    let runs = match cellix_agent::route::runtime_and_peer(asked, PROBE) {
        Some((_, Some(pid))) => format!("its server (process {pid}) runs"),
        Some((_, None)) => "its server runs".into(),
        None => format!(
            "its server is there but didn't answer within {} s",
            PROBE.as_secs()
        ),
    };
    let (why, ask) = match by_name(asked, "ls") {
        Err(gone) => (gone, String::new()),
        Ok(ask) if !crate::hold::stored(kept) => (
            "this command's sessions folder is reached through a link, or isn't yours alone",
            ask,
        ),
        Ok(ask) => ("its folder's name can't be shown on a line", ask),
    };
    format!("{runs}, and can't be listed, as {why}{ask}")
}

/// Puts `question` to the person on one line, whatever the names in it hold: yes only by a y.
/// None but a terminal is asked.
#[cfg(unix)]
fn agreed(question: &str) -> bool {
    use std::io::IsTerminal;
    std::io::stdin().is_terminal() && {
        eprint!("{} [y/N] ", plain(question));
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer).is_ok()
            && matches!(answer.trim(), "y" | "Y" | "yes")
    }
}

/// `text` as the terminal is given it: nothing a folder, a server or its notes are named by
/// moves the cursor or starts a line of its own.
#[cfg(unix)]
fn plain(text: &str) -> String {
    let fit = |c: char| if c.is_control() { '\u{fffd}' } else { c };
    text.chars().map(fit).collect()
}

/// A folder as the person is shown it, on one line: its own path stays as it is in JSON.
#[cfg(unix)]
fn shown(folder: &Path) -> String {
    plain(&folder.display().to_string())
}

/// What a folder's look found: what runs there, left running; what didn't answer, left as it
/// is; and whether it couldn't all be seen. None where it was seen whole, with nothing in it.
#[cfg(unix)]
fn elsewhere(look: &crate::hold::Look) -> Option<String> {
    let others: Vec<String> = (look.running.iter())
        .map(|(name, _)| name.clone())
        .collect();
    let mut parts = Vec::new();
    match others.as_slice() {
        [] => {}
        [one] => parts.push(format!("{one} runs there, left running")),
        more => parts.push(format!("{} run there, left running", and_list(more))),
    }
    match look.silent.len() {
        0 => {}
        1 => parts.push(
            "1 more didn't answer (busy, or left by one that ended) and may still run, left as \
                   it is"
                .into(),
        ),
        n => parts.push(format!(
            "{n} more didn't answer (busy, or left by one that ended) and may still run, left \
             as they are"
        )),
    }
    if !look.whole {
        parts.push(
            "its sessions folder couldn't be read whole, so what else runs there can't be told"
                .into(),
        );
    }
    (!parts.is_empty()).then(|| parts.join("; "))
}

#[cfg(unix)]
fn show(servers: &[Server], json: bool) {
    if json {
        println!("{}", serde_json::to_string(servers).unwrap_or_default());
        return;
    }
    print!("{}", table(servers));
}

/// The servers as `server ls` lists them, a line each under a heading.
#[cfg(unix)]
fn table(servers: &[Server]) -> String {
    if servers.is_empty() {
        return "No workspace server runs for a folder of this command's cache.\n".to_string();
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let unknown = || "?".to_string();
    let rows: Vec<[String; 7]> = servers
        .iter()
        .map(|s| {
            let folder = match home.as_deref().and_then(|h| s.folder.strip_prefix(h).ok()) {
                Some(rest) => format!("~/{}", shown(rest)),
                None => shown(&s.folder),
            };
            [
                folder,
                s.version.clone().unwrap_or_else(unknown),
                s.pid.map_or_else(unknown, |p| p.to_string()),
                s.windows.map_or_else(unknown, |w| w.to_string()),
                match (s.running.as_deref(), s.running_known) {
                    (Some([]), true) => "none".into(),
                    (Some(_), true) => {
                        let (ends, unsure) = told_of(s);
                        let unsure = unsure.iter().map(|n| format!("{n} (not answering yet)"));
                        ends.into_iter()
                            .map(String::from)
                            .chain(unsure)
                            .collect::<Vec<_>>()
                            .join(", ")
                    }
                    (None | Some([]), _) => "unknown".into(),
                    (Some(names), false) => format!("{}, perhaps more", names.join(", ")),
                },
                match (s.memory_kb, s.cpu) {
                    (Some(kb), Some(cpu)) => format!("{} MB, {cpu:.0}%", kb / 1024),
                    _ => unknown(),
                },
                s.uptime.map_or_else(unknown, lasted),
            ]
        })
        .collect();
    let head = [
        "FOLDER",
        "VERSION",
        "PID",
        "WINDOWS",
        "RUNNING",
        "MEMORY, CPU",
        "UP",
    ];
    let widths: Vec<usize> = (0..head.len())
        .map(|i| {
            rows.iter()
                .map(|r| r[i].chars().count())
                .chain([head[i].len()])
                .max()
                .unwrap_or(0)
        })
        .collect();
    let line = |cells: &[String]| {
        let parts: Vec<String> = cells
            .iter()
            .zip(&widths)
            .map(|(c, w)| format!("{c:<w$}"))
            .collect();
        format!("{}\n", parts.join("  ").trim_end())
    };
    let mut text = line(&head.map(String::from));
    for row in &rows {
        text += &line(row);
    }
    text
}

/// What a command was asked, once parsed: its options, and the folder named, if one was.
#[cfg(unix)]
#[derive(Debug, PartialEq)]
struct Asked<'a> {
    flags: Vec<&'a str>,
    folder: Option<&'a str>,
}

/// `args` for `ls`, `stop` and `restart` alike. Options end at `--`, and every word after it is a
/// folder, as one named `--all` or `--expect=notes` is when Desktop names a far bookmark's folder
/// as it's spelled (Codex's restart review, 1; codex-review on #285, 4). Before it, what starts
/// with a dash is an option, among `allowed` or `--all`, never a folder. One allowed as `--name=`
/// takes a value after its `=`, once.
#[cfg(unix)]
fn parse<'a>(args: &[&'a str], allowed: &[&str]) -> Result<Asked<'a>, String> {
    let (options, folders) = match args.iter().position(|a| *a == "--") {
        Some(at) => (&args[..at], &args[at + 1..]),
        None => (args, &[][..]),
    };
    let (flags, mut words): (Vec<&str>, Vec<&str>) =
        options.iter().partition(|a| a.starts_with('-'));
    words.extend(folders);
    let takes = |a: &str, f: &str| a == f || a.ends_with('=') && f.starts_with(a);
    if let Some(other) =
        (flags.iter()).find(|f| **f != "--all" && !allowed.iter().any(|a| takes(a, f)))
    {
        return Err(format!("{other} isn't an option here"));
    }
    if let Some(twice) = (allowed.iter())
        .filter(|a| a.ends_with('='))
        .find(|a| flags.iter().filter(|f| takes(a, f)).count() > 1)
    {
        return Err(format!("{twice} was given more than once"));
    }
    if words.len() > 1 {
        return Err("only one folder can be named".into());
    }
    if flags.contains(&"--all") {
        if !words.is_empty() {
            return Err("a folder can't be named with --all".into());
        }
        if let Some(one) = flags.iter().find(|f| f.contains('=')) {
            let name = one.split('=').next().unwrap_or(one);
            return Err(format!(
                "{name} names one server, so it can't go with --all"
            ));
        }
    }
    Ok(Asked {
        flags,
        folder: words.first().copied(),
    })
}

/// Says why a command can't be done as it was given: nothing was asked and nothing stopped.
#[cfg(unix)]
fn misused(why: &str) -> ExitCode {
    eprint!("cellix server: {}\n\n{HELP}", plain(why));
    ExitCode::from(code::USAGE)
}

/// A folder as its server knows it.
#[cfg(unix)]
fn named_folder(named: &Path) -> Result<PathBuf, u8> {
    dunce::canonicalize(named).map_err(|e| {
        eprintln!("cellix server: {}: {e}", shown(named));
        code::USAGE
    })
}

/// A folder to act on, and with `--all`, the identity of the server found there.
#[cfg(unix)]
type Target = (PathBuf, Option<String>);

/// The folders `cellix server verb` was asked to act on, as each server knows its folder, and the
/// flags among `allowed`. With `--all`, what's left out is said on standard error, also where
/// nothing is left to act on, and so is each server that doesn't say whose cache it's in. Last,
/// the exit code of a server passed over that may be this cache's: done where there's none.
#[cfg(unix)]
fn targets<'a>(
    verb: &str,
    args: &[&'a str],
    allowed: &[&str],
) -> Result<(Vec<Target>, Vec<&'a str>, u8), u8> {
    let asked = parse(args, allowed).map_err(|why| {
        let _ = misused(&why);
        code::USAGE
    })?;
    if !asked.flags.contains(&"--all") {
        let named = asked.folder.map_or_else(
            || std::env::current_dir().unwrap_or_default(),
            PathBuf::from,
        );
        return Ok((vec![(named_folder(&named)?, None)], asked.flags, code::DONE));
    }
    let mut found = found();
    let (unseen, mut passed) = unseen(&found);
    if found.listed.is_empty() && !asked.flags.contains(&"--json") {
        // As `server ls` says it: what runs with no server is named, never "nothing" (#132).
        print!("{}", ls_text(&found, unseen));
    } else {
        for line in found.out.iter().chain(&unseen) {
            eprintln!("cellix server {verb}: left out: {}", plain(line));
        }
    }
    // Whose it is isn't known of one that didn't say though asked twice, and it may be another
    // cache's: never taken for this one's (codex-review on #285). One up to 0.41.1 answers, and
    // has nothing to say of it: that one is taken, and said to be.
    found.listed.retain(|server| {
        let heard = server.kept != Kept::Unheard;
        if !heard {
            passed = code::HUNG;
            let ask = by_name(&server.folder, verb).unwrap_or_else(|gone| format!("; {gone}"));
            let line = format!(
                "{}: its server didn't answer when asked where it keeps its sessions, so it may \
                 be another cache folder's{ask}",
                server.folder.display()
            );
            eprintln!("cellix server {verb}: left out: {}", plain(&line));
        }
        heard
    });
    for server in &found.listed {
        if let Some(why) = server.kept.unseen() {
            eprintln!(
                "cellix server {verb}: {}: whose cache folder its server uses isn't known, as \
                 {why}; --all takes it, as this command's names the folder",
                plain(&server.folder.display().to_string())
            );
        }
    }
    let folders = (found.listed.into_iter())
        .map(|server| (server.folder, Some(server.runtime)))
        .collect();
    Ok((folders, asked.flags, passed))
}

/// Why nothing was done to the server that answers for `folder` now: it isn't the one chosen, and
/// what was agreed to was never said of it.
#[cfg(unix)]
fn replaced(folder: &Path) -> (u8, String) {
    (
        code::FAILED,
        format!(
            "the server for {} was left alone: another has taken its place since it was looked at",
            folder.display()
        ),
    )
}

/// Runs `act` on each folder, saying what came of it, as a line of JSON with `json`, which a
/// caller such as Desktop reads to say why (Codex's recheck of #107, 14); the exit code is the
/// first that isn't done, else `passed`, of what was passed over before.
#[cfg(unix)]
fn each(
    folders: &[Target],
    json: bool,
    passed: u8,
    mut act: impl FnMut(&Path, Option<&str>) -> Result<String, (u8, String)>,
) -> ExitCode {
    let mut first = code::DONE;
    for (folder, meant) in folders {
        let (code, said) = match act(folder, meant.as_deref()) {
            Ok(said) => (code::DONE, said),
            Err(failed) => failed,
        };
        if json {
            let line = serde_json::json!({"folder": folder, "code": code, "said": said});
            println!("{line}");
        } else if code == code::DONE {
            println!("{}", plain(&said));
        } else {
            eprintln!("cellix server: {}", plain(&said));
        }
        if first == code::DONE {
            first = code;
        }
    }
    ExitCode::from(if first == code::DONE { passed } else { first })
}

#[cfg(unix)]
fn running_here(folder: &Path) -> Result<String, (u8, String)> {
    match cellix_agent::route::running_runtime_within(folder, PROBE) {
        Some(runtime) => Ok(runtime),
        None => Err(not_running(folder)),
    }
}

/// What's there for a folder whose server didn't answer.
#[cfg(unix)]
#[derive(Debug, PartialEq, Eq)]
enum Quiet {
    /// Nothing: no server, or the socket one left as it was killed.
    None,
    /// One that holds the folder: it starts, ends or hangs.
    Holds,
    /// No lock is held, and something listens: a cleaner of old files took the lock, or it's a
    /// window from before 0.21, which had none (claude-1 on #285).
    Listens,
    /// It couldn't be told, and why.
    Unknown(String),
}

#[cfg(unix)]
fn quiet(folder: &Path) -> Quiet {
    let socket = cellix_agent::socket_path(folder);
    if cellix_agent::route::held_at(&socket) {
        return Quiet::Holds;
    }
    let connected = cellix_agent::route::listener_pid(folder, PROBE);
    listens(connected, &socket, Path::new(ending::LOOK))
}

/// What connecting to `socket` says of a server that didn't answer: only a socket that isn't
/// there, or that refuses with no process holding it, is none's. macOS refuses a connection to a
/// full queue as it does one to a socket left behind, so `look` tells them apart; where it can't,
/// that's said (codex-review on #285).
#[cfg(unix)]
fn listens(connected: std::io::Result<Option<u32>>, socket: &Path, look: &Path) -> Quiet {
    use std::io::ErrorKind;
    match connected {
        Ok(_) => Quiet::Listens,
        Err(e) => match e.kind() {
            ErrorKind::NotFound => Quiet::None,
            // It takes no more connections: its queue is full.
            ErrorKind::TimedOut => Quiet::Listens,
            ErrorKind::ConnectionRefused => match ending::holds(socket, look) {
                Ok(true) => Quiet::Listens,
                Ok(false) => Quiet::None,
                Err(why) => Quiet::Unknown(why),
            },
            _ => Quiet::Unknown(e.to_string()),
        },
    }
}

#[cfg(unix)]
fn not_running(folder: &Path) -> (u8, String) {
    let look = crate::hold::look_running(&crate::hold::folder_of(folder));
    let more = elsewhere(&look).map_or_else(String::new, |more| format!("; {more}"));
    // One may run and not be asked: never said to be none (0.40.1).
    if let Some(why) = cellix_agent::sockets_refused() {
        let folder = folder.display();
        return (
            code::FAILED,
            format!("the server for {folder} can't be asked: {why}{more}"),
        );
    }
    let (folder_named, wait) = (folder.display(), PROBE.as_secs());
    match quiet(folder) {
        Quiet::Holds => {
            return (
                code::HUNG,
                format!(
                    "the server for {folder_named} holds the folder and didn't answer within \
                     {wait} s: it may be busy, starting or ending{more}"
                ),
            );
        }
        Quiet::Listens => {
            return (
                code::HUNG,
                format!(
                    "something listens on the socket of the server for {folder_named} and didn't \
                     answer as one within {wait} s: it may be busy, or an old Cellix{more}"
                ),
            );
        }
        Quiet::Unknown(why) => {
            return (
                code::FAILED,
                format!("whether a server runs for {folder_named} can't be told: {why}{more}"),
            );
        }
        Quiet::None => {}
    }
    (
        code::NOT_RUNNING,
        format!("no workspace server runs for {}{more}", folder.display()),
    )
}

/// What runs in the folder's side pane, by name, as its hosts say: what goes on when its
/// server is ended.
#[cfg(unix)]
fn running_in(folder: &Path) -> Vec<String> {
    names_in(&crate::hold::folder_of(folder))
}

/// What runs under a host in the sessions folder `kept`, by name.
#[cfg(unix)]
fn names_in(kept: &Path) -> Vec<String> {
    (crate::hold::look_running(kept).running.into_iter())
        .map(|(name, _)| name)
        .collect()
}

/// Ends `target`, the folder's server, which doesn't answer: once confirmed, in a terminal or
/// by `force`, as what it hadn't saved is lost, and only while it's still that process, this
/// user's Cellix (`ending`). With `start`, this Cellix's server is started to take the folder
/// as it goes (`launch_after`).
#[cfg(unix)]
fn end_hung(
    folder: &Path,
    target: &ending::Ident,
    force: bool,
    expect: Option<&str>,
    start: bool,
) -> Result<ending::Went, (u8, String)> {
    let procs = ending::System;
    let pid = target.pid;
    let inode = || socket_inode(folder);
    let (bound, id) = named(folder, target);
    // Looked at again right before it's ended.
    if let Some(expect) = expect {
        asked_about(folder, expect, bound, &id)?;
    }
    if let Some(why) = ending::not_ours(target, ending::Processes::me(&procs)) {
        return Err((
            code::FAILED,
            format!(
                "the server for {} doesn't answer, and process {pid}, which holds its socket, \
                 was left alone: {why}",
                folder.display()
            ),
        ));
    }
    let running = running_in(folder);
    let keeps = if running.is_empty() {
        String::new()
    } else {
        let verb = if running.len() == 1 { "keeps" } else { "keep" };
        format!("; {} {verb} running", running.join(", "))
    };
    let confirmed = force
        || agreed(&format!(
            "The server for {} (process {pid}) doesn't answer. Ending it loses the edits it \
             hadn't saved, and ends any agent's conversation over ACP or terminal no host \
             holds{keeps}. End it and start it again?",
            folder.display()
        ));
    if !confirmed {
        // What a program asks to end it by, only while it's still this one.
        println!(
            "{}",
            serde_json::json!({"hung": {
                "pid": pid,
                "started": target.started,
                "socket": bound,
                "id": id,
            }})
        );
        return Err((
            code::HUNG,
            format!(
                "the server for {} (process {pid}) doesn't answer. Ending it loses the edits \
                 it hadn't saved, and ends any agent's conversation over ACP or terminal no \
                 host holds{keeps}. `cellix server restart --force {}` ends it and starts it \
                 again",
                folder.display(),
                folder.display()
            ),
        ));
    }
    let listening = || {
        // A socket made again since is another server's, whoever holds it.
        if inode() != bound {
            return Err("its socket was made again".to_string());
        }
        ending::listener(&procs, folder, PROBE).map(|listener| listener.map(|found| found.pid))
    };
    if start {
        // Not started, the windows start one as they reconnect, as without `--start`.
        let _ = crate::server::launch_after(folder, || said_waiting(folder));
    }
    let answers = || cellix_agent::route::running_runtime_within(folder, PROBE).is_some();
    // Its ending was confirmed, with what can't move: asked once more to step down, it's
    // asked to end those too, as a signal would.
    let step_down = || crate::server::step_down_ending_of(folder, pid, None);
    let went = ending::end_confirmed(&procs, target, listening, answers, step_down, STEP_DOWN)
        .map_err(|why| {
            (
                code::FAILED,
                format!("{why}, the server for {}", folder.display()),
            )
        })?;
    if went == ending::Went::Ended {
        // Said as soon as it's so, of the server as it was named, whatever comes of starting
        // another: a program that asked knows it was ended, and its edits lost, though the
        // restart then fails. It read that from the words said, and a folder named "so it was
        // ended" was taken for one (restart review, 5).
        println!("{}", serde_json::json!({ "ended": { "id": id } }));
    }
    Ok(went)
}

/// Says on standard output, for a program that asked, that the restart is done: with the
/// version of Cellix the new server runs where it was started here, and what kept running.
#[cfg(unix)]
fn said_restarted(version: Option<&str>, keeps: &[String]) {
    println!(
        "{}",
        serde_json::json!({ "restarted": { "version": version, "keeps": keeps } })
    );
}

/// Whether ending `ending`, what can't move to a new server, is confirmed: at a terminal, by the
/// person; otherwise, exit 6 with what would end on standard output, for a program to ask about
/// and run again with `--anyway`. No is the answer given by Enter.
#[cfg(unix)]
fn ending_confirmed(folder: &Path, ending: &[String]) -> Result<(), (u8, String)> {
    let names = and_list(ending);
    if agreed(&format!(
        "{names} can't move to the new server, so restarting {} ends {}. Restart anyway?",
        folder.display(),
        if ending.len() == 1 { "it" } else { "them" }
    )) {
        return Ok(());
    }
    println!("{}", serde_json::json!({ "ending": ending }));
    Err((
        code::STAYING,
        format!(
            "{} wasn't restarted: {names} can't move to the new server. `cellix server restart \
             --anyway -- {}` restarts it anyway, ending them",
            folder.display(),
            folder.display()
        ),
    ))
}

/// Names in a line of words: "A", "A and B", "A, B and C".
fn and_list(names: &[String]) -> String {
    match names.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

/// The inode of the folder's socket: its file is made anew by each server that binds it.
#[cfg(unix)]
fn socket_inode(folder: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(cellix_agent::socket_path(folder))
        .ok()
        .map(|m| m.ino())
}

/// What names `target`, the folder's server, and no other: its process, when that started,
/// and its socket's inode, as `PID-STARTED-INODE` (batch 5 review, B1). With the inode, if
/// it has one.
#[cfg(unix)]
fn named(folder: &Path, target: &ending::Ident) -> (Option<u64>, String) {
    let bound = socket_inode(folder);
    let id = format!("{}-{}-{}", target.pid, target.started, bound.unwrap_or(0));
    (bound, id)
}

/// Whether the server is still the one `--expect` names: nothing is done to another.
#[cfg(unix)]
fn asked_about(
    folder: &Path,
    expect: &str,
    bound: Option<u64>,
    id: &str,
) -> Result<(), (u8, String)> {
    if bound.is_some() && expect == id {
        return Ok(());
    }
    Err((
        code::FAILED,
        format!(
            "the server for {} was left alone: it isn't the one that was asked about \
             ({expect}), as it's {id} now. Restart it again to be asked about this one",
            folder.display()
        ),
    ))
}

/// Says the restart waits for the new server to be in line for `folder`, before the old one
/// is asked to go.
#[cfg(unix)]
fn said_waiting(folder: &Path) {
    eprintln!(
        "cellix server: waiting for the new server for {} to be ready, before the old one goes",
        shown(folder)
    );
}

/// The server that took the folder after process `before`, once it answers: what `--start`
/// started, or a window's, should one have come first. None if none answers in a few seconds.
#[cfg(unix)]
fn started_after(folder: &Path, before: Option<u32>) -> Option<cellix_agent::route::ServerFacts> {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if let Some(facts) = cellix_agent::route::server_facts(folder)
            && Some(facts.pid) != before
        {
            return Some(facts);
        }
        if std::time::Instant::now() > until {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Steps the server down, keeping its sessions and writing what's unsaved, and starts the
/// installed Cellix in its place, waiting for it as a client waits. One that doesn't answer is
/// ended once that's confirmed (`end_hung`). With `start`, this Cellix's server is started as
/// the old one goes, even with nothing running for it to keep it (#109). `runtime` is the one the
/// caller named, `meant` the one `--all` found: no other is asked to go, nor ended.
#[cfg(unix)]
fn restart(
    folder: &Path,
    (force, anyway): (bool, bool),
    expect: Option<&str>,
    (runtime, meant): (Option<&str>, Option<&str>),
    start: bool,
) -> Result<String, (u8, String)> {
    let (running, peer) = cellix_agent::route::runtime_and_peer(folder, PROBE).unzip();
    let answering = running.is_some();
    // One `--all` found answered then. What says nothing now may be another, and what was agreed
    // to isn't said of it: it's neither asked to go nor ended (codex-review on #285).
    match (meant, &running) {
        (Some(_), None) => return Err(not_running(folder)),
        (Some(meant), Some(now)) if meant != now.as_str() => return Err(replaced(folder)),
        _ => {}
    }
    // Asked of the server a window reached, by its runtime, it does nothing to another that
    // answers there now: a link repointed since names another workspace (Codex's restart
    // review, 2). One that doesn't answer can't say, and is asked about by its process.
    if let (Some(meant), Some(now)) = (runtime, &running)
        && meant != now.as_str()
    {
        return Err((
            code::FAILED,
            format!(
                "the server for {} was left alone: it isn't the one this was asked of",
                folder.display()
            ),
        ));
    }
    let procs = ending::System;
    // The server is the process listening on its socket, as the system says: what answers on
    // it, whatever it says of itself, and one that's hung and says nothing. What it says of
    // itself only has to agree.
    let said = answering
        .then(|| cellix_agent::route::server_facts(folder).map(|f| f.pid))
        .flatten();
    let listener = ending::listener(&procs, folder, PROBE);
    let before = match ending::target_of(listener, answering, said) {
        Ok(target) => Some(target),
        Err(ending::TargetError::NotRunning) => return Err(not_running(folder)),
        Err(ending::TargetError::Unknown(_)) if cellix_agent::sockets_refused().is_some() => {
            return Err(not_running(folder));
        }
        Err(ending::TargetError::Unknown(why)) => {
            return Err((
                code::FAILED,
                format!(
                    "the server for {} was left alone: {why}. Find its process with \
                     `ps -ax | grep 'cellix serve'`, end it, and open the workspace again",
                    folder.display()
                ),
            ));
        }
    };
    // The process that listens is the one that said which server it is: else another has taken the
    // folder between the two looks, and what's done by its process would be done to that one.
    if answering
        && let Some(target) = &before
        && peer.flatten() != Some(target.pid)
    {
        return Err(replaced(folder));
    }
    // Asked to end a server by name, it does nothing at all to another.
    if let (Some(expect), Some(target)) = (expect, &before) {
        let (bound, id) = named(folder, target);
        asked_about(folder, expect, bound, &id)?;
    }
    // One that's hung answers nothing and doesn't go: it's ended, as Force Quit ends an app,
    // once that's confirmed. Its agents run in hosts of their own and go on.
    let mut ended = false;
    if !answering {
        let Some(target) = &before else {
            return Err(not_running(folder));
        };
        ended = end_hung(folder, target, force, expect, start)? == ending::Went::Ended;
    } else {
        // With `start`, this Cellix's server waits to take the folder as the old one lets it
        // go: an older window that starts its own Cellix's as it reconnects finds it taken.
        // Should the old one stay, as one running what can't move does until that's
        // confirmed, it waits on, for a restart confirmed then, and ends after `AFTER`.
        // One that never gets in line leaves the old one where it is, and says why: asked
        // to go all the same, it left the folder to whichever window reconnected first.
        if start && let Err(e) = crate::server::launch_after(folder, || said_waiting(folder)) {
            return Err((
                code::FAILED,
                format!(
                    "the server for {} was left running: the new one, started to take its \
                     place, {e}",
                    folder.display()
                ),
            ));
        }
        let started = start;
        // Asked only of the process found listening, on the connection that asks. One that
        // runs what can't move stays and says what: that's put to the person, and the server
        // asked again, ending them, only once they agree (restart review, 3).
        let mut asked = match &before {
            Some(target) if anyway => {
                crate::server::step_down_ending_of(folder, target.pid, running.as_deref())
            }
            Some(target) => crate::server::step_down_of(folder, target.pid, running.as_deref()),
            None => crate::server::Ending::NotTaken,
        };
        if let (crate::server::Ending::Staying(ending), Some(target)) = (&asked, &before) {
            ending_confirmed(folder, ending)?;
            asked = crate::server::step_down_ending_of(folder, target.pid, running.as_deref());
        }
        if asked == crate::server::Ending::Elsewhere {
            return Err(replaced(folder));
        }
        // One that says why it stays isn't hung, and isn't ended: it says why (Codex's recheck
        // of #107, 14 and 15).
        if let crate::server::Ending::Stays { why, .. } = &asked {
            return Err((
                code::FAILED,
                format!("{} not restarted: {why}", folder.display()),
            ));
        }
        if let Some(target) = &before
            && !ending::gone_within(&procs, target, STEP_DOWN)
        {
            // Started already, as it was asked to step down.
            let start = start && !started;
            ended = end_hung(folder, target, force, expect, start)? == ending::Went::Ended;
        } else if asked == crate::server::Ending::NotTaken {
            return Err((
                code::FAILED,
                format!("the server for {} didn't step down", folder.display()),
            ));
        }
    }
    // With agents or jobs running, the new server is started for them, and they keep it. With
    // none, its windows start it as they reconnect: one started here would end as this left,
    // just as a window reached it, and a terminal takes that goodbye as a stop.
    let keeps = !running_in(folder).is_empty();
    // Started here, the new server is this Cellix's, and is said as it answers.
    let new = (start && !keeps)
        .then(|| started_after(folder, before.as_ref().map(|b| b.pid)))
        .flatten();
    if let (Some(after), false) = (&new, ended) {
        return Ok(format!(
            "Restarted {} with Cellix {} (process {} was {})",
            folder.display(),
            after.version,
            after.pid,
            before.as_ref().map_or(0, |b| b.pid)
        ));
    }
    if !keeps {
        said_restarted(None, &[]);
        return Ok(if ended {
            format!(
                "Restarted {}: its server didn't answer, so it was ended, and the edits it \
                 hadn't saved were lost",
                folder.display()
            )
        } else {
            format!(
                "Restarted {}: its windows start the new server as they reconnect",
                folder.display()
            )
        });
    }
    let mut hello = Vec::new();
    let greeting = cellix_wire::ClientMsg::Hello(cellix_wire::Hello {
        major: cellix_wire::MAJOR,
        minor: cellix_wire::MINOR,
        version: env!("CARGO_PKG_VERSION").into(),
        client: cellix_wire::ClientKind::Test,
        runtime: None,
        display: cellix_wire::Display::default(),
        caps: cellix_wire::Caps::default(),
    });
    let failed = |e: std::io::Error| (code::FAILED, format!("{}: {e}", folder.display()));
    cellix_wire::write(&mut hello, &greeting, false).map_err(failed)?;
    let reached = crate::server::reach(folder, &hello, None).map_err(failed)?;
    drop(reached);
    let after = cellix_agent::route::server_facts(folder);
    let kept = running_in(folder);
    let started = match (&after, before.as_ref().map(|b| b.pid)) {
        (Some(after), Some(before)) if after.pid != before => Some(after.version.as_str()),
        _ => None,
    };
    said_restarted(started, &kept);
    if ended {
        return Ok(format!(
            "Restarted {}: its server didn't answer, so it was ended, and the edits it hadn't \
             saved were lost; {} kept running",
            folder.display(),
            running_in(folder).join(", ")
        ));
    }
    Ok(match (after, before.map(|b| b.pid)) {
        (Some(after), Some(before)) if after.pid != before => format!(
            "Restarted {} with Cellix {} (process {} was {before})",
            folder.display(),
            after.version,
            after.pid
        ),
        _ => format!("Restarted {}", folder.display()),
    })
}

/// How long a server has to go once asked to step down.
#[cfg(unix)]
const STEP_DOWN: std::time::Duration = std::time::Duration::from_secs(10);

/// What `cellix server stop` leaves running, said after: what an earlier Cellix left, or may
/// have, runs on, as nothing but the person closing its tab stops it (`Session::runs_on`),
/// `server stop` with or without `--yes` among them (972979ce review, 1).
#[cfg(unix)]
fn runs_on(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => format!(
            ". {one} runs on: an earlier Cellix left it running, so only closing its tab in \
             Cellix stops it"
        ),
        more => format!(
            ". {} run on: an earlier Cellix left them running, so only closing their tabs in \
             Cellix stops them",
            more.join(", ")
        ),
    }
}

/// What `server stop` asks about, as it stops it, and what it says runs on, of `left`.
#[cfg(unix)]
fn sorted(left: Vec<Host>) -> (Vec<Host>, Vec<Host>) {
    let (earlier, running) = (left.into_iter()).partition(|(name, socket)| {
        name != crate::hold::UNREAD && crate::hold::said_earlier(socket)
    });
    (running, earlier)
}

/// What a host runs, by name, and its socket.
#[cfg(unix)]
type Host = (String, PathBuf);

/// A socket and which file it is: a host's own name for as long as it lives. What it runs may
/// be called as another's is.
#[cfg(unix)]
type Socket = (PathBuf, (u64, u64));

#[cfg(unix)]
fn socket_of((_, path): &Host) -> Option<Socket> {
    use std::os::unix::fs::MetadataExt as _;
    let meta = std::fs::symlink_metadata(path).ok()?;
    Some((path.clone(), (meta.dev(), meta.ino())))
}

/// How long a host has to take the connection that tells it from another.
#[cfg(unix)]
const REACH: std::time::Duration = std::time::Duration::from_millis(500);

/// `hosts` with those of one name, among themselves or `ended`, told apart by their process, or
/// by their socket where that can't be asked.
#[cfg(unix)]
fn told_apart(hosts: Vec<Host>, ended: &[String]) -> Vec<Host> {
    let names: Vec<String> = hosts.iter().map(|(name, _)| name.clone()).collect();
    (hosts.into_iter())
        .map(|(name, path)| {
            let same = |other: &&String| **other == name;
            if names.iter().filter(same).count() + ended.iter().filter(same).count() < 2 {
                return (name, path);
            }
            // One that takes no more connections would hold a stop that's done for good.
            let pid = crate::hold::reach_host(&path, REACH)
                .ok()
                .and_then(|host| cellix_agent::route::stream_peer(&host));
            let which = match pid {
                Some(pid) => format!("process {pid}"),
                None => (path.file_name())
                    .map_or_else(String::new, |f| f.to_string_lossy().into_owned()),
            };
            (format!("{name} ({which})"), path)
        })
        .collect()
}

/// How long what a stopped server held is given to go before it's said to run on.
#[cfg(unix)]
const GOING: std::time::Duration = std::time::Duration::from_secs(2);

/// What's in a stopped server's sessions folder now, the only word on what still runs: `held`,
/// what it may have been ending as it went, is given a moment to go.
#[cfg(unix)]
fn after(place: &Place) -> crate::hold::Look {
    let until = std::time::Instant::now() + GOING;
    loop {
        let look = crate::hold::look_running(&place.looked);
        let going = (look.running.iter().chain(&look.silent))
            .any(|host| socket_of(host).is_some_and(|socket| place.held.contains(&socket)));
        if !going || std::time::Instant::now() >= until {
            return look;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// What stopping `server` does that the person is asked about, said as the question says it:
/// what runs in it, and the windows it closes, which the token names too (Codex's third look
/// at #107, 8). None where nothing would.
#[cfg(unix)]
fn stop_ends(server: &Server) -> Option<String> {
    let windows = server.windows.unwrap_or(0);
    let closes = match windows {
        0 => None,
        1 => Some("closes the 1 window showing it".to_string()),
        many => Some(format!("closes the {many} windows showing it")),
    };
    let (ends, unsure) = told_of(server);
    let ends = (!ends.is_empty()).then(|| format!("ends what runs in it: {}", ends.join(", ")));
    let unsure = (!unsure.is_empty()).then(|| {
        let they = if unsure.len() == 1 {
            "it hasn't"
        } else {
            "they haven't"
        };
        format!(
            "may leave {} running, as {they} answered yet",
            unsure.join(", ")
        )
    });
    let mut said: Vec<String> = [ends, closes, unsure].into_iter().flatten().collect();
    let last = said.pop()?;
    Some(if said.is_empty() {
        last
    } else {
        format!("{}, and {last}", said.join(", "))
    })
}

/// What runs in `server`: what a stop ends, and what it may not reach. One of two of a name is
/// taken for the other, which reads the same.
#[cfg(unix)]
fn told_of(server: &Server) -> (Vec<&str>, Vec<&str>) {
    let running = server.running.as_deref().unwrap_or_default();
    let mut ends: Vec<&str> = running.iter().map(String::as_str).collect();
    let unsure: Vec<&str> = server.may_run_on.iter().map(String::as_str).collect();
    for name in &unsure {
        if let Some(at) = ends.iter().rposition(|end| end == name) {
            ends.remove(at);
        }
    }
    (ends, unsure)
}

/// Ends the server and what runs in it, once confirmed where agents or jobs run: only what
/// was listed, which the server itself checks as it ends, and only once it says it went.
#[cfg(unix)]
fn stop(
    folder: &Path,
    yes: bool,
    expect: Option<&str>,
    meant: Option<&str>,
) -> Result<String, (u8, String)> {
    // The server this is about, from here to the connection that asks it to end: with `--all`,
    // the one found then, as another since may be another cache's (codex-review on #285).
    // Its process is the other end of the connection that said the runtime, never one another
    // connection reached, which may be another server's.
    let Some((runtime, peer)) = cellix_agent::route::runtime_and_peer(folder, PROBE) else {
        return Err(not_running(folder));
    };
    if meant.is_some_and(|meant| meant != runtime) {
        return Err(replaced(folder));
    }
    // As it is now, the moment before it's stopped: what it would end, by the server's count,
    // and the token that names it, which the question and the stop both stand for (Codex's
    // recheck of #107, 11). Asked of the server itself, by the socket it answered on, never
    // looked for in `servers`' list, which holds only the folders in this command's own cache:
    // one started where `XDG_CACHE_HOME` or `HOME` was another could never say (0.41.1's CI).
    let now = server_at(folder.to_path_buf(), runtime);
    // What it would end was said by another than the server chosen.
    if let (Some(peer), Some(said)) = (peer, now.pid)
        && peer != said
    {
        return Err(replaced(folder));
    }
    // What an earlier Cellix left runs on, whatever is stopped, and is said to after, as it's
    // found then (972979ce review, 1; codex-review on #285, 5): looked for where the server says it keeps its sessions, not where
    // this command would (codex-review on #285, 1).
    let looked = match &now.kept {
        Kept::Another(at) => at.clone(),
        _ => crate::hold::folder_of(folder),
    };
    let (held, _) = sorted(crate::hold::look_running(&looked).running);
    let place = Place {
        looked,
        held: held.iter().filter_map(socket_of).collect(),
        kept: now.kept.clone(),
        runtime: now.runtime.clone(),
        pid: peer,
    };
    if meant.is_some() && now.kept.elsewhere() {
        return Err((code::FAILED, left_out(Some(folder), now.pid, &now.kept)));
    }
    if now.token.is_empty() {
        // It couldn't say what it would end: one no window has opened yet, or one in a
        // window's own process. The person's word stops it and whatever runs there; never a
        // dead end (claude-1 on batch 13's Linux check).
        return stop_uncounted(folder, yes, expect, &place);
    }
    if expect.is_some_and(|expect| expect != now.token) {
        return Err((
            code::CHANGED,
            format!(
                "{} changed since it was listed; not stopped. List it again",
                folder.display()
            ),
        ));
    }
    if let Some(ends) = stop_ends(&now).filter(|_| !yes)
        && !agreed(&format!("Stopping {} {ends}. Stop it?", folder.display()))
    {
        return Err((
            code::NOT_CONFIRMED,
            format!(
                "{} not stopped: stopping it {ends}. Add --yes to stop it all the same",
                folder.display()
            ),
        ));
    }
    // Whatever runs is covered only by --yes with nothing listed beside it: what was given or
    // shown holds for the server that checks it, and no other (codex-review on #285, 3).
    let ending = if yes && expect.is_none() {
        crate::server::stop_agreed(folder, &now.token, place.chosen())
    } else {
        crate::server::stop(folder, &now.token, place.chosen())
    };
    finish(folder, ending, &place)
}

/// Where a server being stopped keeps its sessions, as it said, and the folder looked in for
/// what it leaves running: this command's own where it didn't say, which may not be all.
#[cfg(unix)]
struct Place {
    looked: PathBuf,
    kept: Kept,
    /// The hosts there before the stop that the server may hold: all but an earlier Cellix's.
    held: Vec<Socket>,
    /// Which server that is, and the process that said so, where the system says.
    runtime: String,
    pid: Option<u32>,
}

#[cfg(unix)]
impl Place {
    fn chosen(&self) -> crate::server::Chosen<'_> {
        (&self.runtime, self.pid)
    }
}

/// The sessions folder a server says it keeps, to be looked at: another process named it, so
/// only an absolute path to a real folder, no link, that's this user's and closed to everyone
/// else, that can be printed, and only from a server whose `socket` is this user's. It's only
/// ever read, but for a connection to each host's socket in it, on which nothing is sent.
#[cfg(unix)]
fn told(socket: &Path, kept: &str) -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt as _;
    // SAFETY: getuid has no failure and touches no memory.
    let me = unsafe { libc::getuid() };
    let kept = PathBuf::from(kept);
    let socket = std::fs::symlink_metadata(socket).ok()?;
    let meta = std::fs::symlink_metadata(&kept).ok()?;
    let ours = socket.uid() == me && meta.uid() == me;
    let printed = !kept.to_string_lossy().chars().any(char::is_control);
    (ours && printed && kept.is_absolute() && meta.is_dir() && meta.mode() & 0o077 == 0)
        .then_some(kept)
}

/// `stop` of a server that couldn't say what stopping it would end: with `--yes`, or a yes
/// asked for here, it's stopped with whatever runs in it, as the person agreed, by a key only
/// this machine's CLI can leave, and what it ended is said as the server counted it then. A
/// token listed before can't be checked, so a stop by one is refused, saying how to go on.
#[cfg(unix)]
fn stop_uncounted(
    folder: &Path,
    yes: bool,
    expect: Option<&str>,
    place: &Place,
) -> Result<String, (u8, String)> {
    if expect.is_some() {
        return Err((
            code::CHANGED,
            format!(
                "{} not stopped: its server can't say now what stopping it would end, so what \
                 was listed can't be checked. Without --expect, --yes stops it and whatever \
                 runs in it",
                folder.display()
            ),
        ));
    }
    if !yes
        && !agreed(&format!(
            "{}'s server couldn't say what stopping it would end. Stop it and whatever runs in it?",
            folder.display()
        ))
    {
        return Err((
            code::NOT_CONFIRMED,
            format!(
                "{} not stopped: its server couldn't say what stopping it would end. Add \
                 --yes to stop it and whatever runs in it",
                folder.display()
            ),
        ));
    }
    if yes {
        // The person's word covers it, and they're told what it covered (#285). Never as
        // `cellix server: `, which Desktop reads for the reason a command failed.
        eprintln!(
            "cellix server stop: {}'s server couldn't list what runs in it: stopping it and \
             whatever does",
            shown(folder)
        );
    }
    let (key, older) = crate::server::mint_whatever(folder, &place.runtime).map_err(|e| {
        (
            code::FAILED,
            format!(
                "{} not stopped: the stop's key couldn't be left beside its server's socket ({e})",
                folder.display()
            ),
        )
    })?;
    let expect = format!("{}{key}", cellix_wire::STOP_WHATEVER);
    let ending = crate::server::stop_agreed(folder, &expect, place.chosen());
    crate::server::withdraw_whatever(folder, &key);
    // Refused in the words of an earlier Cellix's, which looks for the key in its own cache
    // folder alone, and says to add the --yes that was given. What else is refused, as for a
    // spent key or edits that couldn't be kept, is the server's own to say.
    if let crate::server::Ending::Stays { why, .. } = &ending
        && why.starts_with("a stop of whatever runs is taken only from")
    {
        return Err((code::FAILED, needs_its_cache(folder, older.err().as_ref())));
    }
    finish(folder, ending, place)
}

/// Why a server up to 0.41.1 refused a stop the person agreed to, and what it needs: the stop's
/// key in its own cache folder, where this command couldn't leave it (`failed`), or left it in
/// another.
#[cfg(unix)]
fn needs_its_cache(folder: &Path, failed: Option<&std::io::Error>) -> String {
    let place = crate::hold::folder_of(folder);
    let place = place.display();
    let why = match failed {
        Some(e) => format!("couldn't be left in {place} ({e})"),
        None => format!("was left in {place}, not where that server looks"),
    };
    format!(
        "{} not stopped: its server is an earlier Cellix's, which takes a stop only by a key in \
         its own cache folder, and the key {why}. Run the same command with XDG_CACHE_HOME and \
         HOME as they were where that server started, and that folder writable",
        folder.display()
    )
}

/// What `server stop` says of how `ending` came out: `place` is where its server keeps its
/// sessions, where what still runs is looked for once it went, and nowhere before.
#[cfg(unix)]
fn finish(
    folder: &Path,
    ending: crate::server::Ending,
    place: &Place,
) -> Result<String, (u8, String)> {
    let rest = |found: Option<String>| {
        let Some(why) = place.kept.unseen() else {
            return found;
        };
        let unseen = format!("what it left running couldn't be seen from here, as {why}");
        Some(match found {
            Some(found) => format!("{found}; {unseen}"),
            None => unseen,
        })
    };
    // What's in its folder once it's stopped: what an earlier Cellix left, which runs on, and
    // what else its server didn't hold, named, never "nothing" (#132).
    let left = |ended: &[String]| {
        let mut look = after(place);
        let (_, earlier) = sorted(look.running.clone());
        look.running = told_apart(look.running, ended);
        let (on, others): (Vec<Host>, Vec<Host>) = (look.running.into_iter())
            .partition(|(_, socket)| earlier.iter().any(|(_, one)| one == socket));
        look.running = others;
        let on: Vec<String> = on.into_iter().map(|(name, _)| name).collect();
        (runs_on(&on), rest(elsewhere(&look)))
    };
    match ending {
        crate::server::Ending::Gone => {
            let (on, left) = left(&[]);
            Ok(format!(
                "Stopped {}{on}{}",
                folder.display(),
                left.map_or_else(String::new, |left| format!("; {left}"))
            ))
        }
        crate::server::Ending::Ended(ended) => {
            let ended: Vec<String> = ended.iter().map(|n| crate::hold::shown(n)).collect();
            let (on, left) = left(&ended);
            let said = match (ended.as_slice(), &left) {
                ([], None) if on.is_empty() => ", with nothing running in it".to_string(),
                ([], _) => ", ending nothing its server held".to_string(),
                (ended, _) => format!(", ending {}", and_list(ended)),
            };
            Ok(format!(
                "Stopped {}{said}{on}{}",
                folder.display(),
                left.map_or_else(String::new, |left| format!("; {left}"))
            ))
        }
        crate::server::Ending::NotTaken => Err((
            code::FAILED,
            format!("the server for {} didn't stop", folder.display()),
        )),
        crate::server::Ending::Stays { changed, why } => Err((
            if changed { code::CHANGED } else { code::FAILED },
            format!("{} not stopped: {why}", folder.display()),
        )),
        crate::server::Ending::Unanswered => Err((
            code::HUNG,
            format!(
                "the server for {} took the stop but didn't say it went, so it isn't known \
                 whether it stopped{}",
                folder.display(),
                by_name(folder, "ls").unwrap_or_else(|gone| format!("; {gone}"))
            ),
        )),
        crate::server::Ending::Elsewhere => Err(replaced(folder)),
        // A stop keeps no session, so this doesn't come of it; said as what it is should it.
        crate::server::Ending::Staying(ending) => Err((
            code::FAILED,
            format!(
                "{} not stopped: {} would end with it",
                folder.display(),
                and_list(&ending)
            ),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What an earlier Cellix left runs on through `server stop`, and the person is told so,
    /// and how to stop it (972979ce review, 1).
    #[test]
    #[cfg(unix)]
    fn server_stop_says_what_an_earlier_cellix_left_runs_on() {
        assert_eq!(runs_on(&[]), "");
        assert!(runs_on(&["Terminal".into()]).contains("Terminal runs on"));
        assert!(runs_on(&["Terminal".into()]).contains("only closing its tab"));
        assert!(runs_on(&["A".into(), "B".into()]).contains("A, B run on"));
    }

    /// A host whose notes can't be read is asked about, as what `server stop` may stop: it
    /// may well be a current one, which the server holds by its own connection and stops,
    /// and it was said to run on, unasked (9502151b review, 1). Only one whose notes say it
    /// has no token runs on.
    #[test]
    #[cfg(unix)]
    fn server_stop_asks_about_a_host_it_cant_read_and_never_says_it_runs_on() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let job = |id: &str| {
            format!(
                r#"{{"name":"x","argv":["sh"],"env":[],"folder":"/","size":[80,24],"pixels":[0,0],"member":null{id}}}"#
            )
        };
        std::fs::write(folder.join("1-1.json"), job("")).unwrap();
        std::fs::write(folder.join("2-2.json"), "not notes").unwrap();
        // Notes, but not a job's, nor a host's: nothing says whose (841266a5 review, 3).
        std::fs::write(folder.join("4-4.json"), "{}").unwrap();
        std::fs::write(
            folder.join("3-3.json"),
            job(r#","id":"0123456789abcdef0123456789abcdef""#),
        )
        .unwrap();
        let left = vec![
            ("Old".to_string(), folder.join("1-1.sock")),
            (crate::hold::UNREAD.to_string(), folder.join("2-2.sock")),
            ("New".to_string(), folder.join("3-3.sock")),
            (crate::hold::UNREAD.to_string(), folder.join("4-4.sock")),
        ];
        let (asked, runs_on) = sorted(left);
        let names = |hosts: Vec<Host>| hosts.into_iter().map(|(n, _)| n).collect::<Vec<_>>();
        let (asked, runs_on) = (names(asked), names(runs_on));
        assert_eq!(runs_on, vec!["Old".to_string()], "said to run on");
        assert_eq!(
            asked,
            vec![
                crate::hold::UNREAD.to_string(),
                "New".to_string(),
                crate::hold::UNREAD.to_string()
            ],
            "asked about"
        );
    }

    #[test]
    fn how_long_a_server_has_run_is_said_in_its_largest_units() {
        assert_eq!(lasted(40), "40s");
        assert_eq!(lasted(12 * 60 + 5), "12m");
        assert_eq!(lasted(3600 + 4 * 60), "1h 4m");
        assert_eq!(lasted(2 * 86_400 + 3 * 3600), "2d 3h");
    }

    /// The question before a stop names everything it ends, the windows as well as what runs,
    /// and is asked for a server with windows alone (Codex's third look at #107, 8).
    #[cfg(unix)]
    #[test]
    fn the_stop_question_names_the_windows_too() {
        let server = |running: &[&str], windows| Server {
            folder: "/home/dev/orchard".into(),
            runtime: "r".into(),
            version: None,
            pid: Some(7),
            windows: Some(windows),
            running: Some(running.iter().map(|r| r.to_string()).collect()),
            running_known: true,
            may_run_on: Vec::new(),
            token: "t".into(),
            memory_kb: None,
            cpu: None,
            uptime: None,
            kept: Kept::Here,
        };
        let asked = stop_ends(&server(&[], 2)).expect("asked with windows alone");
        assert!(asked.contains("2 windows"), "{asked}");
        let asked = stop_ends(&server(&["claude-1"], 1)).unwrap();
        assert!(
            asked.contains("claude-1") && asked.contains("1 window"),
            "{asked}"
        );
        assert_eq!(stop_ends(&server(&[], 0)), None, "nothing ends");
    }

    /// One a stop may not reach is listed, and never promised to end (#347).
    #[cfg(unix)]
    #[test]
    fn a_stop_never_promises_the_end_of_what_does_not_answer() {
        let server = Server {
            folder: "/home/dev/orchard".into(),
            runtime: "r".into(),
            version: None,
            pid: Some(7),
            windows: Some(0),
            running: Some(vec!["claude-1".into(), "lead".into()]),
            running_known: true,
            may_run_on: vec!["lead".into()],
            token: "t".into(),
            memory_kb: None,
            cpu: None,
            uptime: None,
            kept: Kept::Here,
        };
        assert_eq!(
            stop_ends(&server).as_deref(),
            Some(
                "ends what runs in it: claude-1, and may leave lead running, as it hasn't \
                 answered yet"
            )
        );
        let said = table(&[server]);
        assert!(
            said.contains("claude-1, lead (not answering yet)"),
            "{said}"
        );
    }

    /// A project marked as a workspace, with a host in its sessions folder that answers as one
    /// running `name`, and no server: what's left when its server went, or never came (#132).
    #[cfg(unix)]
    fn left_without_a_server(
        name: &str,
    ) -> (tempfile::TempDir, PathBuf, std::os::unix::net::UnixListener) {
        let dir = tempfile::tempdir().unwrap();
        let project = dunce::canonicalize(dir.path()).unwrap();
        crate::hold::mark_project(&project);
        let folder = crate::hold::folder_of(&project);
        let notes = format!(
            r#"{{"name":"{name}","argv":["sh"],"env":[],"folder":"/","size":[80,24],"pixels":[0,0],"member":null,"id":"0123456789abcdef0123456789abcdef"}}"#
        );
        std::fs::write(folder.join("1-1.json"), notes).unwrap();
        let host = std::os::unix::net::UnixListener::bind(folder.join("1-1.sock")).unwrap();
        (dir, project, host)
    }

    /// `server ls`, `stop` and `restart` look at a sessions folder and change nothing there: an
    /// entry whose host doesn't answer is left as it is, never taken away nor put aside, as
    /// it may be a host that's only busy (#132; orphans review, 1).
    #[test]
    #[cfg(unix)]
    fn the_server_commands_only_read_the_sessions_folder() {
        let (_dir, project, _host) = left_without_a_server("Codex");
        let folder = crate::hold::folder_of(&project);
        // Where a socket was: not one now, and no lock beside it.
        std::fs::write(folder.join("9-9.sock"), "").unwrap();
        std::fs::write(folder.join("9-9.json"), "{}").unwrap();
        let running = running_in(&project);
        assert!(running.contains(&"Codex".to_string()), "{running:?}");
        assert!(
            folder.join("9-9.sock").exists() && folder.join("9-9.json").exists(),
            "a look took an entry away"
        );
        assert!(
            !folder.join("stopped").join("9-9.json").exists(),
            "a look put an entry aside"
        );
    }

    /// Where no server answers but a session runs, `server ls` says so, by its folder and what
    /// runs, never that nothing runs (#132).
    #[test]
    #[cfg(unix)]
    fn server_ls_names_what_runs_with_no_server() {
        let (_dir, project, _host) = left_without_a_server("Claude Code");
        let found = found();
        let said = ls_text(&found, unseen(&found).0);
        assert!(
            said.contains("Claude Code") && said.contains(&project.display().to_string()),
            "{said}"
        );
        assert!(!said.contains("No workspace server runs"), "{said}");
    }

    /// `server stop` of a folder whose server is gone names what still runs there, left
    /// running, rather than only that no server runs for it (#132).
    #[test]
    #[cfg(unix)]
    fn server_stop_with_no_server_names_what_runs_on() {
        let (_dir, project, _host) = left_without_a_server("Gemini");
        let Err((code, said)) = stop(&project, true, None, None) else {
            panic!("a folder with no server stopped");
        };
        assert_eq!(code, code::NOT_RUNNING);
        assert!(said.contains("Gemini"), "{said}");
    }

    /// A stop never says nothing ran where its folder still has a session it didn't end: one
    /// its server didn't hold runs on, and is named (#132).
    #[test]
    #[cfg(unix)]
    fn a_stop_names_what_still_runs_in_its_folder() {
        let (_dir, project, _host) = left_without_a_server("Codex");
        let place = |looked: &Path, known| Place {
            looked: looked.to_path_buf(),
            kept: if known { Kept::Here } else { Kept::Unsaid },
            held: Vec::new(),
            runtime: String::new(),
            pid: None,
        };
        let kept = crate::hold::folder_of(&project);
        let ended = || crate::server::Ending::Ended(Vec::new());
        let said = finish(&project, ended(), &place(&kept, true)).unwrap();
        assert!(!said.contains("nothing running"), "{said}");
        assert!(said.contains("Codex"), "{said}");
        // Looked for where its server keeps them, and where that isn't known, never "nothing".
        let empty = tempfile::tempdir().unwrap();
        let said = finish(&project, ended(), &place(empty.path(), true)).unwrap();
        assert!(said.contains("with nothing running in it"), "{said}");
        let said = finish(&project, ended(), &place(empty.path(), false)).unwrap();
        assert!(!said.contains("nothing running"), "{said}");
        assert!(said.contains("couldn't be seen from here"), "{said}");
    }

    /// The folder a server names is looked in, and printed, only where it's an absolute path to a
    /// real private folder of this user's; and this cache's own is known by what it is, however
    /// it's spelled (the safety review on #285).
    #[test]
    #[cfg(unix)]
    fn only_a_private_folder_of_yours_is_looked_in_for_a_server() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().canonicalize().unwrap();
        let mode = |path: &Path, mode| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        let socket = dir.join("s.sock");
        let _listens = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let folder = |name: &str, bits| {
            let at = dir.join(name);
            std::fs::create_dir(&at).unwrap();
            mode(&at, bits);
            at
        };
        let kept = folder("kept", 0o700);
        let says = |at: &str| told(&socket, at);
        assert_eq!(says(kept.to_str().unwrap()), Some(kept.clone()));
        assert_eq!(says("kept"), None, "a relative path");
        let open = folder("open", 0o755);
        assert_eq!(says(open.to_str().unwrap()), None, "one others can enter");
        let link = dir.join("link");
        std::os::unix::fs::symlink(&kept, &link).unwrap();
        assert_eq!(says(link.to_str().unwrap()), None, "a link");
        let odd = folder("odd\u{1b}[2J", 0o700);
        assert_eq!(says(odd.to_str().unwrap()), None, "a control character");
        assert_eq!(says(dir.join("gone").to_str().unwrap()), None);
        // SAFETY: getuid has no failure and touches no memory.
        if unsafe { libc::getuid() } != 0 {
            // Root's own private folder, by its name on each system.
            for theirs in ["/root", "/var/root", "/private/var/root", "/"] {
                assert_eq!(says(theirs), None, "another's");
            }
        }
        assert_eq!(told(&dir.join("none.sock"), kept.to_str().unwrap()), None);

        let facts = |kept: Option<&Path>| cellix_agent::route::ServerFacts {
            pid: 1,
            version: "0".into(),
            started: 0,
            desktop: 0,
            terminal: 0,
            running: None,
            members: None,
            may_run_on: Vec::new(),
            kept: kept.map(|k| k.display().to_string()),
        };
        let of = |at: Option<&Path>| Kept::of(&socket, Some(&kept), Some(&facts(at)));
        assert_eq!(of(Some(&kept)), Kept::Here);
        assert_eq!(of(Some(&dir.join("odd\u{1b}[2J/../kept"))), Kept::Here);
        let other = folder("other", 0o700);
        assert_eq!(of(Some(&other)), Kept::Another(other.clone()));
        assert_eq!(of(Some(&open)), Kept::Refused);
        assert_eq!(of(None), Kept::Unsaid);
        assert_eq!(Kept::of(&socket, Some(&kept), None), Kept::Unheard);
    }

    /// A project a server's folder names is taken only where it's printable and that server's
    /// own socket is the project's: else no path is said, nor a command to copy (#285).
    #[test]
    #[cfg(unix)]
    fn a_server_cant_name_another_project_or_write_to_the_terminal() {
        let dir = tempfile::tempdir().unwrap();
        let project = "/home/dev/orchard";
        let socket = cellix_agent::socket_path(Path::new(project));
        let names = |text: &str| {
            std::fs::write(dir.path().join("project"), text).unwrap();
            project_told(&socket, dir.path())
        };
        assert_eq!(names(project), Some(PathBuf::from(project)));
        assert_eq!(names("/home/dev/another"), None);
        assert_eq!(names("orchard"), None);
        let odd = "/home/dev/\u{1b}]0;x\u{7}";
        std::fs::write(dir.path().join("project"), odd).unwrap();
        assert_eq!(
            project_told(&cellix_agent::socket_path(Path::new(odd)), dir.path()),
            None
        );
        let kept = Kept::Another(PathBuf::from("/secret/cellix/sessions/1"));
        let said = left_out(None, Some(7), &kept);
        assert!(
            said.contains("can't be named") && said.contains("process 7"),
            "{said}"
        );
        assert!(
            !said.contains("/secret") && !said.contains("server ls"),
            "{said}"
        );
        assert_eq!(
            crate::hold::shown("a\u{1b}[2Jb"),
            "one whose name can't be shown"
        );
        assert_eq!(crate::hold::shown("Codex 2"), "Codex 2");
        assert_eq!(plain("a\nb\u{1b}"), "a\u{fffd}b\u{fffd}");
    }

    /// Options end at `--`: after it every word is a folder, however it's spelled, and before it
    /// none that starts with a dash is. A value given twice is refused (codex-review on #285, 4).
    #[test]
    #[cfg(unix)]
    fn a_server_commands_options_end_at_two_dashes() {
        let allowed = ["--yes", "--json", "--expect="];
        let asks = |args: &[&'static str]| parse(args, &allowed);
        let asked = asks(&["--yes", "--", "--expect=notes"]).unwrap();
        assert_eq!(
            (asked.flags, asked.folder),
            (vec!["--yes"], Some("--expect=notes"))
        );
        let asked = asks(&["--expect=t", "--", "--expect=notes"]).unwrap();
        assert_eq!(
            (asked.flags, asked.folder),
            (vec!["--expect=t"], Some("--expect=notes"))
        );
        for wrong in [
            &["--expect=a", "--expect=a"][..],
            &["--expect=a", "--all"],
            &["--force"],
            &["-y"],
            &["a", "--", "b"],
            &["--all", "--", "b"],
        ] {
            assert!(asks(wrong).is_err(), "{wrong:?}");
        }
    }

    /// Where what runs isn't known, the list leaves it out and says so beside it, as Desktop up
    /// to 0.41.1 reads it: this is its reader. A null there made it refuse the whole answer.
    #[test]
    #[cfg(unix)]
    fn a_desktop_from_0_41_1_reads_a_server_whose_jobs_arent_known() {
        #[derive(serde::Deserialize)]
        struct Then {
            folder: String,
            #[serde(default)]
            running: Vec<String>,
            #[serde(default)]
            running_known: Option<bool>,
        }
        let server = Server {
            folder: "/home/dev/orchard".into(),
            runtime: "r".into(),
            version: None,
            pid: None,
            windows: None,
            running: None,
            running_known: false,
            may_run_on: Vec::new(),
            token: String::new(),
            memory_kb: None,
            cpu: None,
            uptime: None,
            kept: Kept::Unheard,
        };
        let line = serde_json::to_string(&[&server]).unwrap();
        assert!(!line.contains("\"running\""), "{line}");
        let then: Vec<Then> = serde_json::from_str(&line).unwrap();
        assert_eq!(then[0].folder, "/home/dev/orchard");
        assert_eq!(
            (then[0].running.len(), then[0].running_known),
            (0, Some(false))
        );
        let said = table(&[server]);
        assert!(said.contains("unknown") && !said.contains("none"), "{said}");
    }

    /// One Terminal ended and another still answering are two: the one that runs is named, by
    /// its process, never taken for the one that ended. And one there before the stop that the
    /// server was ending is given a moment to go (codex-review on #285, 5).
    #[test]
    #[cfg(unix)]
    fn a_stop_tells_two_of_one_name_apart() {
        let (_dir, project, host) = left_without_a_server("Terminal");
        let looked = crate::hold::folder_of(&project);
        let mut place = Place {
            looked: looked.clone(),
            kept: Kept::Here,
            held: Vec::new(),
            runtime: String::new(),
            pid: None,
        };
        let ended = || crate::server::Ending::Ended(vec!["Terminal".into()]);
        let said = finish(&project, ended(), &place).unwrap();
        let one = format!("Terminal (process {}) runs there", std::process::id());
        assert!(
            said.contains("ending Terminal") && said.contains(&one),
            "{said}"
        );

        let socket = looked.join("1-1.sock");
        place.held = vec![socket_of(&("Terminal".into(), socket.clone())).unwrap()];
        let goes = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            std::fs::remove_file(&socket).unwrap();
            drop(host);
        });
        let said = finish(&project, ended(), &place).unwrap();
        goes.join().unwrap();
        assert!(!said.contains("runs"), "{said}");
    }

    /// A stop that was heard and never answered isn't known to have stopped anything: it says
    /// so, and how to ask that very folder's server, never a list that may not hold it (#285).
    #[test]
    #[cfg(unix)]
    fn a_stop_never_answered_says_how_to_ask_that_folder() {
        let place = Place {
            looked: PathBuf::from("/nowhere"),
            kept: Kept::Here,
            held: Vec::new(),
            runtime: String::new(),
            pid: None,
        };
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().canonicalize().unwrap().join("it's here");
        std::fs::create_dir(&folder).unwrap();
        let unanswered = || finish(&folder, crate::server::Ending::Unanswered, &place).unwrap_err();
        let (code, said) = unanswered();
        assert_eq!(code, code::HUNG);
        assert!(said.contains("isn't known"), "{said}");
        assert!(
            said.contains("cellix server ls -- '") && said.contains(r"/it'\''s here'` asks it"),
            "{said}"
        );
        // Not once the folder has gone from there.
        std::fs::remove_dir(&folder).unwrap();
        let (_, said) = unanswered();
        assert!(
            said.contains("isn't known") && !said.contains("server ls"),
            "{said}"
        );
    }

    /// Two hosts of one name, neither taking a connection, as their queues are full: a stop that's
    /// done never waits on them to say so, and tells them apart by their sockets (codex-review on
    /// #285, second reading, 4).
    #[test]
    #[cfg(unix)]
    fn a_stop_tells_hosts_apart_that_take_no_connection() {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let mut held = Vec::new();
        let hosts: Vec<Host> = ["1-1.sock", "2-2.sock"]
            .map(|name| {
                let path = dir.path().join(name);
                held.push(full(&path));
                ("Terminal".to_string(), path)
            })
            .into();
        let (said, heard) = std::sync::mpsc::channel();
        std::thread::spawn(move || said.send(told_apart(hosts, &[])));
        let named = heard
            .recv_timeout(std::time::Duration::from_secs(20))
            .expect("it waits on a host that takes no connection");
        let names: Vec<&str> = named.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["Terminal (1-1.sock)", "Terminal (2-2.sock)"]);
    }

    /// A listener at `path` whose queue is full, with the connections that fill it.
    #[cfg(unix)]
    fn full(
        path: &Path,
    ) -> (
        std::os::unix::net::UnixListener,
        Vec<std::os::unix::net::UnixStream>,
    ) {
        use std::os::fd::AsRawFd as _;
        let listener = std::os::unix::net::UnixListener::bind(path).unwrap();
        // SAFETY: listen on a socket this owns, for a shorter queue.
        assert_eq!(unsafe { libc::listen(listener.as_raw_fd(), 1) }, 0);
        let wait = std::time::Duration::from_millis(100);
        let queued: Vec<_> = std::iter::from_fn(|| crate::hold::reach_host(path, wait).ok())
            .take(64)
            .collect();
        assert!(queued.len() < 64, "its queue never filled");
        (listener, queued)
    }

    /// Only a socket that's gone, or refuses with no process holding it, is no server's: a queue
    /// that's full didn't answer, and what can't be told is said to be that. Looked up as a command
    /// looks it up: one that fails is no answer, and a process it names counts, though nothing else
    /// can be told of that one (codex-review on #285).
    #[test]
    #[cfg(unix)]
    fn only_a_socket_nothing_holds_is_no_servers() {
        use std::io::ErrorKind;
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let (left, busy) = (dir.path().join("left.sock"), dir.path().join("busy.sock"));
        drop(std::os::unix::net::UnixListener::bind(&left).unwrap());
        let _held = full(&busy);
        let look = Path::new(ending::LOOK);
        let none = dir.path().join("no such look");
        let refused = || Err(std::io::Error::from(ErrorKind::ConnectionRefused));
        let unknown = |quiet: Quiet| assert!(matches!(quiet, Quiet::Unknown(_)), "{quiet:?}");

        assert_eq!(listens(refused(), &left, look), Quiet::None);
        assert_eq!(listens(refused(), &busy, look), Quiet::Listens);
        unknown(listens(refused(), &left, &none));
        unknown(listens(refused(), &busy, &none));
        #[cfg(target_os = "macos")]
        {
            // By another spelling of the path it was bound by.
            let spelled = busy.canonicalize().unwrap();
            assert_ne!(spelled, busy);
            assert_eq!(listens(refused(), &spelled, look), Quiet::Listens);
        }

        // A look that names a process nothing can be told of: it holds the socket all the same.
        const GONE: u32 = 99_999_999;
        use ending::Processes as _;
        assert!(ending::System.ident(GONE).is_none());
        #[cfg(target_os = "macos")]
        let said = [
            (format!("echo p{GONE}; echo n{}", left.display()), true),
            // The same, by a look that failed after it: a part isn't the whole.
            (
                format!("echo p{GONE}; echo n{}; exit 2", left.display()),
                false,
            ),
            ("exit 1".to_string(), false),
            ("echo broken >&2; exit 2".to_string(), false),
        ];
        #[cfg(target_os = "linux")]
        let said = [(
            format!(
                "Num RefCount Protocol Flags Type St Inode Path\n\
                 0: 2 0 00010000 0001 01 {GONE} {}\n",
                left.display()
            ),
            true,
        )];
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        for (said, holds) in said {
            use std::os::unix::fs::PermissionsExt as _;
            let look = dir.path().join("look");
            let said = if cfg!(target_os = "macos") {
                format!("#!/bin/sh\n{said}\n")
            } else {
                said
            };
            std::fs::write(&look, said).unwrap();
            std::fs::set_permissions(&look, std::fs::Permissions::from_mode(0o700)).unwrap();
            let quiet = listens(refused(), &left, &look);
            if holds {
                assert_eq!(quiet, Quiet::Listens);
            } else {
                unknown(quiet);
            }
        }

        let of = |kind: ErrorKind| listens(Err(std::io::Error::from(kind)), &left, look);
        assert_eq!(listens(Ok(None), &left, &none), Quiet::Listens);
        assert_eq!(of(ErrorKind::TimedOut), Quiet::Listens);
        assert_eq!(of(ErrorKind::NotFound), Quiet::None);
        unknown(of(ErrorKind::PermissionDenied));
        unknown(of(ErrorKind::Other));
    }
}
