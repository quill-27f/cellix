//! Agents working at once share the machine: a worktree keeps their files apart, not their
//! ports, caches or databases. Two dev servers on one port, or two test runs on one SQLite
//! file, fail in ways that look like bugs in the code. While two or more run here, a look
//! every few seconds, off the main thread, at what each one's processes listen on, the ports
//! their commands name, and the files they have open to write, finds where two meet, and the
//! app says so plainly, naming both and the port or file, before it shows as a strange
//! failure.
//!
//! On macOS `lsof` says what a process has open; on Linux `/proc` does. `ps` gives the tree.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// An agent, or anything else in a tab of the pane: what it's called and the process its
/// program runs as, the root of its tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub name: String,
    pub pid: u32,
}

/// Where two meet.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Clash {
    /// Both listen on one port, as two servers can on different addresses: each, with the
    /// command that listens.
    Port {
        port: u16,
        first: (String, String),
        second: (String, String),
    },
    /// One's command names a port the other's process listens on: it will fail to start, or
    /// talk to the other's server. The one that holds it, then the one that wants it.
    Wants {
        port: u16,
        holder: (String, String),
        wants: (String, String),
    },
    /// Both have one file open to write: a database, a cache, a lock.
    File {
        path: PathBuf,
        first: (String, String),
        second: (String, String),
    },
}

impl Clash {
    /// What tells it from others, the same while it lasts, for the inbox.
    pub fn key(&self) -> String {
        match self {
            Clash::Port { port, .. } | Clash::Wants { port, .. } => format!("clash:port:{port}"),
            Clash::File { path, .. } => format!("clash:file:{}", path.display()),
        }
    }

    /// Whether `other` is this clash still: the same port or file, met the same way by the same
    /// two. Where both do the same, whichever is named first; who holds a port and who wants it
    /// is an order, and swapped it's another clash, with another to go to.
    pub fn same(&self, other: &Self) -> bool {
        let (mine, theirs) = (self.agents(), other.agents());
        let ordered = matches!(self, Clash::Wants { .. });
        self.key() == other.key()
            && std::mem::discriminant(self) == std::mem::discriminant(other)
            && (mine == theirs || (!ordered && mine == (theirs.1, theirs.0)))
    }

    /// The two agents, the one to go to first: the newcomer that wants the port, or the
    /// second to open the file.
    pub fn agents(&self) -> (&str, &str) {
        match self {
            Clash::Port { first, second, .. } | Clash::File { first, second, .. } => {
                (&second.0, &first.0)
            }
            Clash::Wants { holder, wants, .. } => (&wants.0, &holder.0),
        }
    }

    /// What happened, as a notification says it, both agents named.
    pub fn title(&self) -> String {
        match self {
            Clash::Port {
                port,
                first,
                second,
            } => format!("{} and {} both listen on port {port}", first.0, second.0),
            Clash::Wants {
                port,
                holder,
                wants,
            } => format!("{} and {} both want port {port}", wants.0, holder.0),
            Clash::File {
                path,
                first,
                second,
            } => format!(
                "{} and {} both write {}",
                first.0,
                second.0,
                file_name(path)
            ),
        }
    }

    /// What to know of it, under the title: the commands, and what goes wrong.
    pub fn detail(&self) -> String {
        match self {
            Clash::Port { first, second, .. } => format!(
                "{}'s {} and {}'s {} answer the same requests: give one another port",
                first.0,
                short(&first.1),
                second.0,
                short(&second.1)
            ),
            Clash::Wants { holder, wants, .. } => format!(
                "{}'s {} will fail to start or reach {}'s {}: give it another port",
                wants.0,
                short(&wants.1),
                holder.0,
                short(&holder.1)
            ),
            Clash::File { path, .. } => format!(
                "{}: each needs its own, or one undoes the other's writes",
                shown_path(path)
            ),
        }
    }

