//! Handing an agent's work to another of the person's machines, and taking it back. An
//! approved plan goes to run on a machine (`cellix plan send`, or Approve on… where the plan is
//! approved), and an agent moves there, or back here, with its conversation.
//!
//! Each crossing is one SSH connection opened with the person's own keys, never a password
//! Cellix holds. Across it goes one line of JSON, the `Header`, then the bytes of whatever
//! files it names: an agent's transcript, where it has to go with it. The Cellix on the other
//! side checks the project's folder and branch are there before it reads any of them, writes
//! them where that agent keeps its conversations there, and starts the agent under a host of
//! its own, as the side pane starts one. It answers with one line, `MARK` and JSON: where the
//! host's socket is, or why nothing started, in words to show as they are.
//!
//! What runs there is shown here by a tab whose program is `ssh … cellix attach <socket>`: a
//! viewer of that host, as a Cellix there would be, so the agent runs on when the tab closes.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

/// What every answer from the other side starts with, so a line a login prints is never taken
/// for one.
pub const MARK: &str = "cellix-handoff ";
/// Bumped when the header changes in a way an older Cellix would misread.
const VERSION: u32 = 1;
/// The longest header read: a plan rides in it.
const HEADER_LIMIT: u64 = 8 << 20;
/// The most a move carries, its transcript and what's kept beside it.
const CARRY_LIMIT: u64 = 4 << 30;
/// How long SSH may take to reach a machine before it's given up.
const CONNECT_TIMEOUT: &str = "ConnectTimeout=10";
/// What a machine's shell runs to find its own Cellix, one new enough to take work, and run
/// it with what follows. Non-interactive SSH often has a short PATH, so the usual places are
/// tried too, Cellix Desktop's own install among them. 127 when there's none, 126 when the only
/// one is too old. No single quotes: it goes inside them.
const FIND_CELLIX: &str = r#"old=
for c in "$(command -v cellix 2>/dev/null)" "$HOME/.local/bin/cellix" "$HOME/.cargo/bin/cellix" /opt/homebrew/bin/cellix /usr/local/bin/cellix $(ls -d "$HOME"/.local/share/cellix/desktop/v*/*/cellix 2>/dev/null | sort -r); do
  [ -n "$c" ] && [ -x "$c" ] || continue
  if "$c" --help 2>/dev/null | grep -q "plan send"; then exec "$c" "$@"; fi
  old=1
done
[ -n "$old" ] && exit 126
exit 127"#;
/// What a tab showing an agent elsewhere runs: SSH to the viewer there, again after a dropped
/// connection, until the agent ends or the viewer can't find it. SSH says 255 for its own
/// failures, a lost network among them; anything else is the viewer's answer.
const RECONNECT: &str = r#"m=$1; shift
while :; do
  "$@"; s=$?
  [ "$s" = 255 ] || exit "$s"
  printf '\r\nLost the connection to %s. Trying again in 5 seconds.\r\n' "$m"
  sleep 5
done"#;

/// One of the person's machines, as they name it and as SSH reaches it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Machine {
    pub name: String,
    pub destination: String,
}

/// The machines the person has: those saved in Cellix Desktop that SSH reaches, then the hosts
/// their SSH configuration names, each once.
pub fn machines(home: &Path, var: &dyn Fn(&str) -> Option<String>) -> Vec<Machine> {
    let mut found = desktop_machines(home, var);
    let config = std::fs::read_to_string(home.join(".ssh/config")).unwrap_or_default();
    for host in ssh_hosts(&config) {
        if !found.iter().any(|m| {
            m.destination.rsplit('@').next() == Some(host.as_str())
                || m.name.eq_ignore_ascii_case(&host)
        }) {
            found.push(Machine {
                name: host.clone(),
                destination: host,
            });
        }
    }
    found
}

/// The machine `word` names: one of `known` by its name or how it's reached, or else `word`
/// itself as SSH would take it, a host, an alias or `user@host`.
pub fn find_machine(word: &str, known: &[Machine]) -> Result<Machine, String> {
    let word = word.trim();
    if let Some(machine) = known
        .iter()
        .find(|m| m.name.eq_ignore_ascii_case(word) || m.destination == word)
    {
        return Ok(machine.clone());
    }
    if valid_destination(word) {
        return Ok(Machine {
            name: word.to_string(),
            destination: word.to_string(),
        });
    }
    Err(format!(
        "{word:?} isn't a machine Cellix knows: name one from Cellix Desktop or ~/.ssh/config, \
         or give it as SSH does (host or user@host)"
    ))
}

/// Whether SSH can be handed `text` as where to go, and never take it for an option.
fn valid_destination(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with('-')
        && text
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.-:@+[]%".contains(&c))
}

/// The hosts an SSH configuration names, leaving out patterns, which name no one machine.
pub fn ssh_hosts(config: &str) -> Vec<String> {
    let mut hosts = Vec::new();
    for line in config.lines() {
        let line = line.trim();
        let mut words = line.split(|c: char| c.is_whitespace() || c == '=');
        let Some(key) = words.next() else {
            continue;
        };
        if !key.eq_ignore_ascii_case("host") {
            continue;
        }
        for host in words.filter(|w| !w.is_empty()) {
            let pattern = host.contains(['*', '?', '!']);
            if !pattern && valid_destination(host) && !hosts.iter().any(|h| h == host) {
                hosts.push(host.to_string());
            }
        }
    }
    hosts
}

/// Where Cellix Desktop keeps its settings, as the `directories` crate names it there.
fn desktop_folder(home: &Path, var: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support/dev.Cellix.Cellix-Desktop")
    } else {
        let config = var("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map_or_else(|| home.join(".config"), PathBuf::from);
        config.join("cellixdesktop")
    }
}

/// The SSH machines saved in Cellix Desktop, with the account a saved login uses there.
fn desktop_machines(home: &Path, var: &dyn Fn(&str) -> Option<String>) -> Vec<Machine> {
    let folder = desktop_folder(home, var);
    let Ok(text) = std::fs::read_to_string(folder.join("desktop.json")) else {
        return Vec::new();
    };
    let Ok(library) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Vec::new();
    };
    let listed = library["machines"].as_array().cloned().unwrap_or_default();
    listed
        .iter()
        .filter(|m| m["kind"] == "Ssh")
        .filter_map(|m| {
            let host = m["host"].as_str()?.trim().to_string();
            if !valid_destination(&host) {
                return None;
            }
            let name = m["name"].as_str().map(str::trim).unwrap_or_default();
            let name = if name.is_empty() { &host } else { name };
            let destination = match saved_account(&folder, &host) {
                Some(user) if !host.contains('@') => format!("{user}@{host}"),
                _ => host.clone(),
            };
            Some(Machine {
                name: name.to_string(),
                destination,
            })
        })
        .collect()
}

/// The account Cellix Desktop signs in to `host` with, where one was saved: its name alone,
/// kept outside the keychain under the hash of the login's id.
#[cfg(unix)]
fn saved_account(folder: &Path, host: &str) -> Option<String> {
    use sha2::{Digest, Sha256};
    let id = format!("ssh://{host}");
    let marker = folder
        .join("logins")
        .join(format!("{:x}", Sha256::digest(id.as_bytes())));
    let user = std::fs::read_to_string(marker).ok()?;
    let user = user.trim();
    let fits = !user.is_empty()
        && user
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.$+".contains(&c));
    fits.then(|| user.to_string())
}

#[cfg(not(unix))]
fn saved_account(_folder: &Path, _host: &str) -> Option<String> {
    None
}

/// What goes ahead of the files: the work, where it's to be done, and what to start.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Header {
    pub version: u32,
    /// The project's folder as the sending machine names it: `~/…` when it's under the home
    /// folder, so the same project is found under another home, else whole.
    pub folder: String,
    /// The same folder whole, as the sending machine has it, which a transcript names.
    pub from_folder: String,
    /// The sending machine's name, for the words the agent is given.
    pub from_machine: String,
    /// The branch the work is on, empty outside git.
    pub branch: String,
    /// The commit it's at, which the other machine is told it may not have.
    pub commit: String,
    /// `claude`, `codex` or `gemini`.
    pub program: String,
    /// What the agent is called: "Claude Code".
    pub name: String,
    /// An approved plan to carry out.
    pub plan: Option<String>,
    /// The agent's own session, to resume rather than start afresh.
    pub resume: Option<String>,
    /// The files that follow, in order.
    pub files: Vec<Carried>,
    /// The size its terminal starts at, columns and rows.
    pub size: (u16, u16),
    /// Only checks it could start: nothing is written or started.
    pub check_only: bool,
}

/// A file that crosses with an agent: where it goes, under that agent's own folder on the other
/// machine, and how long it is. `{project}` in the path is the folder Claude Code names after
/// the project there, `{hash}` the one Gemini CLI names by the project's hash.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Carried {
    /// `claude`, `codex` or `gemini`: whose folder it goes under.
    pub under: String,
    pub path: String,
    pub len: u64,
}

/// Why what was sent to another machine didn't start there, as far as can be told.
#[derive(Debug)]
pub enum Unsent {
    /// Nothing started: the far side said so, or nothing reached it.
    Refused(String),
    /// Its answer never came: it may have started there all the same (9502151b review, 5).
    Lost(String),
}

impl std::fmt::Display for Unsent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(why) | Self::Lost(why) => f.write_str(why),
        }
    }
}

/// What the other side says came of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Answer {
    pub ok: bool,
    /// Why nothing started, in words to show as they are.
    pub error: String,
    /// The started agent's host's socket there.
    pub socket: String,
    /// The project's folder there, whole.
    pub folder: String,
    /// The checkpoint taken there before the agent began.
    pub base: String,
    /// What else to say: a commit it hasn't got, say.
    pub notes: Vec<String>,
    /// A commit made there of the agent's changes, and the ref that keeps it.
    pub commit: String,
    pub reference: String,
    /// The conversation that came, for the agent to be started on here.
    pub resume: String,
    /// Nothing is known to have started, though its program may have run, as where its host
    /// didn't answer in time: the side that sent it takes that as an answer that never came,
    /// never as a refusal (Codex's 68ef337a review, 3). An older Cellix never says it.
    pub may_run: bool,
    /// Nothing was started: what it says is a refusal for sure. A Cellix from before this
    /// never says it, though one from before `may_run` could start an agent and still answer
    /// that it didn't, so what it refuses is taken as an answer that never came (Codex's
    /// 0efc280e review, 6). That costs only a look there before resuming here.
    pub none_started: bool,
}

impl Answer {
    /// What's said where `name` couldn't start here, with `error`: whether its program may
    /// have run all the same (`hold::launched`) too.
    pub(crate) fn not_started(name: &str, error: &io::Error) -> Self {
        let may_run = crate::hold::launched(error);
        Self {
            may_run,
            none_started: !may_run,
            ..Self::failed(format!("{name} couldn't start here: {error}."))
        }
    }

    /// A refusal, where nothing was started.
    fn failed(error: impl Into<String>) -> Self {
        Self {
            error: error.into(),
            none_started: true,
            ..Self::default()
        }
    }

    /// The line it's said in.
    pub fn line(&self) -> String {
        format!("{MARK}{}", serde_json::to_string(self).unwrap_or_default())
    }
}

/// The folder as a machine names it to another: under the home folder as `~/…`, the home
/// folder as HOME names it or as it really is (on a Mac, /tmp is /private/tmp).
pub fn shared_folder(folder: &Path, home: Option<&Path>) -> String {
    let real = home.and_then(|home| dunce::canonicalize(home).ok());
    let under = |home: &Path| folder.strip_prefix(home).ok();
    match home
        .and_then(under)
        .or_else(|| real.as_deref().and_then(under))
    {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Some(rest) => format!("~/{}", rest.display()),
        None => folder.display().to_string(),
    }
}

/// The folder a machine's name for it means here.
fn folder_here(named: &str, home: Option<&Path>) -> Option<PathBuf> {
    match (named.strip_prefix("~/"), named == "~", home) {
        (Some(rest), _, Some(home)) => Some(home.join(rest)),
        (None, true, Some(home)) => Some(home.to_path_buf()),
        _ if Path::new(named).is_absolute() => Some(PathBuf::from(named)),
        _ => None,
    }
}

/// Runs git in `root`, and gives what it printed when it worked.
fn git(root: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// The branch and commit a folder is at, empty outside git or on no branch.
pub fn branch_and_commit(root: &Path) -> (String, String) {
    let branch = git(root, &["symbolic-ref", "--short", "-q", "HEAD"]).unwrap_or_default();
    let commit = git(root, &["rev-parse", "--verify", "-q", "HEAD"]).unwrap_or_default();
    (branch, commit)
}

/// The hash Gemini CLI names a project's folder of chats by.
#[cfg(unix)]
fn folder_hash(folder: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(folder.as_bytes()))
}

#[cfg(not(unix))]
fn folder_hash(_folder: &str) -> String {
    String::new()
}

/// Where an agent keeps its conversations on this machine.
pub fn agent_home(under: &str, home: &Path) -> Option<PathBuf> {
    match under {
        "claude" => crate::transcript::claude_home(),
        "codex" => crate::transcript::codex_home(),
        "gemini" => Some(home.join(".gemini")),
        _ => None,
    }
}

/// What carries `transcript`, an agent's conversation here, to another machine: the file and
/// what Claude Code keeps beside it (its helpers' transcripts, long tool output), each as a
/// path under the agent's own folder there. `base` is that folder here (`agent_home`). None
/// where the transcript isn't under it, so there's no saying where it would go.
pub fn carry(
    program: &str,
    transcript: &Path,
    folder: &Path,
    base: &Path,
) -> Option<Vec<(Carried, PathBuf)>> {
    transcript.strip_prefix(base).ok()?;
    let project = crate::transcript::project_folder(&folder.display().to_string());
    let hash = folder_hash(&folder.display().to_string());
    let named = |path: &Path| -> String {
        path.components()
            .map(|part| {
                let part = part.as_os_str().to_string_lossy();
                if program == "claude" && part == project {
                    "{project}".to_string()
                } else if program == "gemini" && !hash.is_empty() && part == hash {
                    "{hash}".to_string()
                } else {
                    part.into_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("/")
    };
    let mut files = vec![transcript.to_path_buf()];
    // Claude Code keeps a conversation's helpers and its longer tool output in a folder named
    // as the transcript is, beside it.
    if program == "claude" {
        let beside = transcript.with_extension("");
        let mut more = Vec::new();
        gather(&beside, 4, &mut more);
        more.sort();
        files.extend(more);
    }
    let mut total = 0u64;
    let mut carried = Vec::new();
    for file in files {
        let len = std::fs::metadata(&file).ok()?.len();
        total += len;
        if total > CARRY_LIMIT {
            return None;
        }
        let path = named(file.strip_prefix(base).ok()?);
        let under = program.to_string();
        carried.push((Carried { under, path, len }, file));
    }
    Some(carried)
}

/// Every file under `folder`, `depth` folders deep.
fn gather(folder: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() && depth > 0 {
            gather(&entry.path(), depth - 1, found);
        } else if kind.is_file() {
            found.push(entry.path());
        }
    }
}

/// Copies `len` bytes from `from` to `to`, with each of `swaps` replaced as it goes: where a
/// transcript names the project's folder on the machine it came from, it names it here.
fn copy_swapping(
    from: &mut impl Read,
    to: &mut impl Write,
    len: u64,
    swaps: &[(Vec<u8>, Vec<u8>)],
) -> io::Result<()> {
    let longest = swaps.iter().map(|(old, _)| old.len()).max().unwrap_or(0);
    let mut left = len;
    let mut carry: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let want = usize::try_from(left.min(chunk.len() as u64)).unwrap_or(chunk.len());
        let read = if want == 0 {
            0
        } else {
            from.read(&mut chunk[..want])?
        };
        if read == 0 && left > 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the connection ended before the transcript had all come",
            ));
        }
        left -= read as u64;
        carry.extend_from_slice(&chunk[..read]);
        let last = left == 0;
        // Where every swap could still start and be whole.
        let safe = if last {
            carry.len()
        } else {
            carry.len().saturating_sub(longest.saturating_sub(1))
        };
        let mut out = Vec::with_capacity(carry.len());
        let mut at = 0;
        while at < safe {
            let found = swaps
                .iter()
                .find(|(old, _)| !old.is_empty() && carry[at..].starts_with(old));
            match found {
                Some((old, new)) => {
                    out.extend_from_slice(new);
                    at += old.len();
                }
                None => {
                    out.push(carry[at]);
                    at += 1;
                }
            }
        }
        to.write_all(&out)?;
        carry.drain(..at.min(carry.len()));
        if last {
            to.write_all(&carry)?;
            return to.flush();
        }
    }
}

/// The path JSON writes for a folder, without its quotes.
fn json_path(path: &str) -> Vec<u8> {
    let quoted = serde_json::to_string(path).unwrap_or_default();
    quoted
        .strip_prefix('"')
        .and_then(|q| q.strip_suffix('"'))
        .unwrap_or_default()
        .as_bytes()
        .to_vec()
}

/// Where an agent's program is on this machine: on its PATH, or where installing without root
/// puts programs, which a PATH over SSH often lacks.
fn find_program(program: &str) -> Option<PathBuf> {
    let machine = crate::install::Machine::here();
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&machine.path).collect();
    dirs.extend(machine.user_bins());
    dirs.extend(
        ["/opt/homebrew/bin", "/usr/local/bin"]
            .iter()
            .map(PathBuf::from),
    );
    if let Some(home) = &machine.home {
        dirs.push(home.join(".claude/local"));
        dirs.push(home.join(".npm-global/bin"));
        dirs.push(home.join(".bun/bin"));
    }
    let path = std::env::join_paths(dirs).ok()?;
    crate::ask::find(program, &path)
}

/// What an approved plan's agent is told to do with it.
fn plan_prompt(file: &str, from: &str) -> String {
    let from = if from.is_empty() {
        "another machine".to_string()
    } else {
        from.to_string()
    };
    format!(
        "Carry out the approved plan in {file}. It was approved on {from} and sent here to be \
         done: read it first, then do the work."
    )
}

/// Takes a handoff: checks it can be done here, writes what came with it, and starts the
/// agent under a host, as the side pane would. Reads the header, then the files it names.
pub fn receive(input: &mut impl BufRead) -> Answer {
    let mut line = String::new();
    if input.take(HEADER_LIMIT).read_line(&mut line).is_err() {
        return Answer::failed("Nothing came to start.");
    }
    let header: Header = match serde_json::from_str(&line) {
        Ok(header) => header,
        Err(_) => return Answer::failed("What came wasn't work for Cellix to start."),
    };
    receive_with(header, input, None)
}

/// `receive`, with its header read. `folder` is where it goes instead, for an agent taken back
/// to the project it came from here: then only its conversation is written, for the window
/// that took it to start it in a tab of its own.
pub fn receive_with(header: Header, input: &mut impl Read, folder: Option<&Path>) -> Answer {
    if header.version != VERSION {
        return Answer::failed(
            "Cellix here is a different version from the one sending: update both to the same.",
        );
    }
    let home = crate::settings::home();
    let named = header.folder.clone();
    let found = folder
        .map(Path::to_path_buf)
        .or_else(|| folder_here(&named, home.as_deref()));
    let Some(found) = found.filter(|f| f.is_dir()) else {
        return Answer::failed(format!("There's no folder {named} here."));
    };
    let Ok(root) = dunce::canonicalize(&found) else {
        return Answer::failed(format!("There's no folder {named} here."));
    };
    let mut notes = Vec::new();
    if !header.branch.is_empty() && folder.is_none() {
        let branch = &header.branch;
        let Some(current) = git(&root, &["rev-parse", "--abbrev-ref", "HEAD"]) else {
            return Answer::failed(format!(
                "{named} isn't a git repository here, so it can't be on branch {branch}."
            ));
        };
        if current != *branch {
            let spec = format!("refs/heads/{branch}");
            let exists = git(&root, &["rev-parse", "--verify", "-q", &spec]).is_some();
            return Answer::failed(if exists {
                format!(
                    "{named} is on branch {current} here, not {branch}. Switch it (git switch \
                     {branch}), then send again."
                )
            } else {
                format!("{named} has no branch {branch} here. Push it there, then send again.")
            });
        }
        let spec = format!("{}^{{commit}}", header.commit);
        if !header.commit.is_empty() && git(&root, &["cat-file", "-e", &spec]).is_none() {
            let short: String = header.commit.chars().take(7).collect();
            notes.push(format!(
                "It hasn't got your latest commit on {branch} ({short}), so the agent works from \
                 what's here. Push it if the work needs it."
            ));
        }
    }
    let Some(program) = find_program(&header.program) else {
        return Answer::failed(format!(
            "{} isn't installed here: there's no {} on its PATH.",
            header.name, header.program
        ));
    };
    let resume = match &header.resume {
        Some(id) => match crate::agents::resume_args(&header.name, id) {
            Some(args) => Some(args),
            None => {
                return Answer::failed(format!(
                    "{} can't be told which conversation to pick up, so it can't be moved with \
                     it.",
                    header.name
                ));
            }
        },
        None => None,
    };
    if header.check_only {
        return Answer {
            ok: true,
            folder: root.display().to_string(),
            notes,
            ..Answer::default()
        };
    }
    // What came with it goes where this agent keeps its conversations here, naming the project
    // as it's named here.
    let root_text = root.display().to_string();
    let mut swaps = Vec::new();
    if !header.from_folder.is_empty() && header.from_folder != root_text {
        swaps.push((json_path(&header.from_folder), json_path(&root_text)));
        let (from, here) = (folder_hash(&header.from_folder), folder_hash(&root_text));
        if !from.is_empty() {
            swaps.push((from.into_bytes(), here.into_bytes()));
        }
    }
    let project = crate::transcript::project_folder(&root_text);
    let hash = folder_hash(&root_text);
    for carried in &header.files {
        let Some(base) = home.as_deref().and_then(|h| agent_home(&carried.under, h)) else {
            return Answer::failed("There's nowhere here to keep the conversation.");
        };
        let relative = carried
            .path
            .replace("{project}", &project)
            .replace("{hash}", &hash);
        let safe = Path::new(&relative)
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
        if !safe {
            return Answer::failed("The conversation named a place outside its folder.");
        }
        let into = base.join(&relative);
        let written = private_parent(&into)
            .and_then(|()| cellix_components::private::file(&into))
            .and_then(|mut file| copy_swapping(input, &mut file, carried.len, &swaps));
        if let Err(e) = written {
            return Answer::failed(format!("The conversation couldn't be kept here: {e}."));
        }
    }
    if folder.is_some() {
        return Answer {
            ok: true,
            folder: root_text,
            resume: header.resume.clone().unwrap_or_default(),
            notes,
            ..Answer::default()
        };
    }
    let mut prompt = None;
    if let Some(plan) = &header.plan {
        let plans = root.join(".cellix/plans");
        let count = std::fs::read_dir(&plans).map_or(0, Iterator::count);
        let file = plans.join(format!("{:03}.md", count + 1));
        let kept = std::fs::create_dir_all(&plans).and_then(|()| std::fs::write(&file, plan));
        if let Err(e) = kept {
            return Answer::failed(format!("The plan couldn't be written here: {e}."));
        }
        let shown = format!(".cellix/plans/{:03}.md", count + 1);
        prompt = Some(plan_prompt(&shown, &header.from_machine));
    }
    // Before it begins, so what it changes can be read against how the folder stood.
    let label = format!("Before {} began", header.name);
    let base = cellix_review::checkpoint(&root, &label).map_or_else(String::new, |t| t.commit);
    match start_here(&header, &program, &root, resume, prompt) {
        Ok(socket) => Answer {
            ok: true,
            socket: socket.display().to_string(),
            folder: root_text,
            base,
            notes,
            ..Answer::default()
        },
        Err(e) => Answer::not_started(&header.name, &e),
    }
}

/// Makes the folder `file` goes in, only the person's to read.
fn private_parent(file: &Path) -> io::Result<()> {
    let Some(parent) = file.parent() else {
        return Ok(());
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(parent)
}

/// Starts the agent in `root` under a host of its own, as a tab of the side pane would be, so a
/// Cellix opened on the folder here shows it. Gives the host's socket.
fn start_here(
    header: &Header,
    program: &Path,
    root: &Path,
    resume: Option<Vec<String>>,
    prompt: Option<String>,
) -> io::Result<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let (mut env, mut launch) = crate::app::launch_line(&header.program, None, &path, None);
    launch[0] = program.display().to_string();
    if let Some(args) = resume {
        let at = 1 + crate::agents::launch_args(&header.program).len();
        launch.splice(at..at, args);
    } else if let Some(prompt) = prompt.as_deref() {
        launch.extend(crate::agents::first_prompt(&header.program, prompt).unwrap_or_default());
    }
    // The agent's own folder goes on its PATH, where SSH's PATH lacked it.
    if let Some(folder) = program.parent() {
        let at = env.iter().position(|pair| pair.starts_with("PATH="));
        let now = at.map_or_else(|| path.clone(), |i| env[i][5..].into());
        if let Some(joined) = crate::app::path_with(folder, &now) {
            match at {
                Some(i) => env[i] = format!("PATH={joined}"),
                None => env.push(format!("PATH={joined}")),
            }
        }
    }
    let (cols, rows) = header.size;
    let size = (cols.max(20), rows.max(5));
    let job = crate::hold::Job {
        name: header.name.clone(),
        argv: launch,
        env,
        folder: root.to_path_buf(),
        size,
        pixels: (0, 0),
        member: Some(crate::hold::Member {
            name: header.program.clone(),
            kind: header.program.clone(),
            parent: None,
            outlive: false,
            away: None,
            role: None,
            parent_key: None,
            formerly: Vec::new(),
            under: None,
            lead: Default::default(),
        }),
    };
    let sessions = crate::hold::folder_of(root);
    crate::hold::mark_project(root);
    let own = crate::hold::own_program()?;
    let held = crate::hold::start(&own, &sessions, &job)?;
    // Without Unix there's no host, so `start` never gives one: `Held` has no values there.
    #[cfg(unix)]
    let socket = held.socket.clone();
    #[cfg(not(unix))]
    let socket = match held {};
    Ok(socket)
}

/// How to reach a machine: SSH, as the person has it set up.
#[derive(Clone, Debug)]
pub struct Link {
    /// The SSH program: `ssh` as PATH finds it.
    pub ssh: PathBuf,
    pub machine: Machine,
}

/// Puts `text` in single quotes for a POSIX shell.
pub(crate) fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

impl Link {
    pub fn new(machine: Machine) -> Self {
        Self {
            ssh: PathBuf::from("ssh"),
            machine,
        }
    }

    /// What the machine's shell is given to run Cellix there with `args`.
    fn remote(args: &[&str]) -> String {
        let mut line = format!("sh -c {} cellix", quote(FIND_CELLIX));
        for arg in args {
            line.push(' ');
            line.push_str(&quote(arg));
        }
        line
    }

    /// SSH running Cellix there with `args`, with nobody to ask for a password.
    fn batch(&self, args: &[&str]) -> Command {
        let mut command = Command::new(&self.ssh);
        command
            .args(["-T", "-o", "BatchMode=yes", "-o", CONNECT_TIMEOUT])
            .arg(&self.machine.destination)
            .arg(Self::remote(args));
        command
    }

    /// Words for how running Cellix there went, where it gave no answer of its own.
    fn failure(&self, code: Option<i32>, said: &str) -> String {
        let machine = &self.machine.name;
        match code {
            Some(127) => format!(
                "Cellix isn't installed on {machine}. Install it there (Cellix Desktop does when \
                 it connects), then try again."
            ),
            Some(126) => format!(
                "Cellix on {machine} is older than this one and can't take work. Update it there, \
                 then try again."
            ),
            _ => {
                let last = said.lines().rev().find(|l| !l.trim().is_empty());
                match last {
                    Some(line) => format!("Couldn't reach {machine} over SSH: {}", line.trim()),
                    None => format!("Couldn't reach {machine} over SSH."),
                }
            }
        }
    }

    /// Runs Cellix there with `args`, feeding it what `feed` writes, and gives its answer.
    fn ask(
        &self,
        args: &[&str],
        feed: impl FnOnce(&mut dyn Write) -> io::Result<()> + Send + 'static,
    ) -> Result<Answer, String> {
        self.asked(args, feed).map_err(|unsent| unsent.to_string())
    }

    /// `ask`, telling a far side that said nothing started from one whose answer never came.
    fn asked(
        &self,
        args: &[&str],
        feed: impl FnOnce(&mut dyn Write) -> io::Result<()> + Send + 'static,
    ) -> Result<Answer, Unsent> {
        let mut child = self
            .batch(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| Unsent::Refused(format!("Couldn't run ssh: {e}")))?;
        let mut stdin = child.stdin.take();
        // Fed apart, so a far side that answers early, as it does when the folder isn't there,
        // is read while what it no longer wants is still being written.
        let writer = std::thread::spawn(move || {
            if let Some(stdin) = stdin.as_mut() {
                let _ = feed(stdin);
            }
        });
        let output = child
            .wait_with_output()
            .map_err(|e| Unsent::Lost(format!("ssh failed: {e}")))?;
        let _ = writer.join();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let answer = stdout
            .lines()
            .rev()
            .find_map(|line| line.strip_prefix(MARK))
            .and_then(|json| serde_json::from_str::<Answer>(json).ok());
        match answer {
            Some(answer) => judged(&self.machine.name, answer),
            // What was sent may have started something there all the same.
            None => Err(Unsent::Lost(self.failure(
                output.status.code(),
                &String::from_utf8_lossy(&output.stderr),
            ))),
        }
    }

    /// Sends `header` and the files after it, and gives what came of it there.
    pub fn send(&self, header: &Header, files: &[PathBuf]) -> Result<Answer, Unsent> {
        let line = serde_json::to_string(header).map_err(|e| Unsent::Refused(e.to_string()))?;
        let files = files.to_vec();
        self.asked(&["handoff", "receive"], move |stdin| {
            stdin.write_all(line.as_bytes())?;
            stdin.write_all(b"\n")?;
            for file in files {
                io::copy(&mut std::fs::File::open(file)?, stdin)?;
            }
            stdin.flush()
        })
    }

    /// Has the agent there commit what it changed since it began, beside its branch, and
    /// brings that commit here into `root`'s repository. Gives it as a commit to review.
    pub fn changes(
        &self,
        away: &crate::hold::Away,
        root: &Path,
    ) -> Result<cellix_review::Commit, String> {
        let summary = format!("What changed on {}", self.machine.name);
        let answer = self.ask(
            &["handoff", "changes", &away.folder, &away.base, &summary],
            |_| Ok(()),
        )?;
        let local = format!("refs/cellix/away/{}", slug(&self.machine.name));
        let source = format!("{}:{}", self.machine.destination, away.folder);
        let spec = format!("+{}:{local}", answer.reference);
        let fetched = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["fetch", "--no-tags", "--quiet", &source, &spec])
            .env("GIT_SSH_COMMAND", ssh_command(&self.ssh))
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("Couldn't run git: {e}"))?;
        if !fetched.status.success() {
            let said = String::from_utf8_lossy(&fetched.stderr);
            let last = said
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("");
            return Err(format!(
                "Couldn't bring the changes from {}: {}",
                self.machine.name,
                last.trim()
            ));
        }
        Ok(cellix_review::Commit {
            hash: answer.commit,
            parents: vec![away.base.clone()],
            author: self.machine.name.clone(),
            time: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() as i64),
            summary,
            refs: Vec::new(),
            head: false,
            path: None,
        })
    }

    /// Stops the agent there, keeping nothing of it there to resume, and takes its
    /// conversation into `root` here, where it's started again on it.
    pub fn take(&self, away: &crate::hold::Away, root: &Path, size: (u16, u16)) -> Answer {
        let mut child = match self
            .batch(&["handoff", "take", &away.socket])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
        {
            Ok(child) => child,
            Err(e) => return Answer::failed(format!("Couldn't run ssh: {e}")),
        };
        let mut said = String::new();
        let mut errors = child.stderr.take();
        let reading = std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(errors) = errors.as_mut() {
                let _ = errors.read_to_string(&mut text);
            }
            text
        });
        let mut header = None;
        let mut out = child.stdout.take().map(BufReader::new);
        if let Some(out) = out.as_mut() {
            let mut line = String::new();
            while out
                .take(HEADER_LIMIT)
                .read_line(&mut line)
                .is_ok_and(|n| n > 0)
            {
                if let Some(json) = line.trim_end().strip_prefix(MARK) {
                    header = Some(json.to_string());
                    break;
                }
                said.push_str(&line);
                line.clear();
            }
        }
        let answer = match header.as_deref().map(serde_json::from_str::<Header>) {
            Some(Ok(mut header)) if header.version == VERSION => {
                header.size = size;
                match out.as_mut() {
                    Some(out) => receive_with(header, out, Some(root)),
                    None => Answer::failed("Nothing came back."),
                }
            }
            Some(_) => match header.as_deref().map(serde_json::from_str::<Answer>) {
                Some(Ok(answer)) => {
                    Answer::failed(format!("On {}: {}", self.machine.name, answer.error))
                }
                _ => Answer::failed("What came back wasn't an agent to start."),
            },
            None => {
                let code = child.wait().ok().and_then(|s| s.code());
                let errors = reading.join().unwrap_or_default();
                return Answer::failed(self.failure(code, &format!("{said}{errors}")));
            }
        };
        drop(out);
        let _ = child.wait();
        let _ = reading.join();
        answer
    }

    /// What a tab here runs to show the agent at `socket` there, reconnecting after a drop.
    pub fn attach_argv(&self, socket: &str) -> Vec<String> {
        let mut argv: Vec<String> = ["sh", "-c", RECONNECT, "cellix-remote"]
            .iter()
            .map(|w| w.to_string())
            .collect();
        argv.push(self.machine.name.clone());
        argv.push(self.ssh.display().to_string());
        argv.extend(
            [
                "-tt",
                "-o",
                "ServerAliveInterval=15",
                "-o",
                "ServerAliveCountMax=3",
                "-o",
                CONNECT_TIMEOUT,
            ]
            .iter()
            .map(|w| w.to_string()),
        );
        argv.push(self.machine.destination.clone());
        argv.push(Self::remote(&["attach", socket]));
        argv
    }
}

/// What git runs for SSH, so it goes the same way.
fn ssh_command(ssh: &Path) -> String {
    format!(
        "{} -o BatchMode=yes -o {CONNECT_TIMEOUT}",
        quote(&ssh.display().to_string())
    )
}

/// A name for a ref: letters, digits and dashes.
fn slug(name: &str) -> String {
    let slug: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    if slug.is_empty() {
        "machine".into()
    } else {
        slug
    }
}

/// `cellix handoff changes <folder> <base> <summary>`, on the machine the agent runs on: a
/// commit of the folder as it stands, whose parent is the checkpoint taken before the agent
/// began, kept under a ref of Cellix's own for the other machine to fetch.
pub fn changes_here(folder: &str, base: &str, summary: &str) -> Answer {
    let root = Path::new(folder);
    if !root.is_dir() {
        return Answer::failed(format!("There's no folder {folder} here any more."));
    }
    let spec = format!("{base}^{{commit}}");
    if base.is_empty() || git(root, &["cat-file", "-e", &spec]).is_none() {
        return Answer::failed("There's no record of how the folder stood before the agent began.");
    }
    let Some(now) = cellix_review::checkpoint(root, summary) else {
        return Answer::failed(format!("{folder} isn't a git repository here."));
    };
    let tree = format!("{}^{{tree}}", now.commit);
    let identity = [
        "-c",
        "user.name=Cellix",
        "-c",
        "user.email=cellix@localhost",
    ];
    let mut args = identity.to_vec();
    args.extend(["commit-tree", &tree, "-p", base, "-m", summary]);
    let Some(commit) = git(root, &args) else {
        return Answer::failed("The changes couldn't be put in a commit.");
    };
    let reference = "refs/cellix/away/latest";
    if git(root, &["update-ref", reference, &commit]).is_none() {
        return Answer::failed("The changes couldn't be kept.");
    }
    Answer {
        ok: true,
        commit,
        reference: reference.to_string(),
        folder: folder.to_string(),
        ..Answer::default()
    }
}

/// The conversation the agent at `socket` holds, as its hooks or Claude Code said.
fn conversation_at(socket: &Path, job: &crate::hold::Job) -> Option<(String, String)> {
    if let Some(word) = std::fs::read(socket.with_extension("agent"))
        .ok()
        .and_then(|b| serde_json::from_slice::<cellix_agent::hook::Resumable>(&b).ok())
    {
        return Some((word.session, word.transcript));
    }
    let kind = job.member.as_ref().map_or("", |m| m.kind.as_str());
    if kind != "claude" {
        return None;
    }
    let pid: u32 = std::fs::read_to_string(socket.with_extension("pid"))
        .ok()?
        .trim()
        .parse()
        .ok()?;
    let home = crate::transcript::claude_home()?;
    let mut sessions = crate::transcript::Sessions::default();
    sessions.refresh(&home, &[pid]);
    let found = sessions.get(pid)?;
    let transcript = found
        .transcript
        .as_ref()
        .map_or_else(String::new, |p| p.display().to_string());
    Some((found.session.clone(), transcript))
}

/// `cellix handoff take <socket>`, on the machine the agent runs on: stops it, and writes its
/// conversation out for the other machine to start it again on. Nothing is kept here to resume:
/// it has moved.
pub fn take_here(socket: &Path, out: &mut impl Write) -> io::Result<()> {
    let fail = |out: &mut dyn Write, why: String| -> io::Result<()> {
        writeln!(out, "{}", Answer::failed(why).line())
    };
    // Read on the person's own machine, where "here" is theirs: this one goes by its name.
    let here = crate::app::machine_name();
    let Some(job) = crate::hold::job_beside(socket) else {
        return fail(out, "That agent isn't running here any more.".into());
    };
    let program = job
        .member
        .as_ref()
        .map(|m| m.kind.clone())
        .or_else(|| crate::agents::program_of(&job.name).map(str::to_string))
        .unwrap_or_default();
    let Some((session, transcript)) = conversation_at(socket, &job) else {
        return fail(
            out,
            format!(
                "Cellix never learned which conversation {} holds here, so it can't move with it.",
                job.name
            ),
        );
    };
    if crate::agents::resume_args(&job.name, &session).is_none() {
        return fail(
            out,
            format!(
                "{} can't be told which conversation to pick up, so it can't move with it.",
                job.name
            ),
        );
    }
    let home = crate::settings::home().unwrap_or_default();
    let transcript = Some(PathBuf::from(&transcript))
        .filter(|p| p.is_file())
        .or_else(|| crate::transcript::find(&job.name, &session));
    let base = agent_home(&program, &home).unwrap_or_default();
    // One take of it at a time, from this machine or another, held until its conversation has
    // gone: two each stopped it, and each sent it (Codex's 68ef337a review, 4).
    #[cfg(unix)]
    let Some(_taking) = crate::hold::claim_move(socket) else {
        return fail(
            out,
            format!(
                "{} is already moving, so it stays on {here} and didn't move again.",
                job.name
            ),
        );
    };
    // It stops first, so what it last said is in the transcript that goes, and only once its
    // host says it ended, on the connection it was told on: one that only lets that go, as a
    // host does a viewer it drops, may still run (9502151b review, 3). One that couldn't be reached was
    // never told, and ran on here while it started again there (972979ce review, 4). What an
    // earlier Cellix left running stops only as the person closes its tab here.
    #[cfg(unix)]
    {
        let name = &job.name;
        let held = match crate::hold::Held::connect(socket) {
            Ok(held) => held,
            Err(e) => {
                return fail(
                    out,
                    format!(
                        "Cellix couldn't reach {name}'s host on {here} ({e}), so it goes on \
                         there and didn't move."
                    ),
                );
            }
        };
        if held.left_by_earlier() {
            return fail(
                out,
                format!(
                    "{name} was left running by an earlier Cellix, so only closing its tab on \
                     {here} stops it, and it can't move."
                ),
            );
        }
        let (gone, over) = std::sync::mpsc::channel();
        let (said, _taken) = std::sync::mpsc::channel::<Vec<u8>>();
        if let Err(e) = held.listen(said, move || {
            let _ = gone.send(());
        }) {
            return fail(
                out,
                format!("Cellix couldn't hear {name}'s host on {here} ({e}), so it didn't move."),
            );
        }
        held.kill();
        if over
            .recv_timeout(std::time::Duration::from_secs(10))
            .is_err()
        {
            return fail(
                out,
                format!(
                    "{name} didn't end on {here} when told to, so it may still run there, or \
                     end a moment later, and didn't move."
                ),
            );
        }
        if !held.program_ended() {
            return fail(
                out,
                format!(
                    "{name}'s host on {here} let Cellix go without saying it ended, so it may \
                     still run there and didn't move."
                ),
            );
        }
    }
    let carried = transcript
        .as_deref()
        .and_then(|t| carry(&program, t, &job.folder, &base))
        .unwrap_or_default();
    let (branch, commit) = branch_and_commit(&job.folder);
    let header = Header {
        version: VERSION,
        folder: shared_folder(&job.folder, Some(&home)),
        from_folder: job.folder.display().to_string(),
        from_machine: crate::app::machine_name(),
        branch,
        commit,
        program: program.clone(),
        name: job.name.clone(),
        resume: Some(session),
        files: carried.iter().map(|(c, _)| c.clone()).collect(),
        ..Header::default()
    };
    writeln!(out, "{MARK}{}", serde_json::to_string(&header)?)?;
    for (_, file) in carried {
        io::copy(&mut std::fs::File::open(file)?, out)?;
    }
    out.flush()
}

/// `cellix attach <socket>`: shows the program a host here holds in this terminal, and takes
/// what's typed in it, as a Cellix here would. A tab on another machine runs it over SSH. It
/// ends when the program does, or when its input closes, leaving the program running.
#[cfg(unix)]
pub fn attach(socket: &Path) -> i32 {
    use std::sync::mpsc;
    let Ok(held) = crate::hold::Held::connect(socket) else {
        eprintln!("That agent isn't running here any more.");
        return 1;
    };
    let raw = Raw::start();
    let (done, ended) = mpsc::channel::<i32>();
    let finished = done.clone();
    struct Out;
    impl crate::hold::Sink for Out {
        fn put(&self, bytes: Vec<u8>) -> bool {
            let mut out = io::stdout().lock();
            out.write_all(&bytes).and_then(|()| out.flush()).is_ok()
        }
    }
    if held
        .listen(Out, move || {
            let _ = finished.send(0);
        })
        .is_err()
    {
        return 1;
    }
    let mut last = None;
    pass_size(&held, terminal_size(), &mut last);
    let Ok(mut keys) = held.keys() else {
        return 1;
    };
    // A new size reaches the program as the terminal changes, on the connection that types: the
    // host takes two for two windows, and held one's size back for the other's (#259).
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(std::time::Duration::from_millis(200));
            pass_size(&held, terminal_size(), &mut last);
        }
    });
    std::thread::spawn(move || {
        let mut buffer = [0u8; 4096];
        let mut input = io::stdin().lock();
        while let Ok(read) = input.read(&mut buffer) {
            if read == 0 || keys.write_all(&buffer[..read]).is_err() {
                break;
            }
        }
        let _ = done.send(3);
    });
    let code = ended.recv().unwrap_or(1);
    drop(raw);
    code
}

/// A terminal's size in cells, then in pixels.
#[cfg(unix)]
type TerminalSize = ((u16, u16), (u16, u16));

/// Asks `held` for the size the terminal has `now`, unless that's the `last` it was asked for:
/// one that couldn't be queued isn't, so the next look asks again.
#[cfg(unix)]
fn pass_size(held: &crate::hold::Held, now: Option<TerminalSize>, last: &mut Option<TerminalSize>) {
    if now != *last
        && let Some((size, pixels)) = now
        && held.resize(size, pixels)
    {
        *last = now;
    }
}

/// The terminal's size, in cells and pixels, as the system has it.
#[cfg(unix)]
fn terminal_size() -> Option<TerminalSize> {
    // SAFETY: an all-zero winsize is a valid value of it, and TIOCGWINSZ writes only into it.
    let mut size: libc::winsize = unsafe { std::mem::zeroed() };
    let got = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut size) };
    (got == 0 && size.ws_col > 0)
        .then_some(((size.ws_col, size.ws_row), (size.ws_xpixel, size.ws_ypixel)))
}

/// The terminal set raw while it's attached, so every key goes to the program as it's typed,
/// and put back as it was.
#[cfg(unix)]
struct Raw(Option<libc::termios>);

#[cfg(unix)]
impl Raw {
    fn start() -> Self {
        // SAFETY: tcgetattr fills the termios it's given, and cfmakeraw only changes it.
        unsafe {
            let mut was: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(libc::STDIN_FILENO, &mut was) != 0 {
                return Self(None);
            }
            let mut raw = was;
            libc::cfmakeraw(&mut raw);
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &raw);
            Self(Some(was))
        }
    }
}

#[cfg(unix)]
impl Drop for Raw {
    fn drop(&mut self) {
        if let Some(was) = &self.0 {
            // SAFETY: puts back what tcgetattr read.
            unsafe {
                libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, was);
            }
        }
    }
}

/// The agents work can go to on another machine, by their programs: those whose command line
/// takes a first prompt and can resume a conversation it's told.
pub const MOVABLE: [&str; 3] = ["claude", "codex", "gemini"];

/// The program and name of the agent `word` names: its program (`codex`) or its name
/// (`Codex`), one of `MOVABLE`.
pub fn agent_named(word: &str) -> Option<(&'static str, &'static str)> {
    MOVABLE.iter().find_map(|&program| {
        let name = crate::agents::display_name(program);
        let named = word.eq_ignore_ascii_case(program)
            || word.eq_ignore_ascii_case(name)
            || crate::agents::tab_name(word) == name;
        named.then_some((program, name))
    })
}

/// A header for work done in `root` here, by `program`, with nothing yet to do.
pub fn header(root: &Path, home: Option<&Path>, program: &str, size: (u16, u16)) -> Header {
    let (branch, commit) = branch_and_commit(root);
    Header {
        version: VERSION,
        folder: shared_folder(root, home),
        from_folder: root.display().to_string(),
        from_machine: crate::app::machine_name(),
        branch,
        commit,
        program: program.to_string(),
        name: crate::agents::display_name(program).to_string(),
        size,
        ..Header::default()
    }
}

/// What the answer from `machine` comes to: started, refused, or, where it doesn't say for sure
/// that nothing started there, as an answer that never came (Codex's 0efc280e review, 6).
fn judged(machine: &str, answer: Answer) -> Result<Answer, Unsent> {
    let said = format!("On {machine}: {}", answer.error);
    if answer.ok {
        Ok(answer)
    } else if answer.none_started && !answer.may_run {
        Err(Unsent::Refused(said))
    } else {
        Err(Unsent::Lost(said))
    }
}

/// What a tab here keeps of an agent started there, from the answer that said it started.
pub fn away_of(link: &Link, program: &str, answer: &Answer) -> crate::hold::Away {
    crate::hold::Away {
        machine: link.machine.name.clone(),
        destination: link.machine.destination.clone(),
        folder: answer.folder.clone(),
        socket: answer.socket.clone(),
        base: answer.base.clone(),
        program: program.to_string(),
    }
}

/// What asks a Cellix here to show an agent running elsewhere, in a tab: `remote <json>`.
pub fn show_request(name: &str, away: &crate::hold::Away) -> String {
    let json = serde_json::json!({"name": name, "away": away});
    format!("remote {json}")
}

/// The plan approved last in `root`: the newest Cellix kept under `.cellix/plans`.
pub fn last_approved(root: &Path) -> Option<PathBuf> {
    let mut kept: Vec<PathBuf> = std::fs::read_dir(root.join(".cellix/plans"))
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
        .collect();
    kept.sort();
    kept.pop()
}

/// The program of the agent whose plan was the last one sent for review in `root`, as the
/// task log has it.
pub fn plan_author(root: &Path) -> Option<&'static str> {
    let events = cellix_review::tasks::load(root);
    events.iter().rev().find_map(|event| match event {
        cellix_review::tasks::Event::Plan { agent, .. } => {
            crate::agents::program_of(crate::agents::tab_name(agent))
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    /// A size asked for while too much waits to be sent is asked for again once there's room.
    #[test]
    #[cfg(unix)]
    fn a_size_the_queue_had_no_room_for_is_asked_for_again() {
        use std::io::{Read, Write};
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("1-1.sock");
        let host = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let held = crate::hold::Held::connect_as(&socket, None).unwrap();
        let (mut host, _) = host.accept().unwrap();
        // Nothing reads yet, so a paste of all the queue holds stays in it.
        let paste = vec![b'x'; crate::outbox::MOST - 5];
        held.keys().unwrap().write_all(&paste).unwrap();
        let now = Some(((90, 20), (900, 400)));
        let mut last = None;
        super::pass_size(&held, now, &mut last);
        assert_eq!(last, None, "it was taken for sent");
        let mut read = vec![0; paste.len() + 5];
        host.read_exact(&mut read).unwrap();
        // Read by the host, it leaves the queue a moment later.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while last.is_none() {
            assert!(std::time::Instant::now() < deadline, "never sent");
            super::pass_size(&held, now, &mut last);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        super::pass_size(&held, now, &mut last);
        drop(held);
        let mut rest = [0; 13];
        host.read_exact(&mut rest).unwrap();
        assert_eq!(rest, [b'r', 0, 0, 0, 8, 0, 90, 0, 20, 3, 132, 1, 144]);
    }

    /// A start whose host failed once its program may have run says so, as its own: the side
    /// that sent it then never takes it as refused (Codex's 68ef337a review, 3), nor an answer
    /// that doesn't say for sure that nothing started (Codex's 0efc280e review, 6).
    #[test]
    #[cfg(unix)]
    fn a_start_that_may_have_run_answers_so() {
        let may = super::Answer::not_started(
            "Codex",
            &crate::hold::launched_for_test("its host didn't start in 20 s"),
        );
        assert!(!may.ok && may.may_run, "{may:?}");
        assert!(
            may.error.starts_with("Codex couldn't start here"),
            "{may:?}"
        );
        let not = super::Answer::not_started("Codex", &std::io::Error::other("no such program"));
        assert!(!not.ok && !not.may_run, "{not:?}");
        // What the sender makes of each, and of a refusal from a Cellix from before either
        // word, which could start an agent and still answer that it didn't: that's taken as an
        // answer that never came, never as a refusal (Codex's 0efc280e review, 6).
        use super::{Answer, Unsent};
        let lost = |result: Result<Answer, Unsent>| matches!(result, Err(Unsent::Lost(_)));
        let refused = |result: Result<Answer, Unsent>| matches!(result, Err(Unsent::Refused(_)));
        assert!(lost(super::judged("Build box", may)));
        assert!(refused(super::judged("Build box", not)));
        let older: Answer =
            serde_json::from_str(r#"{"ok":false,"error":"Codex couldn't start here: timed out."}"#)
                .unwrap();
        assert!(
            lost(super::judged("Build box", older)),
            "an older Cellix's refusal was taken as sure"
        );
        let started: Answer = serde_json::from_str(r#"{"ok":true,"socket":"/s"}"#).unwrap();
        assert!(super::judged("Build box", started).is_ok());
    }

    /// The far side of Move to This Machine sends the conversation only once its agent is seen
    /// to end there: one whose host couldn't be reached went on all the same, and ran on there
    /// while it started again here (972979ce review, 4).
    #[test]
    #[cfg(unix)]
    fn an_agent_taken_from_here_goes_only_once_it_has_ended_here() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("held");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
        let notes = serde_json::json!({
            "name": "Codex", "argv": ["codex"], "env": [], "folder": dir.path(),
            "size": [80, 24], "pixels": [0, 0], "member": null,
            "id": "0123456789abcdef0123456789abcdef",
        });
        std::fs::write(folder.join("1-1.json"), notes.to_string()).unwrap();
        let word = serde_json::json!({"agent": "Codex", "session": "abc-123"});
        std::fs::write(folder.join("1-1.agent"), word.to_string()).unwrap();
        // No host there to tell.
        let mut out = Vec::new();
        super::take_here(&folder.join("1-1.sock"), &mut out).unwrap();
        let said = String::from_utf8_lossy(&out);
        assert!(
            said.contains("\"ok\":false") && said.contains("didn't move"),
            "its conversation went though it ran on here: {said}"
        );

        // A host that ends as it's told, saying its program ended where `said`, or only lets
        // this connection go, as a host that dropped its viewer (9502151b review, 3).
        let host = |said: bool| {
            use std::io::{Read, Write};
            let _ = std::fs::remove_file(folder.join("1-1.sock"));
            let listener = std::os::unix::net::UnixListener::bind(folder.join("1-1.sock")).unwrap();
            std::thread::spawn(move || {
                for mut stream in listener.incoming().flatten() {
                    std::thread::spawn(move || {
                        let token = b"0123456789abcdef0123456789abcdef";
                        let mut frame = vec![b'n', 0, 0, 0, token.len() as u8];
                        frame.extend(token);
                        let _ = stream.write_all(&frame);
                        let (mut heard, mut buffer) = (Vec::<u8>::new(), [0; 256]);
                        while let Ok(read) = stream.read(&mut buffer) {
                            if read == 0 {
                                return;
                            }
                            heard.extend(&buffer[..read]);
                            if heard.windows(5).any(|f| f == b"k\0\0\0\0") {
                                if said {
                                    let _ = stream.write_all(&[b'x', 0, 0, 0, 0]);
                                }
                                return;
                            }
                        }
                    });
                }
            });
        };
        host(false);
        let mut out = Vec::new();
        super::take_here(&folder.join("1-1.sock"), &mut out).unwrap();
        let said = String::from_utf8_lossy(&out);
        assert!(
            said.contains("\"ok\":false") && said.contains("may still run"),
            "its conversation went though only its connection went: {said}"
        );
        host(true);
        // Another take of it under way: this one stops nothing and sends nothing. Both
        // stopped it before, and both sent its conversation (Codex's 68ef337a review, 4).
        let first = crate::hold::claim_move(&folder.join("1-1.sock")).expect("the first take");
        let mut out = Vec::new();
        super::take_here(&folder.join("1-1.sock"), &mut out).unwrap();
        let said = String::from_utf8_lossy(&out);
        assert!(
            said.contains("\"ok\":false") && said.contains("already moving"),
            "two takes of one agent went on at once: {said}"
        );
        // Read on the person's own machine, its words name this one, not "here" (#137, B).
        let here = crate::app::machine_name();
        assert!(
            said.contains(&format!("stays on {here}")),
            "the words don't say which machine: {said}"
        );
        drop(first);
        let mut out = Vec::new();
        super::take_here(&folder.join("1-1.sock"), &mut out).unwrap();
        let said = String::from_utf8_lossy(&out);
        assert!(
            !said.contains("\"ok\":false"),
            "it didn't go though its end was said: {said}"
        );
    }

    use super::*;

    #[test]
    fn hosts_come_from_the_ssh_configuration_without_patterns() {
        let config = "Host build-box\n  HostName 10.0.0.2\nHost *.internal gpu !bad\n\
                      host=laptop\n# Host commented\nMatch all\n";
        assert_eq!(ssh_hosts(config), ["build-box", "gpu", "laptop"]);
    }

    #[test]
    fn a_machine_is_found_by_name_or_taken_as_ssh_would() {
        let known = vec![Machine {
            name: "Build box".into(),
            destination: "dev@build".into(),
        }];
        assert_eq!(
            find_machine("build box", &known).unwrap().destination,
            "dev@build"
        );
        assert_eq!(find_machine("me@other", &known).unwrap().name, "me@other");
        assert!(find_machine("-oProxyCommand=x", &known).is_err());
        assert!(find_machine("two words", &known).is_err());
    }

    #[test]
    fn desktops_ssh_machines_come_first_with_their_saved_account() {
        let home = tempfile::tempdir().unwrap();
        let config = home.path().join("config");
        let var = |name: &str| (name == "XDG_CONFIG_HOME").then(|| config.display().to_string());
        let folder = desktop_folder(home.path(), &var);
        std::fs::create_dir_all(folder.join("logins")).unwrap();
        let library = serde_json::json!({"machines": [
            {"kind": "Ssh", "host": "build", "name": "Build box"},
            {"kind": "Vitrine", "host": "vm", "name": "VM"},
        ]});
        std::fs::write(folder.join("desktop.json"), library.to_string()).unwrap();
        #[cfg(unix)]
        {
            use sha2::{Digest, Sha256};
            let marker = format!("{:x}", Sha256::digest(b"ssh://build"));
            std::fs::write(folder.join("logins").join(marker), "dev").unwrap();
        }
        std::fs::create_dir_all(home.path().join(".ssh")).unwrap();
        std::fs::write(home.path().join(".ssh/config"), "Host build gpu\n").unwrap();
        let found = machines(home.path(), &var);
        let names: Vec<&str> = found.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["Build box", "gpu"]);
        if cfg!(unix) {
            assert_eq!(found[0].destination, "dev@build");
        }
    }

    #[test]
    fn a_folder_under_home_is_named_from_home() {
        let home = Path::new("/home/me");
        assert_eq!(
            shared_folder(Path::new("/home/me/dev/x"), Some(home)),
            "~/dev/x"
        );
        assert_eq!(shared_folder(Path::new("/srv/x"), Some(home)), "/srv/x");
        assert_eq!(
            folder_here("~/dev/x", Some(Path::new("/Users/me"))),
            Some(PathBuf::from("/Users/me/dev/x"))
        );
        assert_eq!(folder_here("dev/x", Some(home)), None);
    }

    #[test]
    fn a_transcript_names_the_project_as_it_is_named_here() {
        let text = br#"{"cwd":"/Users/me/dev/x","n":1}
{"cwd":"/Users/me/dev/x/sub","hash":"abc"}
"#;
        let swaps = vec![
            (b"/Users/me/dev/x".to_vec(), b"/home/me/dev/x".to_vec()),
            (b"abc".to_vec(), b"def".to_vec()),
        ];
        // Read a few bytes at a time, so swaps fall across what's read.
        struct Slow<'a>(&'a [u8]);
        impl Read for Slow<'_> {
            fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
                let n = self.0.len().min(into.len()).min(3);
                into[..n].copy_from_slice(&self.0[..n]);
                self.0 = &self.0[n..];
                Ok(n)
            }
        }
        let mut out = Vec::new();
        let mut from = Slow(text);
        copy_swapping(&mut from, &mut out, text.len() as u64, &swaps).unwrap();
        let out = String::from_utf8(out).unwrap();
        assert_eq!(
            out,
            "{\"cwd\":\"/home/me/dev/x\",\"n\":1}\n{\"cwd\":\"/home/me/dev/x/sub\",\"hash\":\"def\"}\n"
        );
        // A short stream says so rather than leave half a transcript.
        let mut short = Slow(b"abc");
        assert!(copy_swapping(&mut short, &mut Vec::new(), 10, &swaps).is_err());
    }

    #[test]
    fn what_carries_a_claude_conversation_names_its_project_folder_by_placeholder() {
        let home = tempfile::tempdir().unwrap();
        let base = home.path().join(".claude");
        let folder = Path::new("/Users/me/dev/x");
        let project = crate::transcript::project_folder("/Users/me/dev/x");
        let dir = base.join("projects").join(&project);
        std::fs::create_dir_all(dir.join("s1/subagents")).unwrap();
        std::fs::write(dir.join("s1.jsonl"), "{}\n").unwrap();
        std::fs::write(dir.join("s1/subagents/agent-a.jsonl"), "{}\n").unwrap();
        let carried = carry("claude", &dir.join("s1.jsonl"), folder, &base).unwrap();
        assert!(carry("claude", Path::new("/elsewhere/s1.jsonl"), folder, &base).is_none());
        let paths: Vec<&str> = carried.iter().map(|(c, _)| c.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "projects/{project}/s1.jsonl",
                "projects/{project}/s1/subagents/agent-a.jsonl"
            ]
        );
        assert!(carried.iter().all(|(c, _)| c.len == 3));
    }

    #[test]
    fn a_tab_reaches_the_agent_through_ssh_and_tries_again_after_a_drop() {
        let link = Link::new(Machine {
            name: "box".into(),
            destination: "me@box".into(),
        });
        let argv = link.attach_argv("/home/me/.cache/cellix/sessions/1/2.sock");
        assert_eq!(&argv[..2], ["sh", "-c"]);
        assert!(argv[2].contains("255"), "{}", argv[2]);
        assert_eq!(argv[4], "box");
        assert!(argv.contains(&"-tt".to_string()));
        assert_eq!(argv[argv.len() - 2], "me@box");
        let remote = argv.last().unwrap();
        assert!(remote.ends_with("cellix 'attach' '/home/me/.cache/cellix/sessions/1/2.sock'"));
        assert!(!FIND_CELLIX.contains('\''), "it goes inside single quotes");
    }

    /// A conversation that comes with an agent is the person's alone to read where it's kept
    /// here, under the usual umask (0.40.1).
    #[cfg(unix)]
    #[test]
    fn a_conversation_that_comes_with_an_agent_is_the_persons_alone() {
        use std::os::unix::fs::PermissionsExt;
        // SAFETY: umask only sets this process's mask.
        unsafe { libc::umask(0o022) };
        let home = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        crate::settings::TEST_HOME.with(|at| *at.borrow_mut() = Some(home.path().to_owned()));
        let header = Header {
            version: VERSION,
            name: "Claude Code".into(),
            program: "git".into(),
            files: vec![Carried {
                under: "gemini".into(),
                path: "tmp/x/talk.jsonl".into(),
                len: 5,
            }],
            ..Header::default()
        };
        let answer = receive_with(header, &mut &b"apple"[..], Some(project.path()));
        crate::settings::TEST_HOME.with(|at| *at.borrow_mut() = None);
        assert!(answer.ok, "{answer:?}");
        let mut found = vec![home.path().to_owned()];
        let mut talk = None;
        while let Some(at) = found.pop() {
            for entry in std::fs::read_dir(at).unwrap().flatten() {
                match entry.path() {
                    path if path.is_dir() => found.push(path),
                    path => talk = Some(path),
                }
            }
        }
        let talk = talk.expect("the conversation");
        assert_eq!(std::fs::read(&talk).unwrap(), b"apple");
        let mode = std::fs::metadata(&talk).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
