//! `cellix server`: the workspace servers on this machine, and restarting or stopping them, as
//! after an update the server of a workspace still runs the old program (#116).
use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub const HELP: &str = "\
Usage: cellix server ls [--json]
  cellix server restart [FOLDER | --all] [--start] [--anyway] [--force [--expect=ID]]
                        [--runtime=RUNTIME] [--json]
  cellix server stop [FOLDER | --all] [--yes] [--expect=TOKEN] [--json]

  ls        Each workspace server on this machine: its folder, Cellix version, process,
            windows, agents and jobs running, memory, CPU and how long it has run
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
            run; --yes doesn't ask. It ends only what it listed, or with --expect what
            `ls --json` listed under that token: one where that changed before it ended,
            or that can't say what it would end, is left running

  FOLDER is the current folder when it isn't given. After --, a word is always a folder,
  as one named --all is. With --json, restart and stop say what came of each folder as a
  line of JSON: its folder, exit code and words.

Exit codes: 0 done, 1 failed, 2 usage, 3 no server runs there,
            4 not stopped: agents or jobs run and it wasn't confirmed,
            5 not restarted or stopped: its server doesn't answer, and ending it
              wasn't confirmed, or it didn't say it went; a restart names it on
              standard output, as JSON: hung's pid, started, socket and id,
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
    /// What runs in its side pane, by name: agents and jobs.
    pub running: Vec<String>,
    /// Whether `running` is all stopping it ends, as the server itself said: if not, only
    /// the jobs under a host could be seen (Codex on #107, 12).
    pub running_known: bool,
    /// Names what stopping it would end: the server, each of its windows and each of what
    /// runs. A stop given it ends nothing that wasn't listed (`stop --expect`). Empty where
    /// the server didn't say, which can't be stopped by what it was listed as.
    pub token: String,
    /// Resident memory, in kilobytes, and CPU now, in percent of a core.
    pub memory_kb: Option<u64>,
    pub cpu: Option<f32>,
    /// Seconds since it started.
    pub uptime: Option<u64>,
}

/// How long `cellix server` gives each server to answer a look.
#[cfg(unix)]
const PROBE: std::time::Duration = std::time::Duration::from_secs(2);