    /// The line an agent's own row says of it, naming the other.
    pub fn line_for(&self, agent: &str) -> String {
        let (one, other) = self.agents();
        let other = if agent == one { other } else { one };
        match self {
            Clash::Port { port, .. } => format!("Listens on port {port}, as {other} does"),
            Clash::Wants { port, holder, .. } if holder.0 == agent => {
                format!("Holds port {port}, which {other} wants")
            }
            Clash::Wants { port, .. } => format!("Wants port {port}, which {other} holds"),
            Clash::File { path, .. } => format!("Writes {}, as {other} does", file_name(path)),
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// A path as a person reads it, the home folder as `~`.
fn shown_path(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match home
        .as_deref()
        .and_then(|home| path.strip_prefix(home).ok())
    {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// A command as a person reads it: its program's own name and the words after, cut short.
/// The words up to its first flag, as "npm run dev" or "node server.js", and no more than
/// three: what follows `-c`, an interpreter's code, said nothing a person could use.
pub(crate) fn short(command: &str) -> String {
    let mut words = command.split_whitespace();
    let program = words.next().unwrap_or_default();
    let program = Path::new(program)
        .file_name()
        .map_or(program.to_string(), |n| n.to_string_lossy().into_owned());
    let rest = words.take_while(|w| !w.starts_with('-')).take(2);
    let mut said = std::iter::once(program)
        .chain(rest.map(str::to_string))
        .collect::<Vec<_>>()
        .join(" ");
    if said.chars().count() > 40 {
        said = said.chars().take(39).collect::<String>() + "…";
    }
    said
}

/// What one process has open that can meet another's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Open {
    /// A port it listens on.
    Listen(u16),
    /// A file it has open to write.
    Write(PathBuf),
}

/// Every process: its parent and its command line.
pub type Processes = HashMap<u32, (u32, String)>;

/// Looks now: each tab's tree, what it listens on and writes, and the ports its commands
/// name; and where two tabs meet.
pub fn look(tabs: &[Tab]) -> Vec<Clash> {
    if tabs.len() < 2 {
        return Vec::new();
    }
    let processes = processes();
    let trees: Vec<Vec<u32>> = tabs.iter().map(|t| tree(&processes, t.pid)).collect();
    let all: Vec<u32> = trees.iter().flatten().copied().collect();
    let open = open_by(&all);
    clashes(tabs, &trees, &processes, &open)
}

/// Where two tabs meet, from what each one's tree has open and its commands say.
pub fn clashes(
    tabs: &[Tab],
    trees: &[Vec<u32>],
    processes: &Processes,
    open: &HashMap<u32, Vec<Open>>,
) -> Vec<Clash> {
    let command = |pid: u32| {
        processes
            .get(&pid)
            .map(|(_, c)| c.clone())
            .unwrap_or_default()
    };
    // Who listens on each port and who writes each file, by tab and process. The agent's own
    // program isn't asked of files: two of one agent share their logs and settings by design.
    let mut ports: BTreeMap<u16, Vec<(usize, u32)>> = BTreeMap::new();
    let mut files: BTreeMap<PathBuf, Vec<(usize, u32)>> = BTreeMap::new();
    for (index, tree) in trees.iter().enumerate() {
        for pid in tree {
            for item in open.get(pid).into_iter().flatten() {
                match item {
                    Open::Listen(port) => ports.entry(*port).or_default().push((index, *pid)),
                    Open::Write(path) if *pid != tabs[index].pid && !ordinary(path) => {
                        files.entry(path.clone()).or_default().push((index, *pid))
                    }
                    Open::Write(_) => {}
                }
            }
        }
    }
    let named = |(index, pid): (usize, u32)| (tabs[index].name.clone(), command(pid));
    let mut found = Vec::new();
    let mut taken: HashSet<u16> = HashSet::new();
    for (port, holders) in &ports {
        let Some(&first) = holders.first() else {
            continue;
        };
        if let Some(&second) = holders.iter().find(|h| h.0 != first.0) {
            taken.insert(*port);
            found.push(Clash::Port {
                port: *port,
                first: named(first),
                second: named(second),
            });
        }
    }
    // A port a command names, held by another tab's process.
    for (index, tree) in trees.iter().enumerate() {
        for pid in tree {
            for port in named_ports(&command(*pid)) {
                if taken.contains(&port) {
                    continue;
                }
                let holder = ports
                    .get(&port)
                    .and_then(|holders| holders.iter().find(|h| h.0 != index));
                if let Some(&holder) = holder {
                    taken.insert(port);
                    found.push(Clash::Wants {
                        port,
                        holder: named(holder),
                        wants: named((index, *pid)),
                    });
                }
            }
        }
    }
    for (path, writers) in files {
        let Some(&first) = writers.first() else {
            continue;
        };
        if let Some(&second) = writers.iter().find(|w| w.0 != first.0) {
            found.push(Clash::File {
                path,
                first: named(first),
                second: named(second),
            });
        }
    }
    found
}

/// Files that are open to write in every program and meet by design: terminals, the null
/// device, and the agents' own settings and logs under the home folder.
fn ordinary(path: &Path) -> bool {
    let text = path.to_string_lossy();
    if text.starts_with("/dev/") || text.starts_with("/proc/") || text.starts_with("/sys/") {
        return true;
    }
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return false;
    };
    let own = [
        ".claude",
        ".claude.json",
        ".codex",
        ".gemini",
        ".cursor",
        ".kiro",
        ".copilot",
    ];
    path.strip_prefix(&home)
        .ok()
        .and_then(|rest| rest.components().next())
        .is_some_and(|first| own.iter().any(|o| first.as_os_str() == *o))
}

/// The ports a command line names for itself: `--port 3000`, `--port=3000`, `-p 3000`,
/// `PORT=3000`, `localhost:3000`, `0.0.0.0:8000`, `http.server 8000`. A `-p` takes only a
/// number, so `cargo test -p cellix` names none.
pub fn named_ports(command: &str) -> Vec<u16> {
    let words: Vec<&str> = command.split_whitespace().collect();
    let number = |text: &str| -> Option<u16> {
        let text = text.trim_matches(|c: char| c == '"' || c == '\'' || c == '/' || c == ',');
        text.parse::<u16>().ok().filter(|p| *p >= 1)
    };
    let mut found = Vec::new();
    for (at, word) in words.iter().enumerate() {
        let next = words.get(at + 1).copied().unwrap_or_default();
        let lower = word.to_ascii_lowercase();
        let port = if matches!(lower.as_str(), "--port" | "-p" | "--listen" | "--http-port") {
            number(next)
        } else if let Some((name, value)) = word.split_once('=') {
            let name = name.trim_start_matches('-').to_ascii_lowercase();
            (name == "port" || name.ends_with("_port") || name == "listen")
                .then(|| number(value))
                .flatten()
        } else if word.ends_with("http.server") {
            number(next)
        } else {
            host_port(word)
        };
        if let Some(port) = port
            && !found.contains(&port)
        {
            found.push(port);
        }
    }
    found
}

/// The port of a word that's a local address with one: `localhost:3000`,
/// `http://127.0.0.1:8000/x`, `0.0.0.0:5000`, `:3000`.
fn host_port(word: &str) -> Option<u16> {
    let rest = word
        .strip_prefix("http://")
        .or_else(|| word.strip_prefix("https://"))
        .unwrap_or(word);
    let (host, after) = rest.rsplit_once(':')?;
    let host = host.trim_matches(|c| c == '[' || c == ']');
    let local = ["", "localhost", "127.0.0.1", "0.0.0.0", "::", "::1", "*"];
    if !local.contains(&host) {
        return None;
    }
    let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<u16>().ok().filter(|p| *p >= 1)
}

/// Every process on the machine, from `ps`.
pub fn processes() -> Processes {
    let listing = std::process::Command::new("ps")
        .args(["-A", "-o", "pid=,ppid=,args="])
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default();
    listing
        .lines()
        .filter_map(|line| {
            let line = line.trim_start();
            let (pid, rest) = line.split_once(char::is_whitespace)?;
            let rest = rest.trim_start();
            let (parent, args) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            Some((
                pid.parse().ok()?,
                (parent.parse().ok()?, args.trim().to_string()),
            ))
        })
        .collect()
}

/// A process and everything it started, and they started, as far down as it goes.
pub fn tree(processes: &Processes, root: u32) -> Vec<u32> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for (pid, (parent, _)) in processes {
        children.entry(*parent).or_default().push(*pid);
    }
    let mut found = vec![root];
    let mut at = 0;
    while let Some(&pid) = found.get(at) {
        for child in children.get(&pid).into_iter().flatten() {
            if !found.contains(child) {
                found.push(*child);
            }
        }
        at += 1;
    }
    found
}

/// What each of `pids` listens on and has open to write.
#[cfg(target_os = "macos")]
pub fn open_by(pids: &[u32]) -> HashMap<u32, Vec<Open>> {
    if pids.is_empty() {
        return HashMap::new();
    }
    let list = pids
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    // Where macOS keeps it, which a PATH without the system's admin folders misses.
    let lsof = ["/usr/sbin/lsof", "/usr/bin/lsof"]
        .into_iter()
        .find(|p| Path::new(p).is_file())
        .unwrap_or("lsof");
    let output = std::process::Command::new(lsof)
        .args(["-n", "-P", "-w", "-F", "pfatnT", "-p", &list])
        .output();
    let text = output
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default();
    parse_lsof(&text)
}

/// `lsof -F pfatnT` output, by process: a `p` line starts a process, an `f` line each file it
/// has, then its access (`a`), type (`t`), name (`n`) and, for a TCP socket, its state (`T`).
#[cfg(any(target_os = "macos", test))]
pub fn parse_lsof(text: &str) -> HashMap<u32, Vec<Open>> {
    #[derive(Default)]
    struct File {
        fd: Option<u32>,
        access: String,
        kind: String,
        name: String,
        listening: bool,
    }
    let mut found: HashMap<u32, Vec<Open>> = HashMap::new();
    let mut pid = None;
    let mut file = File::default();
    let mut flush = |pid: Option<u32>, file: &File| {
        let Some(pid) = pid else {
            return;
        };
        let item = match file.kind.as_str() {
            "IPv4" | "IPv6" if file.listening => file
                .name
                .rsplit_once(':')
                .and_then(|(_, port)| port.parse().ok())
                .map(Open::Listen),
            "REG" if file.fd.is_some_and(|fd| fd > 2) && file.access.contains(['w', 'u']) => {
                Some(Open::Write(PathBuf::from(&file.name)))
            }
            _ => None,
        };
        if let Some(item) = item {
            let own = found.entry(pid).or_default();
            if !own.contains(&item) {
                own.push(item);
            }
        }
    };
    for line in text.lines() {
        let (tag, value) = line.split_at(line.len().min(1));
        match tag {
            "p" => {
                flush(pid, &file);
                file = File::default();
                pid = value.parse().ok();
            }
            "f" => {
                flush(pid, &file);
                file = File {
                    fd: value.parse().ok(),
                    ..File::default()
                };
            }
            "a" => file.access = value.to_string(),
            "t" => file.kind = value.to_string(),
            "n" => file.name = value.to_string(),
            "T" => file.listening |= value == "ST=LISTEN",
            _ => {}
        }
    }
    flush(pid, &file);
    found
}

/// What each of `pids` listens on and has open to write, from `/proc`: each descriptor's link
/// names its file or socket, its `fdinfo` how it was opened, and `/proc/net/tcp` which
/// sockets listen and on what port.
#[cfg(target_os = "linux")]
pub fn open_by(pids: &[u32]) -> HashMap<u32, Vec<Open>> {
    let mut listening: HashMap<u64, u16> = HashMap::new();
    for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
        let text = std::fs::read_to_string(table).unwrap_or_default();
        listening.extend(parse_proc_tcp(&text));
    }
    let mut found: HashMap<u32, Vec<Open>> = HashMap::new();
    for pid in pids {
        let Ok(entries) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(fd) = name.to_str().and_then(|n| n.parse::<u32>().ok()) else {
                continue;
            };
            let Ok(target) = std::fs::read_link(entry.path()) else {
                continue;
            };
            let text = target.to_string_lossy();
            let item = if let Some(inode) = text
                .strip_prefix("socket:[")
                .and_then(|rest| rest.strip_suffix(']'))
                .and_then(|n| n.parse::<u64>().ok())
            {
                listening.get(&inode).copied().map(Open::Listen)
            } else if fd > 2 && target.is_absolute() && writes(*pid, fd) && target.is_file() {
                Some(Open::Write(target.clone()))
            } else {
                None
            };
            if let Some(item) = item {
                let own = found.entry(*pid).or_default();
                if !own.contains(&item) {
                    own.push(item);
                }
            }
        }
    }
    found
}

