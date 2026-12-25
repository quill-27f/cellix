//! Agents working at once share the machine: a worktree keeps their files apart, not their
//! ports, caches or databases. Two dev servers on one port, or two test runs on one SQLite
//! file, fail in ways that look like bugs in the code. While two or more run here, a look
//! every few seconds, off the main thread, at what each one's processes listen on, the ports
//! their commands name, and the files they have open to write, finds where two meet, and the
//! app says so plainly, naming both and the port or file, before it shows as a strange
//! failure.
//!
//! On macOS `lsof` says what a process has open; on Linux `/proc` does. `ps` gives the tree.

use cellix_render::{Font, Measure};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// An agent, or anything else in a tab of the pane: what it's called and the process its
/// program runs as, the root of its tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub name: String,
    /// What names the tab while it runs (`Session::tab_key`), whatever it's called.
    pub key: String,
    pub pid: u32,
}

/// One of two that meet: what its tab is called, the command that does it, and what names the
/// tab (`Tab::key`), as two can be called alike and one renamed.
pub type Party = (String, String, String);

/// Where two meet.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Clash {
    /// Both listen on one port, as two servers can on different addresses: each, with the
    /// command that listens.
    Port {
        port: u16,
        first: Party,
        second: Party,
    },
    /// One's command names a port the other's process listens on: it will fail to start, or
    /// talk to the other's server. The one that holds it, then the one that wants it.
    Wants {
        port: u16,
        holder: Party,
        wants: Party,
    },
    /// Both have one file open to write: a database, a cache, a lock.
    File {
        path: PathBuf,
        first: Party,
        second: Party,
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
    /// two tabs, whatever they're called by now. Where both do the same, whichever is named
    /// first; who holds a port and who wants it is an order, and swapped it's another clash,
    /// with another to go to.
    pub fn same(&self, other: &Self) -> bool {
        let (mine, theirs) = (self.tabs(), other.tabs());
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

    /// The tabs of `agents`, in its order: the first is the one to go to.
    pub fn tabs(&self) -> (&str, &str) {
        match self {
            Clash::Port { first, second, .. } | Clash::File { first, second, .. } => {
                (&second.2, &first.2)
            }
            Clash::Wants { holder, wants, .. } => (&wants.2, &holder.2),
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

/// An agent's line that says it meets another (`line_for`, and how many more there are) as it
/// fits in `room`: the file's name is cut first, then whom it's shared with goes, and how many
/// more there are is never cut, or one file is all it seems. None for any other words. Read
/// from the words, which are all a window attached to a workspace is sent.
pub fn fit(line: &str, room: f32, font: Font, measure: &dyn Measure) -> Option<String> {
    let counted = line.strip_suffix(" more").and_then(|said| {
        let (said, count) = said.rsplit_once(" and ")?;
        (count.parse::<usize>().ok()).map(|_| line.split_at(said.len()))
    });
    let (said, more) = counted.unwrap_or((line, ""));
    let (does, who) = if said.ends_with(" does") {
        said.split_at(said.rfind(", as ")?)
    } else if said.ends_with(" wants") || said.ends_with(" holds") {
        said.split_at(said.rfind(", which ")?)
    } else {
        return None;
    };
    // A port is said whole; what's written is a file, whose name may be any length.
    let (does, file) = match does.find("Writes ") {
        Some(at) => does.split_at(at + "Writes ".len()),
        None => (does, ""),
    };
    let fits = |said: &String| measure.width(said, font) <= room;
    let cut = |who: &str| {
        let ends = (file.char_indices().rev().map(|(at, _)| at)).take_while(|at| *at > 0);
        ends.map(|at| format!("{does}{}…{who}{more}", file[..at].trim_end()))
            .find(fits)
    };
    let least = || {
        let left = (room - measure.width(more, font)).max(0.0);
        let does = crate::context::elide_in(does.trim_end(), left, font, measure);
        format!("{does}{more}")
    };
    Some(
        (Some(line.to_string()).filter(fits))
            .or_else(|| cut(who))
            .or_else(|| Some(format!("{does}{file}{more}")).filter(fits))
            .or_else(|| cut(""))
            .unwrap_or_else(least),
    )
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
/// name; and where two tabs meet. `root` is the project's folder.
pub fn look(tabs: &[Tab], root: &Path) -> Vec<Clash> {
    if tabs.len() < 2 {
        return Vec::new();
    }
    let processes = processes();
    let trees: Vec<Vec<u32>> = tabs.iter().map(|t| tree(&processes, t.pid)).collect();
    let all: Vec<u32> = trees.iter().flatten().copied().collect();
    let open = open_by(&all);
    let home = std::env::var_os("HOME").map(|home| real(home.into()));
    let around = Around {
        states: home.as_deref().map(state_places).unwrap_or_default(),
        home,
        project: &|| project_folders(root),
        ignored: &cellix_review::ignored,
        runs: &crate::hold::program_of,
    };
    clashes(tabs, &trees, &processes, &open, &around)
}

/// What a look at files goes by besides the processes.
pub struct Around<'a> {
    pub home: Option<PathBuf>,
    /// Where tools keep their own state (`state_places`).
    pub states: Vec<PathBuf>,
    /// The project's folders, its worktrees' too; none when that can't be told.
    pub project: &'a dyn Fn() -> Option<Vec<PathBuf>>,
    /// Those of some files that git ignores, asked once in the project's folder that holds them.
    pub ignored: &'a dyn Fn(&Path, &[PathBuf]) -> Vec<PathBuf>,
    /// The program file a process runs, where the system says.
    pub runs: &'a dyn Fn(u32) -> Option<PathBuf>,
}

/// Whether a file agents write together is said.
enum Said {
    Yes,
    No,
    /// Unless git ignores it, by this folder of the project.
    UnlessIgnored(PathBuf),
}

impl Around<'_> {
    /// Whether `path`, which agents write together, is said, or is no clash by design (#287).
    /// Whether it's the project's comes first: there only what a running program leaves is let
    /// pass, by its name, or a database the one `tool` writes, and only where git ignores it.
    /// Outside, that is too, and so is a tool's own state where tools keep it, written by the
    /// one `tool` alone. Where it can't be told which folders are the project's, it's said.
    fn said<'f>(
        &self,
        path: &Path,
        tool: Option<&str>,
        folders: impl FnOnce() -> Option<&'f [PathBuf]>,
    ) -> Said {
        let runtime = runtime(path);
        let own = tool.is_some_and(|tool| self.tools_own(path, tool));
        let kept = tool.is_some() && database(path);
        if !(runtime || own || kept) {
            return Said::Yes;
        }
        let Some(folders) = folders() else {
            return Said::Yes;
        };
        // A worktree can be in the project's own folder: the nearest holds it.
        let holds = (folders.iter())
            .filter(|folder| path.starts_with(folder))
            .max_by_key(|folder| folder.components().count());
        match holds {
            Some(folder) if runtime || kept => Said::UnlessIgnored(folder.clone()),
            Some(_) => Said::Yes,
            None if runtime || own => Said::No,
            None => Said::Yes,
        }
    }

    /// Whether it's where `tool` keeps its own state: one of the known places, or the folder
    /// of its own name in the home folder. The person's settings are never.
    fn tools_own(&self, path: &Path, tool: &str) -> bool {
        let settings = |home: &PathBuf| {
            [".config", ".ssh"]
                .iter()
                .any(|name| path.starts_with(home.join(name)))
        };
        let named =
            |home: &PathBuf| !tool.is_empty() && path.starts_with(home.join(format!(".{tool}")));
        !self.home.as_ref().is_some_and(settings)
            && (self.states.iter().any(|place| path.starts_with(place))
                || self.home.as_ref().is_some_and(named))
    }
}

/// The path as `lsof` and `/proc` name it.
fn real(path: PathBuf) -> PathBuf {
    dunce::canonicalize(&path).unwrap_or(path)
}

/// Where tools keep their own state under `home`: the agents' folders, the package managers'
/// caches, the system's places for it, and where XDG's variables say.
fn state_places(home: &Path) -> Vec<PathBuf> {
    let known = [
        ".claude",
        ".claude.json",
        ".codex",
        ".gemini",
        ".cursor",
        ".kiro",
        ".copilot",
        ".cargo",
        ".npm",
        ".cache",
        ".local/share",
        ".local/state",
        "Library/Caches",
        "Library/Application Support",
        "Library/Logs",
    ];
    let said = ["XDG_CACHE_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME"];
    let said = (said.iter())
        .filter_map(|name| std::env::var_os(name).map(PathBuf::from))
        .filter(|place| place.is_absolute() && !home.starts_with(place));
    (known.iter().map(|name| home.join(name)))
        .chain(said)
        .map(real)
        .collect()
}

/// The folders of the project `root` is in, as `lsof` and `/proc` name them: its repository's
/// checkout and worktrees whole, though `root` is a folder in one, or `root` alone outside a
/// repository. None when git can't say.
fn project_folders(root: &Path) -> Option<Vec<PathBuf>> {
    let root = real(root.to_path_buf());
    let none = |folder: &Path| {
        let there = std::fs::symlink_metadata(folder.join(".git"));
        there.is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    };
    if root.ancestors().all(none) {
        return Some(vec![root]);
    }
    #[cfg(unix)]
    let listed = cellix_review::registered_checkouts(&root);
    #[cfg(not(unix))]
    let listed: Option<Vec<PathBuf>> = None;
    let mut folders: Vec<PathBuf> = listed?.into_iter().map(real).collect();
    // A folder in a checkout listed is that checkout's: as one of its own, git would be asked
    // twice about one checkout.
    if !folders.iter().any(|folder| root.starts_with(folder)) {
        folders.push(root);
    }
    Some(folders)
}

/// Where the agents' own installers put their programs with a version in the path, each named
/// in full from its last fixed folder to the program itself. `<version>` is `2.1.3` alone;
/// `<slot>` may have a build or a platform after it, `2.1.3@<hash>.<n>` or
/// `0.50.0-aarch64-apple-darwin`. Npm's packages have no version in their path.
const AGENTS: [(&str, &str); 10] = [
    ("claude", ".local/share/claude/versions/<version>"),
    (
        "claude",
        ".local/share/claude/versions/bundles/<slot>/claude.app/Contents/MacOS/claude",
    ),
    ("claude", "Caskroom/claude-code/<version>/claude"),
    (
        "codex",
        ".codex/packages/standalone/releases/<slot>/bin/codex",
    ),
    (
        "codex",
        ".codex/packages/app-server-daemon/releases/<slot>/bin/codex",
    ),
    ("codex", "Caskroom/codex/<version>/codex"),
    (
        "codex",
        "Caskroom/codex/<version>/codex-aarch64-apple-darwin",
    ),
    (
        "codex",
        "Caskroom/codex/<version>/codex-x86_64-apple-darwin",
    ),
    ("codex", "Cellar/codex/<version>/bin/codex"),
    ("gemini", "Cellar/gemini-cli/<version>/bin/gemini"),
];

/// Which program a file is, and what it's called. It's the file's own path: two of one name in
/// two places are two programs. Only an agent's own, in one of the `AGENTS` layouts, is the
/// same one in any version and any of its layouts, as an update leaves two running at once.
fn program(file: &Path) -> (PathBuf, String) {
    let text = file.to_string_lossy();
    // Linux says so of one an update has since taken away; elsewhere that's its name.
    let gone = text
        .strip_suffix(" (deleted)")
        .filter(|_| cfg!(target_os = "linux"));
    let parts: Vec<&str> = gone.unwrap_or(&text).split('/').collect();
    let laid = |layout: &str| {
        let layout: Vec<&str> = layout.split('/').collect();
        parts.len() > layout.len()
            && (parts[parts.len() - layout.len()..].iter().zip(layout)).all(|(part, named)| {
                match named {
                    "<version>" => version(part),
                    "<slot>" => slot(part),
                    named => *part == named,
                }
            })
    };
    match AGENTS.iter().find(|(_, layout)| laid(layout)) {
        // No path of a file's own, which is whole.
        Some((agent, _)) => (PathBuf::from(agent), agent.to_string()),
        None => (file.to_path_buf(), file_name(file).to_ascii_lowercase()),
    }
}

/// Whether it's a version, digits and dots alone: `2.1.3`.
fn version(part: &str) -> bool {
    let numbers: Vec<&str> = part.split('.').collect();
    let number = |n: &&str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    numbers.len() == 3 && numbers.iter().all(number)
}

/// Whether it's a version as an agent's own installer names its folder: alone, with its build
/// (`2.1.3@<hash>.<n>`), or with the platform (`0.50.0-aarch64-apple-darwin`).
fn slot(part: &str) -> bool {
    let hex = |w: &str| !w.is_empty() && w.bytes().all(|b| b.is_ascii_hexdigit());
    let platforms = [
        "aarch64-apple-darwin",
        "x86_64-apple-darwin",
        "aarch64-unknown-linux-musl",
        "x86_64-unknown-linux-musl",
        "aarch64-unknown-linux-gnu",
        "x86_64-unknown-linux-gnu",
    ];
    if let Some((number, build)) = part.split_once('@') {
        return version(number) && build.split_once('.').is_some_and(|(a, b)| hex(a) && hex(b));
    }
    match part.split_once('-') {
        Some((number, platform)) => version(number) && platforms.contains(&platform),
        None => version(part),
    }
}

/// Whether a file is a database by its name's end.
fn database(path: &Path) -> bool {
    let name = file_name(path).to_ascii_lowercase();
    [".db", ".sqlite", ".sqlite3"]
        .iter()
        .any(|end| name.ends_with(end))
}

/// Whether a file is one a running program leaves beside its work, by its name's end: a log,
/// turned over too (`x.log.1`, `x.log.2026-12-24`), a process id, a database's journal, cargo's
/// locks on its cache and a build folder, or a lock that isn't a package manager's list of versions, which is source.
fn runtime(path: &Path) -> bool {
    let name = file_name(path).to_ascii_lowercase();
    let turned = name.split_once(".log.").is_some_and(|(_, rest)| {
        let rest = rest.strip_suffix(".gz").unwrap_or(rest);
        rest.starts_with(|c: char| c.is_ascii_digit())
            && (rest.chars()).all(|c| c.is_ascii_digit() || matches!(c, '-' | '_' | '.'))
    });
    let versions = [
        "cargo.lock",
        "yarn.lock",
        "poetry.lock",
        "uv.lock",
        "gemfile.lock",
        "flake.lock",
        "pipfile.lock",
        "pdm.lock",
        "pixi.lock",
        "composer.lock",
        "bun.lock",
        "deno.lock",
        "mix.lock",
        "rebar.lock",
        "pubspec.lock",
        "podfile.lock",
        "shard.lock",
        "chart.lock",
        "buf.lock",
        "mise.lock",
        "devenv.lock",
        "conan.lock",
        "paket.lock",
    ];
    let ends = [".log", ".pid", "-wal", "-shm", "-journal"];
    turned
        || ends.iter().any(|end| name.ends_with(end))
        || name == ".package-cache"
        || name == ".cargo-lock"
        || (name.ends_with(".lock") && !versions.contains(&name.as_str()))
}

/// Where two tabs meet, from what each one's tree has open and its commands say.
pub fn clashes(
    tabs: &[Tab],
    trees: &[Vec<u32>],
    processes: &Processes,
    open: &HashMap<u32, Vec<Open>>,
    around: &Around,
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
                    Open::Write(path) if *pid != tabs[index].pid && !device(path) => {
                        files.entry(path.clone()).or_default().push((index, *pid))
                    }
                    Open::Write(_) => {}
                }
            }
        }
    }
    let named = |(index, pid): (usize, u32)| -> Party {
        let tab = &tabs[index];
        (tab.name.clone(), command(pid), tab.key.clone())
    };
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
    // Asked of git once a look, and only where a file may be let pass.
    let project = std::cell::OnceCell::new();
    let mut met = Vec::new();
    let mut asked: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
    for (path, writers) in files {
        let mut pairs = (writers.iter().enumerate())
            .flat_map(|(at, one)| writers[at + 1..].iter().map(move |two| (*one, *two)))
            .filter(|(one, two)| one.0 != two.0);
        // Two running different programs, whichever writers they are, before two of one tool.
        // One whose program can't be told is unlike any other.
        let runs = |pid: u32| (around.runs)(pid).map(|file| program(&file));
        let unlike = |(one, two): &((usize, u32), (usize, u32))| {
            let one = runs(one.1);
            one.is_none() || one != runs(two.1)
        };
        let (pair, tool) = match pairs.clone().find(unlike) {
            Some(pair) => (pair, None),
            None => match pairs.next() {
                Some(pair) => (pair, runs(pair.0.1).map(|(_, tool)| tool)),
                None => continue,
            },
        };
        let folders = || project.get_or_init(|| (around.project)()).as_deref();
        match around.said(&path, tool.as_deref(), folders) {
            Said::Yes => {}
            Said::No => continue,
            Said::UnlessIgnored(folder) => {
                asked.entry(folder).or_default().push(path.clone());
            }
        }
        met.push((path, pair));
    }
    // One git for each of the project's folders, whatever the number of files.
    let ignored: HashSet<PathBuf> = (asked.iter())
        .flat_map(|(folder, paths)| (around.ignored)(folder, paths))
        .collect();
    for (path, (first, second)) in met {
        if !ignored.contains(&path) {
            found.push(Clash::File {
                path,
                first: named(first),
                second: named(second),
            });
        }
    }
    found
}