/// The servers that answer on this machine.
#[cfg(unix)]
pub fn servers() -> Vec<Server> {
    // A server on a busy machine can take a moment to answer: a one-off list waits for it.
    let found = crate::hold::sessions_answering(PROBE).unwrap_or_default();
    found
        .into_iter()
        .map(|(folder, runtime)| {
            let folder = PathBuf::from(folder);
            let facts = cellix_agent::route::server_facts(&folder);
            // The server's own count, when it gives one; else the jobs whose hosts answer,
            // which leave out what runs in its pane alone.
            let said = facts.as_ref().and_then(|f| f.running.clone());
            let running_known = said.is_some();
            let running = said.unwrap_or_else(|| running_in(&folder));
            let pid = facts.as_ref().map(|f| f.pid);
            let (memory_kb, cpu) = pid.and_then(usage).unzip();
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let windows = facts.as_ref().map(|f| f.desktop + f.terminal);
            let members = facts.as_ref().and_then(|f| f.members.as_deref());
            let token = match members {
                Some(members) if running_known => cellix_agent::route::stop_token(
                    &runtime,
                    pid,
                    windows,
                    Some(&running),
                    Some(members),
                ),
                _ => String::new(),
            };
            Server {
                token,
                runtime,
                version: facts.as_ref().map(|f| f.version.clone()),
                pid,
                windows,
                running_known,
                uptime: facts.as_ref().map(|f| now.saturating_sub(f.started)),
                running,
                memory_kb,
                cpu,
                folder,
            }
        })
        .collect()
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
        ["ls"] => {
            print!("{}", ls_text());
            ExitCode::from(code::DONE)
        }
        ["ls", "--json"] => {
            let servers = servers();
            show(&servers, true);
            // Said beside the list, never as `cellix server: `, which Desktop reads for the
            // reason a command failed (desktop/src/servers.rs, `reason`).
            for line in unseen(&servers) {
                eprintln!("cellix server ls: not listed: {line}");
            }
            ExitCode::from(code::DONE)
        }
        ["restart", rest @ ..] => {
            match targets(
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
                Ok((folders, flags)) => {
                    let force = flags.contains(&"--force");
                    let anyway = flags.contains(&"--anyway");
                    let start = flags.contains(&"--start");
                    let expect = flags.iter().find_map(|f| f.strip_prefix("--expect="));
                    let runtime = flags.iter().find_map(|f| f.strip_prefix("--runtime="));
                    each(&folders, flags.contains(&"--json"), |folder| {
                        restart(folder, (force, anyway), expect, runtime, start)
                    })
                }
                Err(code) => ExitCode::from(code),
            }
        }
        ["stop", rest @ ..] => {
            let expect = (rest.iter()).find_map(|arg| arg.strip_prefix("--expect="));
            let rest: Vec<&str> = (rest.iter())
                .filter(|arg| !arg.starts_with("--expect="))
                .copied()
                .collect();
            match targets(&rest, &["--yes", "--json"]) {
                Ok((folders, _)) if expect.is_some() && folders.len() != 1 => {
                    eprint!("{HELP}");
                    ExitCode::from(code::USAGE)
                }
                Ok((folders, flags)) => {
                    let yes = flags.contains(&"--yes");
                    each(&folders, flags.contains(&"--json"), |folder| {
                        stop(folder, yes, expect)
                    })
                }
                Err(code) => ExitCode::from(code),
            }
        }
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
fn ls_text() -> String {
    let servers = servers();
    let unseen = unseen(&servers);
    let mut text = match (servers.is_empty(), unseen.is_empty()) {
        (true, false) => {
            "No workspace server answered on this machine. Found without one:\n".into()
        }
        (false, false) => table(&servers) + "\nFound without a server listed above:\n",
        _ => table(&servers),
    };
    for line in unseen {
        text += &format!("  {line}\n");
    }
    text
}

/// What `server ls` found beside the servers that answered: each sessions folder with no
/// listed server where something runs, didn't answer, or couldn't be read, and a server's
/// socket that didn't answer. Looked at only: nothing there is changed.
#[cfg(unix)]
fn unseen(servers: &[Server]) -> Vec<String> {
    let refused = cellix_agent::sockets_refused();
    let folders = match crate::hold::sessions_folders() {
        Ok(folders) => folders,
        Err(e) => {
            return vec![format!(
                "{} couldn't be read ({e}), so what runs there can't be told",
                crate::hold::sessions_base().display()
            )];
        }
    };
    let mut said: Vec<String> = (refused.iter())
        .map(|why| format!("any server can't be asked: {why}"))
        .collect();
    for (folder, project) in folders {
        if (project.as_ref()).is_some_and(|p| servers.iter().any(|s| s.folder == *p)) {
            continue;
        }
        let mut parts = Vec::new();
        let socket = (project.as_deref())
            .filter(|_| refused.is_none())
            .map(cellix_agent::socket_path);
        if socket.is_some_and(|socket| std::fs::symlink_metadata(socket).is_ok()) {
            parts.push(format!(
                "its server's socket is there but didn't answer within {} s",
                PROBE.as_secs()
            ));
        }
        let place = project.as_deref().unwrap_or(&folder);
        if let Some(else_) = elsewhere(&crate::hold::look_running(&folder), &[]) {
            parts.push(else_);
        }
        if !parts.is_empty() {
            said.push(format!("{}: {}", place.display(), parts.join("; ")));
        }
    }
    said
}

/// What a folder's look found besides `said`, which was named already: what runs there, left
/// running; what didn't answer, left as it is; and whether it couldn't all be seen. None where
/// it was seen whole, with nothing else.
#[cfg(unix)]
fn elsewhere(look: &crate::hold::Look, said: &[String]) -> Option<String> {
    let mut named = said.to_vec();
    let others: Vec<String> = (look.running.iter())
        .filter_map(|(name, _)| match named.iter().position(|n| n == name) {
            Some(at) => {
                named.remove(at);
                None
            }
            None => Some(name.clone()),
        })
        .collect();
    let mut parts = Vec::new();
    match others.as_slice() {
        [] => {}
        [one] => parts.push(format!("{one} runs there, left running")),
        more => parts.push(format!("{} run there, left running", and_list(more))),
    }
    match look.silent.len() {
        0 => {}
        1 => parts
            .push("1 more didn't answer (busy, or left by one that ended), left as it is".into()),
        n => parts.push(format!(
            "{n} more didn't answer (busy, or left by one that ended), left as they are"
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
        return "No workspace server runs on this machine.\n".to_string();
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let unknown = || "?".to_string();
    let rows: Vec<[String; 7]> = servers
        .iter()
        .map(|s| {
            let folder = match home.as_deref().and_then(|h| s.folder.strip_prefix(h).ok()) {
                Some(rest) => format!("~/{}", rest.display()),
                None => s.folder.display().to_string(),
            };
            [
                folder,
                s.version.clone().unwrap_or_else(unknown),
                s.pid.map_or_else(unknown, |p| p.to_string()),
                s.windows.map_or_else(unknown, |w| w.to_string()),
                if s.running.is_empty() {
                    "none".into()
                } else {
                    s.running.join(", ")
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

/// The folders asked for, as each server knows its folder, and the flags among `allowed`.
#[cfg(unix)]
fn targets<'a>(args: &[&'a str], allowed: &[&str]) -> Result<(Vec<PathBuf>, Vec<&'a str>), u8> {
    // After `--` every word is a folder, as one named `--all` is when Desktop names a far
    // bookmark's folder as it's spelled (Codex's restart review, 1).
    let (options, folders) = match args.iter().position(|a| *a == "--") {
        Some(at) => (&args[..at], &args[at + 1..]),
        None => (args, &[][..]),
    };
    let (flags, mut words): (Vec<&str>, Vec<&str>) =
        options.iter().partition(|a| a.starts_with("--"));
    words.extend(folders);
    let all = flags.contains(&"--all");
    // A flag allowed as `--name=` takes a value after its `=`.
    let known = |f: &str| {
        allowed
            .iter()
            .any(|a| *a == f || a.ends_with('=') && f.starts_with(a))
    };
    if flags.iter().any(|f| *f != "--all" && !known(f))
        || words.len() > 1
        || (all && !words.is_empty())
    {
        eprint!("{HELP}");
        return Err(code::USAGE);
    }
    if all {
        return Ok((servers().into_iter().map(|s| s.folder).collect(), flags));
    }
    let named = words.first().map_or_else(
        || std::env::current_dir().unwrap_or_default(),
        PathBuf::from,
    );
    match dunce::canonicalize(&named) {
        Ok(folder) => Ok((vec![folder], flags)),
        Err(e) => {
            eprintln!("cellix server: {}: {e}", named.display());
            Err(code::USAGE)
        }
    }
}

/// Runs `act` on each folder, saying what came of it, as a line of JSON with `json`, which a
/// caller such as Desktop reads to say why (Codex's recheck of #107, 14); the exit code is the
/// first that isn't done, or done.
#[cfg(unix)]
fn each(
    folders: &[PathBuf],
    json: bool,
    mut act: impl FnMut(&Path) -> Result<String, (u8, String)>,
) -> ExitCode {
    if folders.is_empty() && !json {
        // As `server ls` says it: what runs with no server is named, never "nothing" (#132).
        print!("{}", ls_text());
        return ExitCode::from(code::DONE);
    }
    let mut first = code::DONE;
    for folder in folders {
        let (code, said) = match act(folder) {
            Ok(said) => (code::DONE, said),
            Err(failed) => failed,
        };
        if json {
            let line = serde_json::json!({"folder": folder, "code": code, "said": said});
            println!("{line}");
        } else if code == code::DONE {
            println!("{said}");
        } else {
            eprintln!("cellix server: {said}");
        }
        if first == code::DONE {
            first = code;
        }
    }
    ExitCode::from(first)
}

#[cfg(unix)]
fn running_here(folder: &Path) -> Result<(), (u8, String)> {
    match cellix_agent::route::running_runtime_within(folder, PROBE) {
        Some(_) => Ok(()),
        None => Err(not_running(folder)),
    }
}

#[cfg(unix)]
fn not_running(folder: &Path) -> (u8, String) {
    let look = crate::hold::look_running(&crate::hold::folder_of(folder));
    let more = elsewhere(&look, &[]).map_or_else(String::new, |more| format!("; {more}"));
    // One may run and not be asked: never said to be none (0.40.1).
    if let Some(why) = cellix_agent::sockets_refused() {
        let folder = folder.display();
        return (
            code::FAILED,
            format!("the server for {folder} can't be asked: {why}{more}"),
        );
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
    crate::hold::look_running(&crate::hold::folder_of(folder))
        .running
        .into_iter()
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
    use std::io::IsTerminal;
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
        || std::io::stdin().is_terminal() && {
            eprint!(
                "The server for {} (process {pid}) doesn't answer. Ending it loses the edits \
                 it hadn't saved, and ends any agent's conversation over ACP or terminal no \
                 host holds{keeps}. End it and start it again? [y/N] ",
                folder.display()
            );
            let mut answer = String::new();
            std::io::stdin().read_line(&mut answer).is_ok()
                && matches!(answer.trim(), "y" | "Y" | "yes")
        };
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
    let step_down = || crate::server::step_down_ending_of(folder, pid);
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
    use std::io::IsTerminal;
    let names = and_list(ending);
    let confirmed = std::io::stdin().is_terminal() && {
        eprint!(
            "{names} can't move to the new server, so restarting {} ends {}. Restart anyway? \
             [y/N] ",
            folder.display(),
            if ending.len() == 1 { "it" } else { "them" }
        );
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer).is_ok()
            && matches!(answer.trim(), "y" | "Y" | "yes")
    };
    if confirmed {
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
        folder.display()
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
/// the old one goes, even with nothing running for it to keep it (#109).
#[cfg(unix)]
fn restart(
    folder: &Path,
    (force, anyway): (bool, bool),
    expect: Option<&str>,
    runtime: Option<&str>,
    start: bool,
) -> Result<String, (u8, String)> {
    let running = cellix_agent::route::running_runtime_within(folder, PROBE);
    let answering = running.is_some();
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
            Some(target) if anyway => crate::server::step_down_ending_of(folder, target.pid),
            Some(target) => crate::server::step_down_of(folder, target.pid),
            None => crate::server::Ending::NotTaken,
        };
        if let (crate::server::Ending::Staying(ending), Some(target)) = (&asked, &before) {
            ending_confirmed(folder, ending)?;
            asked = crate::server::step_down_ending_of(folder, target.pid);
        }
        if asked == crate::server::Ending::Elsewhere {
            return Err((
                code::FAILED,
                format!(
                    "the server for {} was left alone: another process listens on its socket now",
                    folder.display()
                ),
            ));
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
fn sorted(left: Vec<(String, std::path::PathBuf)>) -> (Vec<String>, Vec<String>) {
    let (earlier, running): (Vec<_>, Vec<_>) = (left.into_iter()).partition(|(name, socket)| {
        name != crate::hold::UNREAD && crate::hold::said_earlier(socket)
    });
    let earlier = earlier.into_iter().map(|(name, _)| name).collect();
    let running = running.into_iter().map(|(name, _)| name).collect();
    (running, earlier)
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
    match (server.running.is_empty(), closes) {
        (true, None) => None,
        (true, Some(closes)) => Some(closes),
        (false, None) => Some(format!(
            "ends what runs in it: {}",
            server.running.join(", ")
        )),
        (false, Some(closes)) => Some(format!(
            "ends what runs in it: {}, and {closes}",
            server.running.join(", ")
        )),
    }
}

/// Ends the server and what runs in it, once confirmed where agents or jobs run: only what
/// was listed, which the server itself checks as it ends, and only once it says it went.
#[cfg(unix)]
fn stop(folder: &Path, yes: bool, expect: Option<&str>) -> Result<String, (u8, String)> {
    use std::io::IsTerminal;
    running_here(folder)?;
    // What an earlier Cellix left runs on, whatever is stopped, and is said to after
    // (972979ce review, 1).
    let look = crate::hold::look_running(&crate::hold::folder_of(folder));
    let (_, earlier) = sorted(look.running);
    // As it is now, the moment before it's stopped: what it would end, by the server's count,
    // and the token that names it, which the question and the stop both stand for (Codex's
    // recheck of #107, 11).
    let now = servers().into_iter().find(|server| server.folder == folder);
    let Some(now) = now.filter(|server| !server.token.is_empty()) else {
        // It couldn't say what it would end: one no window has opened yet, or one in a
        // window's own process. The person's word stops it and whatever runs there; never a
        // dead end (claude-1 on batch 13's Linux check).
        return stop_uncounted(folder, yes, expect, &earlier);
    };
    if expect.is_some_and(|expect| expect != now.token) {
        return Err((
            code::CHANGED,
            format!(
                "{} changed since it was listed; not stopped. List it again",
                folder.display()
            ),
        ));
    }
    let mut agreed = yes;
    if let Some(ends) = stop_ends(&now).filter(|_| !yes) {
        let asked = std::io::stdin().is_terminal() && {
            eprint!("Stopping {} {ends}. Stop it? [y/N] ", folder.display());
            let mut answer = String::new();
            std::io::stdin().read_line(&mut answer).is_ok()
                && matches!(answer.trim(), "y" | "Y" | "yes")
        };
        if !asked {
            return Err((
                code::NOT_CONFIRMED,
                format!(
                    "{} not stopped: stopping it {ends}. Add --yes to stop it all the same",
                    folder.display()
                ),
            ));
        }
        agreed = true;
    }
    let ending = if agreed {
        crate::server::stop_agreed(folder, &now.token)
    } else {
        crate::server::stop(folder, Some(&now.token))
    };
    finish(folder, ending, &earlier)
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
    earlier: &[String],
) -> Result<String, (u8, String)> {
    use std::io::IsTerminal;
    if expect.is_some() {
        return Err((
            code::CHANGED,
            format!(
                "{} not stopped: its server can't say now what stopping it would end, so what \
                 was listed can't be checked. Add --yes to stop it and whatever runs in it",
                folder.display()
            ),
        ));
    }
    if !yes {
        let asked = std::io::stdin().is_terminal() && {
            eprint!(
                "{}'s server couldn't say what stopping it would end. Stop it and whatever \
                 runs in it? [y/N] ",
                folder.display()
            );
            let mut answer = String::new();
            std::io::stdin().read_line(&mut answer).is_ok()
                && matches!(answer.trim(), "y" | "Y" | "yes")
        };
        if !asked {
            return Err((
                code::NOT_CONFIRMED,
                format!(
                    "{} not stopped: its server couldn't say what stopping it would end. Add \
                     --yes to stop it and whatever runs in it",
                    folder.display()
                ),
            ));
        }
    }
    let key = crate::server::mint_whatever(folder).map_err(|e| {
        (
            code::FAILED,
            format!(
                "{} not stopped: the stop's key couldn't be left in its cache folder ({e})",
                folder.display()
            ),
        )
    })?;
    let expect = format!("{}{key}", cellix_wire::STOP_WHATEVER);
    finish(folder, crate::server::stop_agreed(folder, &expect), earlier)
}

/// What `server stop` says of how `ending` came out.
#[cfg(unix)]
fn finish(
    folder: &Path,
    ending: crate::server::Ending,
    earlier: &[String],
) -> Result<String, (u8, String)> {
    // What's in its folder once it's stopped, besides what it ended and what's said to run
    // on: one its server didn't hold runs on, and is named, never "nothing" (#132).
    let left = |ended: &[String]| {
        let look = crate::hold::look_running(&crate::hold::folder_of(folder));
        let said: Vec<String> = ended.iter().chain(earlier).cloned().collect();
        elsewhere(&look, &said)
    };
    match ending {
        crate::server::Ending::Gone => Ok(format!(
            "Stopped {}{}{}",
            folder.display(),
            runs_on(earlier),
            left(&[]).map_or_else(String::new, |left| format!("; {left}"))
        )),
        crate::server::Ending::Ended(ended) => {
            let left = left(&ended);
            Ok(format!(
                "Stopped {}{}{}{}",
                folder.display(),
                match (ended.as_slice(), &left) {
                    ([], None) => ", with nothing running in it".to_string(),
                    ([], Some(_)) => ", ending nothing its server held".to_string(),
                    (ended, _) => format!(", ending {}", and_list(ended)),
                },
                runs_on(earlier),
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
                "the server for {} took the stop but didn't say it went: it may still be \
                 running. `cellix server ls` says",
                folder.display()
            ),
        )),
        // A stop names no process and keeps no session, so neither comes of it; said as what
        // they are should one.
        crate::server::Ending::Elsewhere => Err((
            code::FAILED,
            format!(
                "the server for {} was left alone: another process listens on its socket now",
                folder.display()
            ),
        )),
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
            running: running.iter().map(|r| r.to_string()).collect(),
            running_known: true,
            token: "t".into(),
            memory_kb: None,
            cpu: None,
            uptime: None,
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
        let said = ls_text();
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
        let Err((code, said)) = stop(&project, true, None) else {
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
        let said = finish(&project, crate::server::Ending::Ended(Vec::new()), &[]).unwrap();
        assert!(!said.contains("nothing running"), "{said}");
        assert!(said.contains("Codex"), "{said}");
    }
}