/// Whether a descriptor was opened to write, as its `fdinfo` flags say.
#[cfg(target_os = "linux")]
fn writes(pid: u32, fd: u32) -> bool {
    let info = std::fs::read_to_string(format!("/proc/{pid}/fdinfo/{fd}")).unwrap_or_default();
    info.lines()
        .find_map(|line| line.strip_prefix("flags:"))
        .and_then(|flags| u32::from_str_radix(flags.trim(), 8).ok())
        .is_some_and(|flags| flags & 0o3 != 0)
}

/// The listening sockets in a `/proc/net/tcp` table, by inode, with their ports: a row's
/// local address is `hex-address:hex-port`, its state `0A` for listening, its inode the
/// tenth field.
#[cfg(any(target_os = "linux", test))]
pub fn parse_proc_tcp(text: &str) -> HashMap<u64, u16> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.get(3) != Some(&"0A") {
                return None;
            }
            let port = fields.get(1)?.rsplit_once(':')?.1;
            let port = u16::from_str_radix(port, 16).ok()?;
            let inode = fields.get(9)?.parse().ok()?;
            Some((inode, port))
        })
        .collect()
}

/// Elsewhere nothing is looked at, so nothing is said.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn open_by(_pids: &[u32]) -> HashMap<u32, Vec<Open>> {
    HashMap::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_names_its_port_in_the_ways_people_write_it() {
        assert_eq!(named_ports("npm run dev -- --port 3000"), [3000]);
        assert_eq!(named_ports("vite --port=5173"), [5173]);
        assert_eq!(named_ports("rails s -p 4000"), [4000]);
        assert_eq!(named_ports("env PORT=8080 node server.js"), [8080]);
        assert_eq!(named_ports("python3 -m http.server 8000"), [8000]);
        assert_eq!(named_ports("curl http://localhost:3000/health"), [3000]);
        assert_eq!(named_ports("uvicorn app:app --host 0.0.0.0:9000"), [9000]);
        assert!(named_ports("cargo test -p cellix").is_empty());
        assert!(
            named_ports("ssh example.com:22").is_empty(),
            "not a local address"
        );
        assert!(named_ports("mkdir -p build").is_empty());
    }

    #[test]
    fn lsof_says_what_listens_and_what_is_written() {
        let text = "p41\nfcwd\na \ntDIR\nn/x\nf1\naw\ntREG\nn/tmp/out\nf3\nau\ntIPv4\n\
                    n127.0.0.1:3000\nTST=LISTEN\nTQR=0\nf4\naw\ntREG\nn/tmp/shop.sqlite\n\
                    f5\nar\ntREG\nn/tmp/read.txt\nf6\nau\ntIPv4\nn127.0.0.1:5000->127.0.0.1:6000\n\
                    TST=ESTABLISHED\np42\nf7\nau\ntREG\nn/tmp/shop.sqlite\n";
        let open = parse_lsof(text);
        assert_eq!(
            open[&41],
            [
                Open::Listen(3000),
                Open::Write(PathBuf::from("/tmp/shop.sqlite"))
            ]
        );
        assert_eq!(open[&42], [Open::Write(PathBuf::from("/tmp/shop.sqlite"))]);
    }

    #[test]
    fn proc_net_tcp_says_which_sockets_listen() {
        let text = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
           0: 0100007F:0BB8 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 5551 1\n\
           1: 0100007F:1388 0100007F:1770 01 00000000:00000000 00:00000000 00000000  1000        0 5552 1\n";
        let found = parse_proc_tcp(text);
        assert_eq!(found.get(&5551), Some(&3000));
        assert!(!found.contains_key(&5552), "connected, not listening");
    }

    /// Two tabs whose trees meet: one listens on a port the other's command names, and both
    /// write one file; an agent's own program writing its own logs is nothing.
    #[test]
    fn where_two_trees_meet_is_said_with_both_names() {
        let tabs = [
            Tab {
                name: "Claude Code".into(),
                pid: 10,
            },
            Tab {
                name: "Codex".into(),
                pid: 20,
            },
        ];
        let processes: Processes = [
            (10, (1, "claude".to_string())),
            (11, (10, "node server.js".to_string())),
            (20, (1, "codex".to_string())),
            (21, (20, "npm run dev -- --port 3000".to_string())),
        ]
        .into_iter()
        .collect();
        let trees = vec![tree(&processes, 10), tree(&processes, 20)];
        let db = PathBuf::from("/tmp/shop/dev.sqlite");
        let open: HashMap<u32, Vec<Open>> = [
            (11, vec![Open::Listen(3000), Open::Write(db.clone())]),
            (21, vec![Open::Write(db.clone())]),
            (10, vec![Open::Write(PathBuf::from("/tmp/agent.log"))]),
            (20, vec![Open::Write(PathBuf::from("/tmp/agent.log"))]),
        ]
        .into_iter()
        .collect();
        let found = clashes(&tabs, &trees, &processes, &open);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(
            found[0].title(),
            "Codex and Claude Code both want port 3000"
        );
        assert!(
            found[0].detail().contains("npm run dev"),
            "{}",
            found[0].detail()
        );
        assert_eq!(
            found[0].line_for("Codex"),
            "Wants port 3000, which Claude Code holds"
        );
        assert_eq!(
            found[1].title(),
            "Claude Code and Codex both write dev.sqlite"
        );
        assert_eq!(
            found[1].line_for("Claude Code"),
            "Writes dev.sqlite, as Codex does"
        );
    }
}