/// Files that are open to write in every program: terminals, the null device.
fn device(path: &Path) -> bool {
    ["/dev", "/proc", "/sys"]
        .iter()
        .any(|at| path.starts_with(at))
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

    /// Whether two agents are said to clash on `path`, where the first's processes run `one` and
    /// the second's `two`, program files each ("" where it can't be told), and all write it.
    /// The project is ~/shop and its worktree ~/shop-fix, or can't be told; git ignores what's
    /// under a `target`.
    fn said(path: &str, one: &[&str], two: &[&str], told: bool) -> bool {
        let home = PathBuf::from("/home/ana");
        let tab = |name: &str, pid| Tab {
            name: name.into(),
            key: name.into(),
            pid,
        };
        let tabs = [tab("Claude Code", 100), tab("Codex", 200)];
        let mut processes = Processes::new();
        let mut trees = Vec::new();
        let mut open = HashMap::new();
        let mut files = HashMap::new();
        for (tab, commands) in tabs.iter().zip([one, two]) {
            processes.insert(tab.pid, (1, tab.name.clone()));
            let mut tree = vec![tab.pid];
            for (pid, command) in (tab.pid + 1..).zip(commands) {
                processes.insert(pid, (tab.pid, command.to_string()));
                open.insert(pid, vec![Open::Write(path.into())]);
                files.insert(pid, PathBuf::from(command));
                tree.push(pid);
            }
            trees.push(tree);
        }
        let around = Around {
            states: state_places(&home),
            home: Some(home),
            project: &|| told.then(|| vec!["/home/ana/shop".into(), "/home/ana/shop-fix".into()]),
            ignored: &|folder, paths| {
                let target = folder.join("target");
                (paths
                    .iter()
                    .filter(|path| path.starts_with(&target))
                    .cloned())
                .collect()
            },
            runs: &|pid| files.get(&pid).filter(|f| f.is_absolute()).cloned(),
        };
        let found = clashes(&tabs, &trees, &processes, &open, &around);
        assert!(
            found.iter().all(|c| matches!(c, Clash::File { .. })),
            "{found:?}"
        );
        !found.is_empty()
    }

    /// Whether a file is the project's comes first: there everything is said but what a
    /// running program leaves and git ignores. Outside, that and a tool's own state in the
    /// places tools keep it, written by that tool alone, is by design (#287).
    #[test]
    fn a_tools_own_state_logs_and_locks_are_no_clash() {
        let memo = ["/opt/bin/memo-mcp"];
        let is_said = |path: &str| said(path, &memo, &memo, true);
        for path in [
            // The project's own, by whatever name: versions, source, a log git keeps.
            "/home/ana/shop/Cargo.lock",
            "/home/ana/shop/target/Cargo.lock",
            "/home/ana/shop-fix/yarn.lock",
            "/home/ana/shop/poetry.lock",
            "/home/ana/shop/src/audit.log.ts",
            "/home/ana/shop/target/audit.log.ts",
            "/home/ana/shop/.package-cache.json",
            "/home/ana/shop/dev.log",
            "/home/ana/shop/dev.log.1",
            "/home/ana/shop/build.lock",
            "/home/ana/shop/dev.sqlite",
            "/home/ana/shop-fix/dev.sqlite",
            "/home/ana/shop/debug/.cargo-lock",
            // Outside it, what's nobody's state: settings, a shared database.
            "/home/ana/.config/nvim/init.lua",
            "/home/ana/.ssh/config",
            "/home/ana/.other/state.db",
            "/home/ana/notes/state.db",
            "/srv/shared/dev.sqlite",
            "/srv/shared/Cargo.lock",
        ] {
            assert!(is_said(path), "{path}");
        }
        for path in [
            "/home/ana/shop/target/dev.log",
            "/home/ana/shop/target/dev.log.2026-12-24",
            "/home/ana/shop/target/build.lock",
            "/home/ana/shop/target/dev.sqlite-wal",
            "/home/ana/shop/target/debug/.cargo-lock",
            // One tool's database that git ignores: nothing for the person to do.
            "/home/ana/shop/target/state.db",
            "/home/ana/shop-fix/target/dev.sqlite",
            "/home/ana/shop/target/dev.sqlite3",
            "/home/ana/shop-fix/target/server.pid",
            "/home/ana/.cargo/.package-cache",
            "/home/ana/logs/claude.log.2026-12-24",
            "/srv/shared/dev.log",
            "/home/ana/.memo-mcp/state.db",
            "/home/ana/.cache/memo/state.db",
            "/home/ana/.codex/state.db",
            "/home/ana/Library/Application Support/memo/state.db",
            "/dev/null",
        ] {
            assert!(!is_said(path), "{path}");
        }
        // A database git ignores, written by two programs, is said; one it doesn't is above.
        let ignored = "/home/ana/shop/target/state.db";
        assert!(said(ignored, &memo, &["/usr/bin/sqlite3"], true));
        // Two tools in one tool's place.
        let state = "/home/ana/.cache/memo/state.db";
        assert!(said(state, &memo, &["/usr/bin/sqlite3"], true));
    }

    /// The same program is the same file: two of one name are two, and one that can't be told
    /// is unlike any. An agent's own is itself in any version, where it's installed.
    #[test]
    fn a_program_is_known_by_its_file_and_an_agents_in_any_version() {
        let state = "/home/ana/shop/target/state.db";
        let (import, report) = ("/opt/import/bin/server", "/opt/report/bin/server");
        assert!(said(state, &[import], &[report], true));
        assert!(!said(state, &[import], &[import], true));
        assert!(said(state, &[""], &[""], true), "neither can be told");
        assert!(said(state, &[import], &[""], true));
        let claude = |version: &str| format!("/home/ana/.local/share/claude/versions/{version}");
        let (old, new) = (claude("2.1.3"), claude("2.2.0"));
        assert!(!said(state, &[&old], &[&new], true));
        assert!(!said("/home/ana/.claude/state.db", &[&old], &[&new], true));
        let codex = |version: &str| format!("/opt/homebrew/Caskroom/codex/{version}/codex");
        assert!(!said(state, &[&codex("0.50.0")], &[&codex("0.51.0")], true));
        assert!(said(state, &[&old], &[&codex("0.50.0")], true));
        let gemini = |version: &str| format!("/usr/local/Cellar/gemini-cli/{version}/bin/gemini");
        assert!(!said(
            state,
            &[&gemini("0.9.0")],
            &[&gemini("0.10.0")],
            true
        ));
        // As the agents' own installers lay them out on a Mac, two versions after an update.
        let bundle = |slot: &str, file: &str| {
            format!("/home/ana/.local/share/claude/versions/bundles/{slot}/{file}")
        };
        let app = "claude.app/Contents/MacOS/claude";
        let (old, new) = (
            "2.1.358@2e91923ba1d1.7160785e",
            "2.1.359@0b1a708c5d2f.71612aa0",
        );
        assert!(!said(
            state,
            &[&bundle(old, app)],
            &[&bundle(new, app)],
            true
        ));
        let beside = "claude.app/Contents/MacOS/import";
        assert!(said(
            state,
            &[&bundle(old, beside)],
            &[&bundle(new, beside)],
            true
        ));
        assert!(said(
            state,
            &[&bundle("1.import", app)],
            &[&bundle("2.report", app)],
            true
        ));
        let release = |slot: &str, file: &str| {
            format!("/home/ana/.codex/packages/standalone/releases/{slot}/bin/{file}")
        };
        let (old, new) = (
            "0.180.0-aarch64-apple-darwin",
            "0.181.0-aarch64-apple-darwin",
        );
        assert!(!said(
            state,
            &[&release(old, "codex")],
            &[&release(new, "codex")],
            true
        ));
        assert!(said(
            state,
            &[&release(old, "import")],
            &[&release(new, "import")],
            true
        ));
        let (one, two) = ("0.180.0-import", "0.181.0-report");
        assert!(said(
            state,
            &[&release(one, "codex")],
            &[&release(two, "codex")],
            true
        ));
        // Its background server's package, and Claude Code's plain file, are other layouts of
        // the same tools; on Linux an update has taken the old one away.
        let daemon = release(old, "codex").replace("standalone", "app-server-daemon");
        assert!(!said(state, &[&release(new, "codex")], &[&daemon], true));
        let plain = "/home/ana/.local/share/claude/versions/2.1.357";
        let bundled = bundle("2.1.358@2e91923ba1d1.7160785e", app);
        assert!(!said(state, &[plain], &[&bundled], true));
        let gone = format!("{plain} (deleted)");
        let linux = cfg!(target_os = "linux");
        assert_eq!(said(state, &[&gone], &[&bundled], true), !linux);
        assert!(
            said(state, &[&bundled], &[&daemon], true),
            "two agents' tools"
        );
        let other = release(old, "codex").replace("standalone", "other");
        assert!(said(state, &[&release(old, "codex")], &[&other], true));
        // Those slots are a version there alone.
        let elsewhere = |slot: &str| format!("/opt/homebrew/Caskroom/codex/{slot}/codex");
        assert!(said(state, &[&elsewhere(old)], &[&elsewhere(new)], true));
        // Only the version's own place is left out, and only where an installer puts it.
        for (one, two) in [
            (
                "/opt/codex/1.import/bin/server",
                "/opt/codex/2.report/bin/server",
            ),
            ("/opt/codex/1.0/bin/server", "/opt/codex/2.0/bin/server"),
            ("/opt/claude/1.0.0/claude", "/opt/claude/2.0.0/claude"),
            ("/srv/claude/versions/2.1.3", "/srv/claude/versions/2.2.0"),
            (
                "/opt/homebrew/Caskroom/codex/1.import/codex",
                "/opt/homebrew/Caskroom/codex/2.report/codex",
            ),
            (
                "/opt/homebrew/Caskroom/codex/0.50.0/codex",
                "/opt/homebrew/Caskroom/codex/0.51.0/import",
            ),
            (
                "/opt/homebrew/Caskroom/codex/0.50.0/1.0/codex",
                "/opt/homebrew/Caskroom/codex/0.50.0/2.0/codex",
            ),
            (
                "/home/ana/claude/versions/2.1.3",
                "/home/bo/claude/versions/2.1.3",
            ),
        ] {
            assert!(said(state, &[one], &[two], true), "{one} and {two}");
        }
        // Not every program in a folder of that name is the agent.
        let beside = ["/opt/codex/bin/import", "/opt/codex/bin/report"];
        assert!(said(state, &beside[..1], &beside[1..], true));
    }

    /// Git can't say which folders are the project's: nothing is taken to be outside it.
    #[test]
    fn a_file_is_said_when_the_projects_folders_cant_be_told() {
        let memo = ["/opt/bin/memo-mcp"];
        for path in [
            "/home/ana/shop/dev.sqlite",
            "/home/ana/shop/target/state.db",
            "/home/ana/.memo-mcp/state.db",
            "/home/ana/shop-fix/dev.log",
        ] {
            assert!(said(path, &memo, &memo, false), "{path}");
        }
    }

    /// One pair of different programs among all the writers keeps the clash, in any order.
    #[test]
    fn one_unlike_writer_keeps_a_clash_whatever_the_order() {
        let state = "/home/ana/.memo-mcp/state.db";
        let (memo, sqlite) = ("/opt/bin/memo-mcp", "/usr/bin/sqlite3");
        assert!(!said(state, &[memo], &[memo], true));
        assert!(!said(state, &[memo, memo], &[memo], true));
        assert!(said(state, &[memo, sqlite], &[memo], true));
        assert!(said(state, &[sqlite, memo], &[memo], true));
        assert!(said(state, &[memo], &[memo, sqlite], true));
        assert!(said(state, &[memo], &[sqlite, memo], true));
        // Two programs of one agent's alone are nobody's clash.
        assert!(!said(state, &[memo, sqlite], &[], true));
    }

    /// The project's folders by a real git: from a folder in it, its whole checkout and its
    /// worktrees, and what it ignores; the folder alone where there's no repository, and
    /// nothing where git fails.
    #[cfg(unix)]
    #[test]
    fn the_projects_folders_are_its_repositorys() {
        let dir = tempfile::tempdir().unwrap();
        let top = dunce::canonicalize(dir.path()).unwrap();
        let shop = top.join("shop");
        let ui = shop.join("ui");
        std::fs::create_dir_all(&ui).unwrap();
        assert_eq!(project_folders(&ui), Some(vec![ui.clone()]));
        let git = |args: &[&str]| {
            let who = ["-c", "user.name=A", "-c", "user.email=a@example.com"];
            let ran = std::process::Command::new("git")
                .arg("-C")
                .arg(&shop)
                .args(who)
                .args(args)
                .output()
                .unwrap();
            assert!(ran.status.success(), "{args:?}: {ran:?}");
        };
        std::fs::write(shop.join(".gitignore"), "*.log\n").unwrap();
        std::fs::write(shop.join("kept.log"), "").unwrap();
        git(&["init", "-q", "-b", "main"]);
        git(&["add", "-f", "."]);
        git(&["commit", "-q", "-m", "first"]);
        git(&["worktree", "add", "-q", "../shop-fix"]);
        let folders = project_folders(&ui).unwrap();
        assert_eq!(folders, [shop.clone(), top.join("shop-fix")]);
        let ignored = |path: PathBuf| !cellix_review::ignored(&shop, &[path]).is_empty();
        assert!(ignored(shop.join("dev.log")));
        assert!(!ignored(shop.join("kept.log")), "tracked");
        assert!(!ignored(shop.join("dev.sqlite")));
        // One git answers for as many as there are, past what an argument list holds, each by
        // its own name.
        let many: Vec<PathBuf> = (0..30_000)
            .map(|n| {
                shop.join(format!(
                    "d{n}/a [name] long enough to fill the arguments.log"
                ))
            })
            .chain([shop.join("two\nlines.log"), shop.join("page.rs")])
            .collect();
        assert_eq!(cellix_review::ignored(&shop, &many), many[..30_001]);
        // One tool's database by a real git: said untracked and tracked, quiet ignored.
        let tab = |name: &str, pid| Tab {
            name: name.into(),
            key: name.into(),
            pid,
        };
        let tabs = [tab("Claude Code", 10), tab("Codex", 20)];
        let trees = [vec![10, 11], vec![20, 21]];
        let is_said = |path: &Path, other: &str| {
            let processes = Processes::new();
            let write = || vec![Open::Write(path.to_path_buf())];
            let around = Around {
                home: None,
                states: Vec::new(),
                project: &|| project_folders(&ui),
                ignored: &cellix_review::ignored,
                runs: &|pid| Some(if pid == 11 { "/opt/memo-mcp" } else { other }.into()),
            };
            let open: HashMap<u32, Vec<Open>> = [(11, write()), (21, write())].into();
            !clashes(&tabs, &trees, &processes, &open, &around).is_empty()
        };
        std::fs::write(shop.join(".gitignore"), "*.log\n*.db\n").unwrap();
        std::fs::write(shop.join("kept.db"), "").unwrap();
        git(&["add", "-f", "kept.db"]);
        assert!(
            is_said(&shop.join("dev.sqlite"), "/opt/memo-mcp"),
            "untracked"
        );
        assert!(is_said(&shop.join("kept.db"), "/opt/memo-mcp"), "tracked");
        assert!(!is_said(&shop.join("state.db"), "/opt/memo-mcp"), "ignored");
        assert!(
            is_said(&shop.join("state.db"), "/usr/bin/sqlite3"),
            "by two programs"
        );
        // A name that isn't UTF-8 is asked of by its own bytes: as text it's another file's,
        // in a folder that's ignored. Only Linux's disk can hold one, to be tracked there.
        use std::os::unix::ffi::OsStrExt;
        let odd = shop.join(std::ffi::OsStr::from_bytes(b"bad\xff"));
        std::fs::write(shop.join(".gitignore"), "*.db\nbad\u{fffd}/\n").unwrap();
        assert!(!is_said(
            &shop.join("bad\u{fffd}/dev.sqlite"),
            "/opt/memo-mcp"
        ));
        assert!(
            is_said(&odd.join("dev.sqlite"), "/opt/memo-mcp"),
            "its own name"
        );
        #[cfg(target_os = "linux")]
        {
            std::fs::create_dir(&odd).unwrap();
            std::fs::write(odd.join("state.db"), "").unwrap();
            assert!(!is_said(&odd.join("state.db"), "/opt/memo-mcp"), "ignored");
            git(&["add", "-f", "bad*"]);
            assert!(is_said(&odd.join("state.db"), "/opt/memo-mcp"), "tracked");
        }
        std::fs::remove_dir_all(shop.join(".git")).unwrap();
        std::fs::write(shop.join(".git"), "no repository\n").unwrap();
        assert_eq!(project_folders(&ui), None);
        assert!(!ignored(shop.join("dev.log")));
    }

    /// What's tracked is what the file's own checkout has in its index, though Cellix was
    /// started with another's in its environment, as from a git hook (codex-review, #287). In a
    /// process of its own, as the environment is the whole process's. And one git answers for
    /// the whole checkout with a folder of it open.
    #[cfg(unix)]
    #[test]
    fn a_tools_own_checkout_says_whats_tracked_whatever_index_is_set() {
        const CHILD: &str = "CELLIX_TEST_ANOTHER_INDEX";
        let git = |folder: &Path, args: &[&str]| {
            let ran = std::process::Command::new("git")
                .env_remove("GIT_INDEX_FILE")
                .arg("-C")
                .arg(folder)
                .args(["-c", "user.name=A", "-c", "user.email=a@example.com"])
                .args(args)
                .output()
                .unwrap();
            assert!(ran.status.success(), "{args:?}: {ran:?}");
        };
        let Some(top) = std::env::var_os(CHILD).map(PathBuf::from) else {
            let dir = tempfile::tempdir().unwrap();
            let top = dunce::canonicalize(dir.path()).unwrap();
            for name in ["one", "two"] {
                let folder = top.join(name);
                std::fs::create_dir_all(folder.join("ui")).unwrap();
                std::fs::write(folder.join(".gitignore"), "*.log\n").unwrap();
                std::fs::write(folder.join("kept.log"), "").unwrap();
                git(&folder, &["init", "-q", "-b", "main"]);
                git(&folder, &["add", ".gitignore"]);
            }
            git(&top.join("two"), &["add", "-f", "kept.log"]);
            let test = std::thread::current();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", test.name().unwrap()])
                .env(CHILD, &top)
                .env("GIT_INDEX_FILE", top.join("one/.git/index"))
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && said.contains("1 passed"),
                "{said}"
            );
            return;
        };
        assert!(std::env::var_os("GIT_INDEX_FILE").is_some(), "the other's");
        let two = top.join("two");
        let tab = |name: &str, pid| Tab {
            name: name.into(),
            key: name.into(),
            pid,
        };
        let tabs = [tab("Claude Code", 10), tab("Codex", 20)];
        let trees = [vec![10, 11], vec![20, 21]];
        let names = ["kept.log", "dev.log", "ui/dev.log"];
        let write = || -> Vec<Open> {
            let files = names.iter().map(|name| two.join(name));
            files.map(Open::Write).collect()
        };
        let open: HashMap<u32, Vec<Open>> = [(11, write()), (21, write())].into();
        let calls = std::cell::Cell::new(0);
        let around = Around {
            home: None,
            states: Vec::new(),
            project: &|| project_folders(&two.join("ui")),
            ignored: &|folder, paths| {
                calls.set(calls.get() + 1);
                cellix_review::ignored(folder, paths)
            },
            runs: &|_| None,
        };
        let found = clashes(&tabs, &trees, &Processes::new(), &open, &around);
        let said: Vec<_> = found.iter().map(Clash::key).collect();
        let kept = two.join("kept.log");
        assert_eq!(said, [format!("clash:file:{}", kept.display())]);
        assert_eq!(calls.get(), 1);
    }

    /// Git is asked once for each of the project's folders, for all of its files that two write.
    #[test]
    fn git_is_asked_once_for_all_the_files_of_a_folder() {
        let tab = |name: &str, pid| Tab {
            name: name.into(),
            key: name.into(),
            pid,
        };
        let tabs = [tab("Claude Code", 10), tab("Codex", 20)];
        let trees = [vec![10, 11], vec![20, 21]];
        let paths = ["/shop/a.log", "/shop/b.log", "/shop/c.rs", "/fix/a.log"];
        let write = || -> Vec<Open> { paths.iter().map(|path| Open::Write(path.into())).collect() };
        let open: HashMap<u32, Vec<Open>> = [(11, write()), (21, write())].into();
        let calls = std::cell::RefCell::new(Vec::new());
        let around = Around {
            home: None,
            states: Vec::new(),
            project: &|| Some(vec!["/shop".into(), "/fix".into()]),
            ignored: &|folder, paths| {
                (calls.borrow_mut()).push((folder.to_path_buf(), paths.to_vec()));
                vec!["/shop/a.log".into()]
            },
            runs: &|_| None,
        };
        let found = clashes(&tabs, &trees, &Processes::new(), &open, &around);
        let said: Vec<_> = found.iter().map(Clash::key).collect();
        let files = ["/fix/a.log", "/shop/b.log", "/shop/c.rs"];
        assert_eq!(said, files.map(|path| format!("clash:file:{path}")));
        let of = |paths: &[&str]| paths.iter().map(PathBuf::from).collect::<Vec<_>>();
        let asked = vec![
            ("/fix".into(), of(&["/fix/a.log"])),
            ("/shop".into(), of(&["/shop/a.log", "/shop/b.log"])),
        ];
        assert_eq!(calls.into_inner(), asked);
    }

    /// Two tabs whose trees meet: one listens on a port the other's command names, and both
    /// write one file; an agent's own program writing its own logs is nothing.
    #[test]
    fn where_two_trees_meet_is_said_with_both_names() {
        let tabs = [
            Tab {
                name: "Claude Code".into(),
                key: "Claude Code".into(),
                pid: 10,
            },
            Tab {
                name: "Codex".into(),
                key: "Codex".into(),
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
        let around = Around {
            home: None,
            states: Vec::new(),
            project: &|| None,
            ignored: &|_, _| Vec::new(),
            runs: &|_| None,
        };
        let found = clashes(&tabs, &trees, &processes, &open, &around);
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
