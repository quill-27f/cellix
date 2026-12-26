//! `cellix hook <kind>`: what Claude Code's hooks call. Nothing here may disturb the agent,
//! so with no Cellix running every kind quietly does nothing but keep its checkpoints.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use cellix_review::tasks::{self, Event};
use cellix_review::{Comment, Saved, Thread, threads};
use serde_json::{Value, json};

use crate::{AgentEvent, AgentState, TestRun, request, socket_path};

/// Longest test output kept, from the end, where failures are.
const MAX_OUTPUT: usize = 20_000;
/// The most to-dos one `TodoWrite` may put in the list: a pasted list of thousands is cut,
/// not written whole.
const MAX_TODOS: usize = 200;
const LABEL_LENGTH: usize = 60;
/// The most of a prompt's first line a tab's tip shows as its name.
const ASKED_LENGTH: usize = 120;
/// Where `handle_for` leaves the agent's name in a hook's input.
const AGENT_KEY: &str = "cellix_agent";
/// Set by Cellix's session host to its socket, for a program it holds.
pub const HELD_VAR: &str = "CELLIX_HELD";
/// Set on an agent's command line that Cellix runs to answer a side question (Ask). Every hook
/// does nothing under it: the question mustn't collect the comments that wait, take a
/// checkpoint, log a turn, or show up as an agent working here.
pub const SIDE_QUESTION_VAR: &str = "CELLIX_SIDE_QUESTION";

/// Whether this process runs for a side question, by `SIDE_QUESTION_VAR`.
pub fn side_question() -> bool {
    std::env::var_os(SIDE_QUESTION_VAR).is_some_and(|v| !v.is_empty())
}

/// Whether this process runs inside Cellix, in a session it holds: its side pane's agents
/// and terminals carry the host's socket.
pub fn held() -> bool {
    std::env::var_os(HELD_VAR).is_some_and(|v| !v.is_empty())
}

/// How to resume an agent held by Cellix, left by its hooks beside the host's socket so it
/// outlives the host, as when the machine restarts.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Resumable {
    /// The agent, as Cellix names it: "Claude Code", "Codex".
    pub agent: String,
    /// The agent's own session id.
    pub session: String,
    /// Where the agent keeps the session's transcript, when its hook says.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub transcript: String,
}

/// Leaves word beside `held`, the host's socket, of the agent session running there.
/// Unchanged word isn't written again.
pub fn remember(held: &Path, agent: &str, session: &str, transcript: &str) {
    if session.is_empty() || !held.extension().is_some_and(|e| e == "sock") {
        return;
    }
    let word = Resumable {
        agent: agent.to_string(),
        session: session.to_string(),
        transcript: transcript.to_string(),
    };
    let path = held.with_extension("agent");
    let known = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Resumable>(&bytes).ok());
    if known.as_ref() == Some(&word) {
        return;
    }
    if let Ok(json) = serde_json::to_vec(&word) {
        let _ = crate::ide::write_private(&path, &json);
    }
}
/// What an agent reports while its plan is with the reviewer.
pub const PLAN_WAITING: &str = "Plan waiting for review";
/// Word that one of an agent's helpers ended, which answers whatever it was asking.
pub const HELPER_ENDED: &str = "Helper ended";
/// What an agent says while its context is compacted as it filled.
pub const COMPACTING: &str = "Compacting its context";
/// What an agent says while it compacts its context because it was asked to (`/compact`).
pub const COMPACTING_ASKED: &str = "Compacting its context, as asked";
/// How long the prompt hook waits for the log.
const LOG_WAIT: Duration = Duration::from_secs(1);
/// How long a hook waits for git to say where the project's top is.
const TOP_WAIT: Duration = Duration::from_secs(2);

/// Commands whose results belong beside the diff.
const TEST_COMMANDS: [&str; 13] = [
    "cargo test",
    "cargo nextest",
    "pytest",
    "npm test",
    "npm run test",
    "pnpm test",
    "yarn test",
    "vitest",
    "jest",
    "go test",
    "rspec",
    "make test",
    "harness/x",
];

pub fn is_test_command(command: &str) -> bool {
    test_part(command).is_some()
}

/// The part of a command that runs tests, such as `cargo test -p x` out of
/// `cd crate && cargo test -p x`: a part, between `;`, `&&`, `||`, `|` and new lines, that starts
/// with one of `TEST_COMMANDS` once its `VAR=value` settings and an `env`, `time` or `exec` before
/// it are passed over. A command that only holds one of their words somewhere, in a path, a
/// pattern or a word such as "digest", runs no tests: an agent's build whose last `grep` found
/// nothing was taken for a failed test run, and said the person was needed (the person, 11
/// December 2026).
pub fn test_part(command: &str) -> Option<String> {
    command.split(['\n', ';', '&', '|']).find_map(|part| {
        let words: Vec<&str> = part
            .split_whitespace()
            .skip_while(|word| setting(word) || matches!(*word, "env" | "time" | "exec"))
            .collect();
        let first = words.first()?;
        let first = first.strip_prefix("./").unwrap_or(first);
        let line = std::iter::once(first)
            .chain(words.iter().skip(1).copied())
            .collect::<Vec<&str>>()
            .join(" ");
        let runs = TEST_COMMANDS
            .iter()
            .any(|test| line == *test || line.starts_with(&format!("{test} ")));
        runs.then_some(line)
    })
}

/// The test program a command runs, as one of `TEST_COMMANDS` names it ("cargo test"), to
/// say a run in words rather than repeat its whole command.
pub fn test_program(command: &str) -> Option<&'static str> {
    let part = test_part(command)?;
    TEST_COMMANDS
        .iter()
        .find(|test| part == **test || part.starts_with(&format!("{test} ")))
        .copied()
}

/// Whether a word sets a variable for the command after it, as `S=~/scratch` or `RUST_LOG=1`.
fn setting(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// The folders a Cellix for this session might be serving, most specific first.
fn roots(input: &Value) -> Vec<PathBuf> {
    let cwd = input["cwd"]
        .as_str()
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_default();
    let cwd = dunce::canonicalize(&cwd).unwrap_or(cwd);
    let top = cellix_review::top_within(&cwd, TOP_WAIT);
    folders(cwd, top)
}

/// The folders a Cellix for `folder` might be serving: it, then its repository's root.
pub fn workspaces(folder: &std::path::Path) -> Vec<PathBuf> {
    let cwd = dunce::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    let top = Command::new("git")
        .arg("-C")
        .arg(&cwd)
        .args(["rev-parse", "--show-toplevel"])
        .output();
    let top = top
        .ok()
        .filter(|output| output.status.success())
        .map(|output| PathBuf::from(String::from_utf8_lossy(&output.stdout).trim()));
    folders(cwd, top)
}

/// The folder an agent works in, then its repository's `top` where that's known.
fn folders(cwd: PathBuf, top: Option<PathBuf>) -> Vec<PathBuf> {
    let mut roots = vec![cwd];
    if let Some(top) = top {
        // git on Windows writes `C:/x`, and the socket is found by the path as Cellix has it.
        let top = if cfg!(windows) {
            dunce::canonicalize(&top).unwrap_or(top)
        } else {
            top
        };
        roots.push(top);
    }
    roots
}

/// The folders a Cellix for `folder` might be serving, to reach it: as `workspaces`, then,
/// from a linked worktree, its main checkout, which the Cellix that has the project open
/// serves. In a worktree both of `workspaces` are the worktree itself, so `cellix agent send`
/// from one said no Cellix had the folder, and an agent started there (`cellix agent run
/// --cwd`) was never heard to be ready (to-do #124). What's logged stays where `workspaces`
/// and `project_root` put it.
pub fn sockets(folder: &std::path::Path) -> Vec<PathBuf> {
    let mut roots = workspaces(folder);
    if let Some(main) = main_of(&roots)
        && !roots.contains(&main)
    {
        roots.push(main);
    }
    roots
}

/// The main checkout of the repository the last of `roots` is in, as Cellix has its path.
fn main_of(roots: &[PathBuf]) -> Option<PathBuf> {
    let main = cellix_review::main_checkout(roots.last()?)?;
    Some(dunce::canonicalize(&main).unwrap_or(main))
}

/// The workspace an agent in a worktree of its own belongs to: set by the Cellix that started it
/// there, whose socket serves the project's folder and not the worktree's. Its hooks still log
/// in the worktree, where its turns are; only what they tell Cellix goes to the workspace.
pub const WORKSPACE_VAR: &str = "CELLIX_WORKSPACE";

fn ask(roots: &[PathBuf], line: &str) -> Option<String> {
    let workspace = std::env::var_os(WORKSPACE_VAR).map(PathBuf::from);
    let workspace = workspace.filter(|w| w.is_absolute() && !roots.contains(w));
    // From a linked worktree, the Cellix with the project open serves its main checkout:
    // asked last, and looked for only when the others don't answer (to-do #124).
    let main = std::iter::once_with(|| main_of(roots).filter(|m| !roots.contains(m))).flatten();
    (roots.iter().cloned().chain(workspace).chain(main)).find_map(|root| request(&root, line).ok())
}

/// The agent's own id for the session a hook is about.
fn session_of(input: &Value) -> String {
    input["session_id"].as_str().unwrap_or("").to_string()
}

/// The agent a hook came from, as Cellix names it.
fn agent_of(input: &Value) -> String {
    input[AGENT_KEY]
        .as_str()
        .unwrap_or("Claude Code")
        .to_string()
}

/// Where the project's log is: the folder with the live socket, or else the top of its
/// repository, or else the folder itself when it is a repository. Outside both, as in a home
/// folder, nothing is logged. The hooks, `cellix todo` and the app read and write one file,
/// `.cellix/todos.jsonl`, found by this rule; the app's own folder serves its socket, so the
/// two agree, and an agent working elsewhere in the repository writes at its top unless a
/// Cellix serves the folder it is in.
pub fn project_root(roots: &[PathBuf]) -> Option<PathBuf> {
    roots
        .iter()
        .find(|r| socket_path(r).exists())
        .or_else(|| roots.get(1))
        .or_else(|| roots.first().filter(|r| r.join(".git").exists()))
        .cloned()
}

/// The files a tool call that changes files changed, as it names them: Claude Code's Edit,
/// MultiEdit, Write and NotebookEdit, Gemini's `write_file` and `replace`, and the files a
/// patch (Codex's `apply_patch`) adds, updates or deletes. None for a call that only reads.
fn changed_files(input: &Value) -> Vec<String> {
    let tool = input["tool_name"].as_str().unwrap_or("");
    let args = &input["tool_input"];
    let writes = [
        "Edit",
        "MultiEdit",
        "Write",
        "NotebookEdit",
        "write_file",
        "replace",
        "edit_file",
        "create",
        "str_replace",
        "fs_write",
    ];
    if writes.contains(&tool) {
        return ["file_path", "path", "notebook_path", "absolute_path"]
            .iter()
            .find_map(|key| args[*key].as_str())
            .filter(|path| !path.is_empty())
            .map(|path| vec![path.to_string()])
            .unwrap_or_default();
    }
    // A patch says its files in its own words: `*** Update File: src/a.rs`.
    // Codex gives the command as its words, the patch the last of them.
    let words = args["command"].as_array().map(|words| {
        let words = words.iter().filter_map(Value::as_str);
        words.collect::<Vec<_>>().join("\n")
    });
    let patch = args["patch"]
        .as_str()
        .or_else(|| args["input"].as_str())
        .or_else(|| args["command"].as_str())
        .or(words.as_deref())
        .or_else(|| args.as_str())
        .unwrap_or("");
    if tool != "apply_patch" && !patch.contains("*** Begin Patch") {
        return Vec::new();
    }
    patch
        .lines()
        .filter_map(|line| {
            [
                "*** Add File: ",
                "*** Update File: ",
                "*** Delete File: ",
                "*** Move to: ",
            ]
            .iter()
            .find_map(|lead| line.trim().strip_prefix(lead))
        })
        .map(|path| path.trim().to_string())
        .filter(|path| !path.is_empty())
        .collect()
}

/// Whether a command makes a commit: a part of it that runs `git … commit`.
fn commits(command: &str) -> bool {
    command.split(['\n', ';', '|', '&']).any(|part| {
        let words: Vec<&str> = part.split_whitespace().collect();
        let Some(at) = words
            .iter()
            .position(|w| *w == "git" || w.ends_with("/git"))
        else {
            return false;
        };
        // Its subcommand: the first word after git's own options and their values.
        let mut rest = words[at + 1..].iter();
        while let Some(word) = rest.next() {
            if matches!(*word, "-c" | "-C" | "--git-dir" | "--work-tree") {
                rest.next();
            } else if !word.starts_with('-') {
                return *word == "commit";
            }
        }
        false
    })
}

/// Logs for the audit trail what a tool call that worked changed: the files, as the project
/// names them, or the commit a `git commit` made, with the agent and the name Cellix knows it
/// by (to-do 29). Never in the agent's way.
fn log_change(roots: &[PathBuf], input: &Value) {
    let Some(root) = project_root(roots) else {
        return;
    };
    let command = input["tool_input"]["command"].as_str().unwrap_or("");
    let commit = commits(command)
        .then(|| cellix_review::head(&root))
        .flatten();
    let files: Vec<String> = changed_files(input)
        .into_iter()
        .map(|file| {
            let path = Path::new(&file);
            let cwd = input["cwd"].as_str().map(PathBuf::from);
            let whole = match &cwd {
                Some(cwd) if path.is_relative() => cwd.join(path),
                _ => path.to_path_buf(),
            };
            let whole = whole.canonicalize().unwrap_or(whole);
            let root = root.canonicalize().unwrap_or_else(|_| root.clone());
            whole
                .strip_prefix(&root)
                .map_or(file.clone(), |p| p.to_string_lossy().into_owned())
        })
        .collect();
    if files.is_empty() && commit.is_none() {
        return;
    }
    log(
        roots,
        &Event::Change {
            at: tasks::now(),
            session: session_of(input),
            agent: agent_of(input),
            name: std::env::var(crate::team::NAME_VAR).unwrap_or_default(),
            files,
            commit,
        },
    );
}

/// Adds to the task log of the project the hook is about. Never in the agent's way.
fn log(roots: &[PathBuf], event: &Event) {
    if let Some(root) = project_root(roots) {
        let _ = tasks::record(&root, event);
    }
}

fn tell(roots: &[PathBuf], input: &Value, state: AgentState, detail: &str) {
    tell_asked(roots, input, state, detail, String::new(), None);
}

/// `tell`, about the one worker the hook fired in: the agent itself, or a helper it started.
fn tell_by(roots: &[PathBuf], input: &Value, state: AgentState, detail: &str) {
    tell_asked(
        roots,
        input,
        state,
        detail,
        String::new(),
        Some(worker_of(input)),
    );
}

/// Which of the agent's workers a hook fired in: Claude Code names a subagent by its
/// `agent_id`, and the agent itself goes by `""`.
fn worker_of(input: &Value) -> String {
    input["agent_id"].as_str().unwrap_or("").to_string()
}

/// `tell`, with what the person asked: the prompt's words a tab can be named by.
fn tell_asked(
    roots: &[PathBuf],
    input: &Value,
    state: AgentState,
    detail: &str,
    asked: String,
    by: Option<String>,
) {
    let event = AgentEvent {
        session: session_of(input),
        agent: agent_of(input),
        state,
        detail: detail.to_string(),
        folder: roots
            .first()
            .map(|r| r.display().to_string())
            .unwrap_or_default(),
        pid: agent_pid(),
        transcript: input["transcript_path"].as_str().unwrap_or("").to_string(),
        // The session Cellix started it in, so its news is told from another agent's of the
        // same kind. Cellix checks it against the session's own process.
        name: std::env::var(crate::team::NAME_VAR).unwrap_or_default(),
        prompt: asked,
        by,
    };
    if let Ok(json) = serde_json::to_string(&event) {
        ask(roots, &format!("event {json}"));
    }
}

/// The agent this hook runs for. An agent runs a hook's command through a shell, which waits
/// while `cellix` runs, so the agent is the shell's parent; run directly, it's this one's.
#[cfg(unix)]
fn agent_pid() -> Option<u32> {
    let parent = std::os::unix::process::parent_id();
    let (above, name) = process_of(parent)?;
    let shell = ["sh", "bash", "zsh", "dash", "fish", "ksh"];
    let name = name
        .rsplit('/')
        .next()
        .unwrap_or(&name)
        .trim_start_matches('-');
    Some(if shell.contains(&name) { above } else { parent })
}

#[cfg(not(unix))]
fn agent_pid() -> Option<u32> {
    None
}

/// Whether this hook's agent is the program held at `held`, and not an agent that program
/// ran, as Claude Code running `codex exec` or `claude -p` through its shell: that one inherits
/// where it's held too, and would leave its own session to resume in place of the tab's.
fn is_held_program(held: &Path) -> bool {
    let child = std::fs::read_to_string(held.with_extension("pid"))
        .ok()
        .and_then(|text| text.trim().parse().ok());
    #[cfg(unix)]
    let parent_of = |pid| process_of(pid).map(|(parent, _)| parent);
    #[cfg(not(unix))]
    let parent_of = |_| None;
    held_program(child, agent_pid(), parent_of)
}

/// `is_held_program`, given the held program's process, the hook's agent's, and how to find a
/// process's parent. The agent is the program, or run by it directly, as through a login
/// shell; one with a shell between them was started by the program's own agent. Without the
/// numbers to tell, as from an older host, it's taken to be the program.
fn held_program(
    child: Option<u32>,
    agent: Option<u32>,
    parent_of: impl Fn(u32) -> Option<u32>,
) -> bool {
    let (Some(child), Some(agent)) = (child, agent) else {
        return true;
    };
    agent == child || parent_of(agent) == Some(child)
}

/// A process's parent and its command's name: from `/proc` where there is one, else `ps`.
#[cfg(unix)]
fn process_of(pid: u32) -> Option<(u32, String)> {
    if let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        // `pid (name) state ppid ...`, and the name can hold spaces and brackets.
        let (head, rest) = stat.rsplit_once(')')?;
        let name = head.split_once('(')?.1.to_string();
        let ppid = rest.split_whitespace().nth(1)?.parse().ok()?;
        return Some((ppid, name));
    }
    let output = Command::new("ps")
        .args(["-o", "ppid=,comm=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let (ppid, name) = text.trim().split_once(char::is_whitespace)?;
    Some((ppid.trim().parse().ok()?, name.trim().to_string()))
}

/// Whether a notification asks the person for something. Claude Code also sends one when it
/// has sat idle after a turn ("waiting for your input"), on signing in, and when a question
/// was answered (`elicitation_complete`, `elicitation_response`), and those ask for nothing.
/// Its `notification_type` says which, as Gemini's does; without it, from older versions, the
/// words do.
fn asks(input: &Value) -> bool {
    match input["notification_type"].as_str() {
        Some(kind) => {
            let kind = kind.to_lowercase();
            kind.contains("permission")
                || kind == "agent_needs_input"
                || (kind.starts_with("elicitation") && kind.ends_with("dialog"))
        }
        None => {
            let message = input["message"].as_str().unwrap_or("").to_lowercase();
            !message.contains("waiting for your input")
        }
    }
}

/// Whether a notification says the agent is waiting with nothing to do: after a turn, and
/// after one was interrupted, when no Stop comes. Copilot CLI says `agent_idle`.
fn idles(input: &Value) -> bool {
    matches!(
        input["notification_type"].as_str(),
        Some("idle_prompt" | "agent_completed" | "agent_idle")
    )
}

/// Agents whose prompt hook can hand the agent more to read, which is how comments reach an
/// agent working outside the side pane. The others' comments wait for one that can.
fn takes_context(agent: &str) -> bool {
    matches!(agent, "Claude Code" | "Codex" | "Gemini")
}

/// Brings what other agents send to the names Claude Code gives: Cursor calls the session
/// `conversation_id` past its start and gives its workspace's folders rather than the one it's
/// in; Copilot CLI's own names are camelCase; what a tool said comes as `tool_result` or
/// `tool_output`. What's there already is left as it is.
fn as_claude_says(input: &mut Value) {
    let first = |input: &Value, keys: &[&str]| {
        keys.iter()
            .find_map(|key| input[*key].as_str().filter(|v| !v.is_empty()))
            .map(str::to_string)
    };
    if input["session_id"].as_str().is_none_or(str::is_empty)
        && let Some(id) = first(input, &["conversation_id", "sessionId"])
    {
        input["session_id"] = json!(id);
    }
    if input["cwd"].as_str().is_none_or(str::is_empty)
        && let Some(folder) = input["workspace_roots"][0].as_str().map(str::to_string)
    {
        input["cwd"] = json!(folder);
    }
    if input["transcript_path"].as_str().is_none_or(str::is_empty)
        && let Some(path) = first(input, &["transcriptPath"])
    {
        input["transcript_path"] = json!(path);
    }
    if input["tool_response"].is_null() {
        let said = ["tool_result", "toolResult", "tool_output"]
            .iter()
            .map(|key| &input[*key])
            .find(|value| !value.is_null())
            .cloned();
        if let Some(said) = said {
            input["tool_response"] = said;
        }
    }
    if input["tool_input"].is_null() && !input["toolArgs"].is_null() {
        input["tool_input"] = input["toolArgs"].clone();
    }
}

/// Why a turn stopped on an error, in a word for the agent's tile.
fn failure_words(input: &Value) -> String {
    let reason = ["error_type", "error", "reason", "message"]
        .iter()
        .find_map(|field| input[*field].as_str().filter(|s| !s.is_empty()));
    match reason {
        Some(reason) => format!("Stopped: {}", reason.replace('_', " ")),
        None => "Stopped on an error".to_string(),
    }
}

/// What a request says: its own words, or for Codex and Kiro CLI, which ask through a
/// permission hook with none, the command it wants to run, or else the tool and what it's on.
fn request_words(input: &Value, agent: &str) -> String {
    // Claude Code's question: what it asks first.
    if let Some(question) = input["tool_input"]["questions"][0]["question"]
        .as_str()
        .filter(|q| !q.is_empty())
    {
        return format!("{agent} asks: {question}");
    }
    if let Some(message) = input["message"].as_str().filter(|m| !m.is_empty()) {
        return message.to_string();
    }
    if let Some(command) = input["tool_input"]["command"].as_str() {
        return format!("{agent} asks to run {command}");
    }
    let tool = input["tool_name"].as_str().filter(|t| !t.is_empty());
    // Kiro CLI says what a call is on in its permission: the paths it touches.
    let on = ["path", "file_path"]
        .iter()
        .find_map(|key| input["tool_input"][*key].as_str())
        .or_else(|| input["permission"]["paths"][0].as_str())
        .filter(|on| !on.is_empty());
    match (tool, on) {
        (Some(tool), Some(on)) => format!("{agent} asks to use {tool} on {on}"),
        (Some(tool), None) => format!("{agent} asks to use {tool}"),
        _ => "Needs your attention".to_string(),
    }
}

/// Whether a notification's words only say that the agent asks, not what: Claude Code's
/// "Claude needs your permission to use Bash" names the tool and not the command, and older
/// ones say no more than "Claude needs your permission".
fn says_only_that_it_asks(words: &str) -> bool {
    let words = words.to_lowercase();
    let vague = words.contains("needs your permission") || words.contains("needs your attention");
    vague && !words.contains(" to run ") && !words.contains(" on ")
}

/// How much of a transcript's end is read for the call an agent waits on: its last lines.
const PENDING_TAIL: u64 = 512 * 1024;

/// The call the agent waits on the person's leave for, from the end of its transcript, as a
/// hook's `tool_name` and `tool_input` would give it: the last tool call that no result
/// follows. The notification says only that it asks; the transcript says for what (to-do 63:
/// "Claude Code needs your permission" said not what it wanted to run). The transcript is
/// data, read and never run.
fn pending_call(input: &Value) -> Option<Value> {
    use std::io::{Read, Seek, SeekFrom};
    let path = input["transcript_path"]
        .as_str()
        .filter(|p| !p.is_empty())?;
    let mut file = std::fs::File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(PENDING_TAIL)))
        .ok()?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail).ok()?;
    let text = String::from_utf8_lossy(&tail);
    let mut answered: Vec<String> = Vec::new();
    for line in text.lines().rev() {
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(content) = record["message"]["content"].as_array() else {
            continue;
        };
        for part in content.iter().rev() {
            match part["type"].as_str() {
                Some("tool_result") => {
                    answered.extend(part["tool_use_id"].as_str().map(str::to_string));
                }
                Some("tool_use") => {
                    let id = part["id"].as_str().unwrap_or("");
                    if answered.iter().any(|a| a == id) {
                        return None;
                    }
                    return Some(json!({
                        "tool_name": part["name"],
                        "tool_input": part["input"],
                    }));
                }
                _ => {}
            }
        }
    }
    None
}

/// What an agent asks the person, in words: what its hook says, or where that only says that
/// it asks, what the call it waits on is.
fn asked_words(input: &Value, agent: &str) -> String {
    let words = request_words(input, agent);
    if !says_only_that_it_asks(&words) {
        return words;
    }
    pending_call(input).map_or(words, |call| request_words(&call, agent))
}

/// A hook's input with the prompt given where it lacks one: Kiro CLI gives a command hook the
/// prompt in `USER_PROMPT`, which its docs name, and may not have it in what it sends. Input
/// that isn't an object is left as it is.
pub fn with_prompt(stdin: &str, prompt: Option<&str>) -> String {
    let (Some(prompt), Ok(mut input)) = (prompt, serde_json::from_str::<Value>(stdin)) else {
        return stdin.to_string();
    };
    if !input.is_object() || input["prompt"].as_str().is_some_and(|p| !p.is_empty()) {
        return stdin.to_string();
    }
    input["prompt"] = json!(prompt);
    input.to_string()
}

/// Comments as a message an agent can act on.
pub fn comments_message(comments: &[Comment]) -> String {
    let mut text = String::from("Review comments on your changes:\n");
    // In file and line order, as they'd be read, not the order they were written.
    let mut sorted: Vec<&Comment> = comments.iter().collect();
    sorted.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
    for comment in sorted {
        text.push_str(&format!("- {}\n", comment.message()));
    }
    text
}

/// What a tab can be named by from a prompt: its first line that says anything, its spaces
/// made single, cut at `ASKED_LENGTH` letters with "…". A command, as "/clear", names nothing.
pub fn asked(prompt: &str) -> String {
    let line = prompt.lines().map(str::trim).find(|line| !line.is_empty());
    let Some(line) = line.filter(|line| !line.starts_with('/')) else {
        return String::new();
    };
    let words = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut asked: String = words.chars().take(ASKED_LENGTH).collect();
    if words.chars().count() > ASKED_LENGTH {
        asked.push('…');
    }
    asked
}

fn label(prompt: &str) -> String {
    let line = prompt.lines().next().unwrap_or("Prompt").trim();
    let mut label: String = line.chars().take(LABEL_LENGTH).collect();
    if line.chars().count() > LABEL_LENGTH {
        label.push('…');
    }
    label
}

fn on_prompt(roots: &[PathBuf], input: &Value, began: Duration) -> Option<String> {
    if let Some(root) = roots.first() {
        let prompt = input["prompt"].as_str().unwrap_or("Prompt");
        // Its own name: a session, or none, can have several prompts at once.
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let since = since.unwrap_or_default().as_nanos();
        let attempt = format!("{}-{since}", std::process::id());
        // The newest thread now, so the task view can tell which were made during this turn.
        let event = project_root(roots).map(|log| {
            let threads = threads::load(&log)
                .map(|t| threads::next_id(&t) - 1)
                .unwrap_or(0);
            let event = Event::Prompt {
                at: tasks::now(),
                session: session_of(input),
                agent: agent_of(input),
                text: tasks::clip_prompt(prompt),
                commit: None,
                threads,
                attempt: Some(attempt.clone()),
            };
            (log, event)
        });
        // Said before the checkpoint, so the log tells whether another prompt went past it. With
        // that not written it can't be told, and a checkpoint that may be too old is none.
        let begins = event.as_ref().is_none_or(|(log, _)| {
            let (log, attempt) = (log.clone(), attempt.clone());
            let at = tasks::now();
            briefly(move || tasks::record(&log, &Event::Begins { at, attempt }).is_ok())
        });
        let saved = if begins {
            crate::checkpoint::ask(root, &label(prompt), began)
        } else {
            Saved::No
        };
        if let Some((log, event)) = event {
            log_briefly(log, event, saved);
        }
    }
    let prompt = input["prompt"].as_str().unwrap_or("");
    tell_asked(
        roots,
        input,
        AgentState::Working,
        "Working",
        asked(prompt),
        None,
    );
    if !takes_context(&agent_of(input)) {
        return None;
    }
    // One comment asked about on its own, from its card, goes alone: the others wait for the
    // next ordinary prompt or Send. A Cellix from before this answers that it doesn't know the
    // request, and hands over everything as it did.
    let prompt = input["prompt"].as_str().unwrap_or("");
    let key = crate::prompt_key(prompt);
    if ask(roots, &format!("alone {key:016x}")).as_deref() == Some("yes") {
        return None;
    }
    let comments: Vec<Comment> = ask(roots, "take")
        .and_then(|reply| serde_json::from_str(&reply).ok())
        .unwrap_or_default();
    let threads: Vec<Thread> = ask(roots, "take-threads")
        .and_then(|reply| serde_json::from_str(&reply).ok())
        .unwrap_or_default();
    let mut context = String::new();
    if !comments.is_empty() {
        context.push_str(&comments_message(&comments));
    }
    for thread in &threads {
        context.push_str(&thread.message());
        context.push('\n');
    }
    if let Some(pace) = pace(roots) {
        context.push_str(&pace);
        context.push('\n');
    }
    if context.is_empty() {
        return None;
    }
    let output = json!({"hookSpecificOutput": {
        "hookEventName": "UserPromptSubmit",
        "additionalContext": context,
    }});
    Some(output.to_string())
}

/// What this agent is to be told of its pace on the harness's work it holds, as Cellix says it
/// now and then: the person's choice of fast or thorough, any time limit, and the time gone.
/// A model shown the time it has and the time gone paces itself (Anthropic's "Unhobbling
/// agent harnesses"); Cellix says it at most every quarter of an hour, so it costs little.
fn pace(roots: &[PathBuf]) -> Option<String> {
    let name = own_name()?;
    let told = ask(roots, &format!("pace {name}"))?;
    (!told.trim().is_empty() && !told.starts_with("error")).then_some(told)
}

/// The name Cellix gave this agent's session. A unit test reads the name it set, not that of
/// the session the tests run in, which an agent's own tests would otherwise ask its Cellix
/// with.
fn own_name() -> Option<String> {
    #[cfg(test)]
    return tests::OWN_NAME.with(|name| name.borrow().clone());
    #[cfg(not(test))]
    std::env::var(crate::team::NAME_VAR)
        .ok()
        .filter(|n| !n.is_empty())
}

/// After a tool call, the same word of pace as a prompt carries, for an agent at work for long
/// stretches without a prompt. Only Claude Code's PostToolUse is known to take context back;
/// the others hear it with their next prompt.
fn on_tool_context(roots: &[PathBuf], input: &Value, done: bool) -> Option<String> {
    if agent_of(input) != "Claude Code" {
        return None;
    }
    let context = pace(roots)?;
    // Answered under the event it was run for: a failed call's is PostToolUseFailure.
    let event = if done {
        "PostToolUse"
    } else {
        "PostToolUseFailure"
    };
    let output = json!({"hookSpecificOutput": {
        "hookEventName": event,
        "additionalContext": context,
    }});
    Some(output.to_string())
}

/// Logs a prompt with what came of its checkpoint.
fn log_briefly(log: PathBuf, prompt: Event, saved: Saved) {
    // An unsure one is named too: an undo looks for it, and goes by none it can't find.
    let turn = match saved {
        Saved::Yes(turn) | Saved::Unsure(turn) => Some(turn),
        Saved::No => None,
    };
    briefly(move || {
        tasks::log_sent(&log, prompt, turn.as_ref());
        true
    });
}

/// Does what writes to the log, and says whether it's done, waiting `LOG_WAIT` at most: a disk
/// that hangs mustn't hold the prompt, nor the comments that go with it.
fn briefly(work: impl FnOnce() -> bool + Send + 'static) -> bool {
    let (done, waits) = std::sync::mpsc::channel();
    let started = std::thread::Builder::new()
        .name("prompt-log".into())
        .spawn(move || {
            let _ = done.send(work());
        });
    started.is_ok() && waits.recv_timeout(LOG_WAIT).unwrap_or(false)
}

/// Holds a plan until the reviewer decides, and gives back the verdict and any text with it.
fn review_plan(roots: &[PathBuf], input: &Value, plan: &str) -> Option<(String, Option<String>)> {
    let socket = roots.iter().map(|r| socket_path(r)).find(|s| s.exists())?;
    let session: String = input["session_id"]
        .as_str()
        .unwrap_or("session")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    // Beside the socket, because that folder is private and /tmp on a server isn't: only once
    // it's been seen to be, as another account could have made it first (0.40.1).
    let folder = socket.with_extension("").join(session);
    crate::private_beside(&folder).ok()?;
    let path = keep_versions(&folder, plan).ok()?;
    tell(roots, input, AgentState::NeedsYou, PLAN_WAITING);
    let file = path.display().to_string();
    log(
        roots,
        &Event::Plan {
            at: tasks::now(),
            session: session_of(input),
            agent: agent_of(input),
            file: file.clone(),
        },
    );
    let reply = ask(roots, &format!("plan {file}"))?;
    // What a plan's steps went to is for an agent that asked through `cellix plan`; through a
    // hook, Cellix types it into the agent's tab.
    let (verdict, text, _handed) = crate::plan_answer(&reply);
    let verdict = verdict.as_str();
    // Approving a plan is a decision made here: Compass notes it for the person's yes, with
    // the plan's own reason, and links what the session changes next to it.
    if verdict == "approve" {
        let approved = text.as_deref().unwrap_or(plan);
        let (title, why) = plan_words(approved);
        capture(roots, input, ("plan", &title, &why));
    }
    // Approved and sent to another machine to carry out: approved in the log, but this agent
    // is told, as a plan sent back is, not to do it here.
    let elsewhere = verdict == "elsewhere";
    // An approved plan is done with, so the next one the session sends starts at version one.
    let kept = if verdict == "approve" || elsewhere {
        put_versions_away(&folder).ok().flatten()
    } else {
        None
    };
    if matches!(verdict, "approve" | "send-back" | "elsewhere") {
        log(
            roots,
            &Event::Answer {
                at: tasks::now(),
                file,
                approved: verdict == "approve" || elsewhere,
                note: if verdict == "approve" {
                    String::new()
                } else {
                    text.clone().unwrap_or_default()
                },
                kept: kept.map(|k| k.display().to_string()),
            },
        );
    }
    if elsewhere {
        return Some(("send-back".to_string(), text));
    }
    Some((verdict.to_string(), text))
}

/// Moves an approved plan and its earlier versions into `Approved 1`, `Approved 2` and on, so
/// a plan sent after it isn't taken for its next version. Cellix keeps the approved one with
/// the project, and its comments with it. Gives the folder they went to.
pub fn put_versions_away(folder: &Path) -> std::io::Result<Option<PathBuf>> {
    let plan = folder.join("Plan.md");
    if !plan.exists() {
        return Ok(None);
    }
    let mut number = 1;
    while folder.join(format!("Approved {number}")).exists() {
        number += 1;
    }
    let away = folder.join(format!("Approved {number}"));
    std::fs::create_dir_all(&away)?;
    let mut version = 1;
    loop {
        let name = format!("Plan v{version}.md");
        if !folder.join(&name).exists() {
            break;
        }
        std::fs::rename(folder.join(&name), away.join(&name))?;
        version += 1;
    }
    std::fs::rename(plan, away.join("Plan.md"))?;
    Ok(Some(away))
}

/// Writes the plan as `Plan.md`, keeping the one it replaces as `Plan v1.md`, `Plan v2.md` and on,
/// so a reviewer can see what changed since they sent it back. Comments stay on `Plan.md`.
pub fn keep_versions(folder: &Path, plan: &str) -> std::io::Result<PathBuf> {
    let path = folder.join("Plan.md");
    if let Ok(old) = std::fs::read_to_string(&path)
        && old != plan
    {
        let mut version = 1;
        while folder.join(format!("Plan v{version}.md")).exists() {
            version += 1;
        }
        crate::ide::write_private(&folder.join(format!("Plan v{version}.md")), old.as_bytes())?;
    }
    crate::ide::write_private(&path, plan.as_bytes())?;
    Ok(path)
}

/// Claude Code's plan, from its permission request. With no Cellix, it asks as usual.
fn on_plan(roots: &[PathBuf], input: &Value) -> Option<String> {
    let plan = input["tool_input"]["plan"].as_str()?;
    let (verdict, text) = review_plan(roots, input, plan)?;
    // A PreToolUse answer wouldn't do: Claude Code still shows its own plan dialog.
    let decision = match (verdict.as_str(), text) {
        ("send-back", Some(message)) => json!({"behavior": "deny", "message": message}),
        ("approve", edited) => {
            // Claude Code only counts an approval as the user's answer if it carries the input.
            let mut plan_input = input["tool_input"].clone();
            if let Some(edited) = edited {
                // It also keeps the plan in a file, which it may work from: the edit goes
                // there too, if that's one of its own plan files.
                if let (Some(file), Some(config)) = (
                    input["tool_input"]["planFilePath"].as_str(),
                    claude_config(),
                ) {
                    write_plan_file(Path::new(file), &edited, &config.join("plans"));
                }
                plan_input["plan"] = json!(edited);
            }
            json!({"behavior": "allow", "updatedInput": plan_input})
        }
        _ => return None,
    };
    let output = json!({"hookSpecificOutput": {
        "hookEventName": "PermissionRequest",
        "decision": decision,
    }});
    Some(output.to_string())
}

/// Gemini CLI's plan, as it goes to leave plan mode. It keeps plans in a file, so an edited
/// one is written back there, and Gemini still asks for its own approval afterwards.
fn on_gemini_plan(roots: &[PathBuf], input: &Value) -> Option<String> {
    let path = PathBuf::from(input["tool_input"]["plan_path"].as_str()?);
    let path = match input["cwd"].as_str() {
        Some(folder) => Path::new(folder).join(path),
        None => path,
    };
    // The path is in what the model sent, so only a Markdown file that is really there, not
    // a link, is read and written as its plan. Anything else is left to Gemini's own dialog.
    if !is_plain_markdown(&path) {
        return None;
    }
    let plan = std::fs::read_to_string(&path).ok()?;
    let (verdict, text) = review_plan(roots, input, &plan)?;
    let output = match (verdict.as_str(), text) {
        ("send-back", Some(reason)) => json!({"decision": "deny", "reason": reason}),
        ("approve", edited) => {
            if let Some(edited) = edited {
                std::fs::write(&path, edited).ok()?;
            }
            json!({"decision": "allow"})
        }
        _ => return None,
    };
    Some(output.to_string())
}

/// Claude Code's own folder: `CLAUDE_CONFIG_DIR`, or `~/.claude`.
fn claude_config() -> Option<PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
            Some(PathBuf::from(home).join(".claude"))
        })
}

/// A Markdown file that's there and is no link.
fn is_plain_markdown(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "md")
        && std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file())
}

/// Writes an edited plan to `file` if it's a plan file of Claude Code's in `plans`, already
/// there: the path came with the tool's input, so nothing else is ever written.
fn write_plan_file(file: &Path, edited: &str, plans: &Path) -> bool {
    let (Ok(folder), Some(parent)) = (dunce::canonicalize(plans), file.parent()) else {
        return false;
    };
    let inside = dunce::canonicalize(parent).is_ok_and(|parent| parent == folder);
    inside && is_plain_markdown(file) && std::fs::write(file, edited).is_ok()
}

/// The plan in a message from Codex, which has no tool for proposing one.
fn proposed_plan(message: &str) -> Option<&str> {
    let (_, rest) = message.split_once("<proposed_plan>")?;
    let (plan, _) = rest.split_once("</proposed_plan>")?;
    Some(plan.trim())
}

/// Codex ends its turn on a plan, so that's when it's held. Sending it back starts another
/// turn with the reviewer's words. Approving lets the turn end, and implementing it is still
/// the user's to ask for in Codex; approving with changes or notes starts one more turn, so
/// Codex has them before it's asked.
fn on_codex_stop(roots: &[PathBuf], input: &Value) -> Option<String> {
    let plan = proposed_plan(input["last_assistant_message"].as_str()?)?;
    let (verdict, text) = review_plan(roots, input, plan)?;
    match (verdict.as_str(), text) {
        ("send-back", Some(reason)) => {
            Some(json!({"decision": "block", "reason": reason}).to_string())
        }
        ("approve", Some(changed)) if changed.trim() != plan.trim() => {
            let reason = format!(
                "The reviewer approved your plan with changes. This is the plan to follow \
                 now; implement it when asked.\n\n{changed}"
            );
            Some(json!({"decision": "block", "reason": reason}).to_string())
        }
        _ => None,
    }
}

/// Whether a command's exit is really that of its last stage, such as `tail`, and not the
/// tests'. With `pipefail` the shell reports the failure itself.
fn piped(command: &str) -> bool {
    let bare = command.replace("||", "");
    bare.contains('|') && !command.contains("pipefail")
}

/// What failing tests print, for when the exit can't be trusted or isn't said: a mark, or a
/// count of failures that isn't nought ("2 failed", not cargo's "0 failed").
fn reads_as_failed(output: &str) -> bool {
    let marked = ["FAILED", "failures:", "test result: F", "FAIL "]
        .iter()
        .any(|mark| output.contains(mark));
    marked
        || output.match_indices(" failed").any(|(at, _)| {
            let count = output[..at].split_whitespace().next_back().unwrap_or("");
            count.parse::<u64>().is_ok_and(|n| n > 0)
        })
}

/// The exit code a result says in its words, as Gemini CLI's does ("Exit Code: 1").
fn said_exit(text: &str) -> Option<i64> {
    let lower = text.to_lowercase();
    ["exit code: ", "exit code ", "exited with code "]
        .iter()
        .find_map(|mark| {
            let at = lower.find(mark)? + mark.len();
            let digits: String = lower[at..]
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '-')
                .collect();
            digits.parse().ok()
        })
}

/// Writes Claude Code's `TodoWrite` list as the whole of its session's to-dos: one replace,
/// matched by the store so items the session already had keep their ids, times and any
/// children the person nested under them, and an unchanged list writes nothing. A call whose
/// list isn't what it should be is skipped, never in the agent's way.
/// Claude Code's newer task tools, `TaskCreate` and `TaskUpdate`, which say one task at a time
/// rather than the whole list: each task is a to-do under an id its own gives
/// (`cc-<session>-<task>`), so an update finds it with nothing kept beside the log.
fn mirror_tasks(roots: &[PathBuf], input: &Value) {
    use cellix_review::todos::{self, State};
    let tool = input["tool_name"].as_str().unwrap_or("");
    if agent_of(input) != "Claude Code" || !matches!(tool, "TaskCreate" | "TaskUpdate") {
        return;
    }
    let Some(root) = project_root(roots) else {
        return;
    };
    let words = |value: &Value| {
        value
            .as_str()
            .map(str::to_string)
            .or_else(|| value.as_u64().map(|n| n.to_string()))
    };
    let task = match tool {
        "TaskCreate" => words(&input["tool_response"]["task"]["id"]),
        _ => words(&input["tool_input"]["taskId"]),
    };
    let Some(task) = task.filter(|t| !t.is_empty()) else {
        return;
    };
    let session = session_of(input);
    let id = format!("cc-{}-{task}", session.chars().take(8).collect::<String>());
    let given = &input["tool_input"];
    let text = |key: &str| given[key].as_str().unwrap_or("").to_string();
    let known = todos::list(&root).into_iter().any(|item| item.id == id);
    if tool == "TaskCreate" || !known {
        // An update to a task made before Cellix was there brings it in, if it says its words.
        let subject = match text("subject") {
            s if !s.is_empty() => s,
            _ => input["tool_response"]["task"]["subject"]
                .as_str()
                .unwrap_or("")
                .to_string(),
        };
        if known || subject.is_empty() {
            return;
        }
        let source = format!("claude:{session}");
        let made = todos::add_as(
            &root,
            &id,
            todos::New {
                text: &subject,
                owner: "Claude Code",
                source: &source,
                active: &text("activeForm"),
                description: &text("description"),
                ..Default::default()
            },
        );
        if made.is_err() || tool == "TaskCreate" {
            return;
        }
    }
    match given["status"].as_str() {
        Some("deleted") => {
            let _ = todos::remove(&root, &id);
            return;
        }
        Some(state) => {
            let _ = todos::set(&root, &id, State::from_tool(state));
        }
        None => {}
    }
    if known {
        if !text("subject").is_empty() {
            let _ = todos::edit(&root, &id, &text("subject"));
        }
        if !text("description").is_empty() {
            let _ = todos::describe(&root, &id, &text("description"));
        }
    }
    if !text("activeForm").is_empty() {
        let _ = todos::active(&root, &id, &text("activeForm"));
    }
}

fn mirror_todos(roots: &[PathBuf], input: &Value) {
    if agent_of(input) != "Claude Code" || input["tool_name"].as_str() != Some("TodoWrite") {
        return;
    }
    let Some(todos) = input["tool_input"]["todos"].as_array() else {
        return;
    };
    let mut items = Vec::with_capacity(todos.len().min(MAX_TODOS));
    for todo in todos.iter().take(MAX_TODOS) {
        let (Some(text), Some(state)) = (todo["content"].as_str(), todo["status"].as_str()) else {
            // One bad item spoils the call: a replace with half the list would take away
            // what the agent still has.
            return;
        };
        let clip = |words: &str| -> String {
            words
                .chars()
                .take(cellix_review::todos::TEXT_LENGTH)
                .collect()
        };
        items.push(cellix_review::todos::Mirrored {
            id: None,
            number: None,
            text: clip(text),
            state: cellix_review::todos::State::from_tool(state),
            active: clip(todo["activeForm"].as_str().unwrap_or("")),
        });
    }
    let Some(root) = project_root(roots) else {
        return;
    };
    let source = format!("claude:{}", session_of(input));
    let _ = cellix_review::todos::mirror(
        &root,
        &source,
        "Claude Code",
        &items,
        cellix_review::todos::now(),
    );
}

fn on_tool(roots: &[PathBuf], input: &Value, passed: bool) {
    // A tool ran, so whatever this worker asked leave for has been answered. What another
    // asked still waits: Cellix keeps that.
    tell_by(roots, input, AgentState::Working, "Working");
    // Claude Code's own to-do list is the workspace's, as it stands after this call: the whole
    // list from `TodoWrite`, or one task from the newer `TaskCreate` and `TaskUpdate`.
    if passed {
        mirror_todos(roots, input);
        mirror_tasks(roots, input);
        log_change(roots, input);
        // The person's answers to the agent's questions are decisions made here; what the
        // session changes after one is linked to it.
        if input["tool_name"] == "AskUserQuestion" {
            capture_answers(roots, input);
        }
        link_work(roots, input);
    }
    let command = input["tool_input"]["command"].as_str().unwrap_or("");
    if !is_test_command(command) {
        return;
    }
    // Codex may send its result as JSON inside a string.
    let unpacked: Option<Value> = input["tool_response"]
        .as_str()
        .and_then(|text| serde_json::from_str(text).ok())
        .filter(Value::is_object);
    let response = unpacked.as_ref().unwrap_or(&input["tool_response"]);
    let text = response["stdout"]
        .as_str()
        .or_else(|| input["error"].as_str())
        .or_else(|| response["returnDisplay"].as_str())
        .or_else(|| response["output"].as_str())
        .or_else(|| response["llmContent"].as_str())
        .or_else(|| response["text_result_for_llm"].as_str())
        .or_else(|| response["textResultForLlm"].as_str())
        .or_else(|| response.as_str())
        .unwrap_or("");
    // Agents without a failure hook say so in the result: as a field, or in its words.
    // Kiro CLI's shell says `exit_status`, which may be a number in words.
    let status = &response["exit_status"];
    let exit = response["exit_code"]
        .as_i64()
        .or(response["exitCode"].as_i64())
        .or_else(|| status.as_i64())
        .or_else(|| status.as_str().and_then(|s| s.trim().parse().ok()))
        .or_else(|| response["llmContent"].as_str().and_then(said_exit))
        .or_else(|| said_exit(text));
    // Claude Code has a hook of its own for a failed run. The others, when the result doesn't
    // say how it exited, are judged by what the run printed, never taken to have passed.
    let unsaid = exit.is_none() && agent_of(input) != "Claude Code";
    let passed = passed
        && exit.unwrap_or(0) == 0
        && response["error"].is_null()
        && !((piped(command) || unsaid) && reads_as_failed(text));
    let start = text
        .char_indices()
        .rev()
        .nth(MAX_OUTPUT)
        .map_or(0, |(at, _)| at);
    log(
        roots,
        &Event::Test {
            at: tasks::now(),
            session: session_of(input),
            command: command.to_string(),
            passed,
            output: tasks::clip_output(text),
        },
    );
    let run = TestRun {
        command: command.to_string(),
        passed,
        output: text[start..].to_string(),
    };
    if let Ok(json) = serde_json::to_string(&run) {
        ask(roots, &format!("test {json}"));
    }
}

/// What an agent started in Cellix's side pane is told as its session starts, and again after
/// it's compacted or cleared: where it runs, and what of Cellix it can use from its shell. An
/// agent found out only by reading a skill, and one asked to open a browser reached for a pane
/// Cellix doesn't make. None for an agent outside the pane (no name of Cellix's), or one whose
/// session start can't take words to read. In a project the person tracks in Compass, it's
/// also told what to record there, and what not to.
pub fn in_cellix(
    agent: &str,
    name: Option<&str>,
    open: &str,
    compass: Option<cellix_review::compass::Kind>,
) -> Option<String> {
    let name = name.filter(|n| crate::team::valid_name(n))?;
    if !takes_context(agent) {
        return None;
    }
    let context = format!(
        "You are running inside Cellix, a terminal editor, in a tab of its side pane, where the \
         person watches you beside their files. Other agents here reach you as `{name}`. From \
         your shell:\n\
         - `cellix open <path>` shows the person a file; `cellix open <url>` shows a web page in \
         Cellix's browser tab, and so does `terminal-browser open <url>`, with `--split` or \
         without.\n\
         - `cellix agent ls` lists the agents here and the person's terminals; `cellix agent \
         read terminal` reads what their Terminal tab shows (you can't type in it).\n\
         - `cellix agent --skill` says how to start other agents, message them and wait for \
         them.\n\
         - `cellix comments --take` takes the person's review comments; `cellix plan <file>` \
         asks them to approve a plan; `cellix todo` keeps the workspace's shared to-do list.\n\
         {open}"
    );
    let context = match compass {
        Some(cellix_review::compass::Kind::Research) => context + COMPASS + RESEARCH,
        Some(_) => context + COMPASS,
        None => context,
    };
    let output = json!({"hookSpecificOutput": {
        "hookEventName": "SessionStart",
        "additionalContext": context,
    }});
    Some(output.to_string())
}

/// The most open to-dos named at a session's start: enough to know what waits, few enough to
/// cost the agent little of its context.
const OPEN_NAMED: usize = 3;

/// What's left on the workspace's to-do list, for an agent starting: how many are open, how
/// many urgent, and the first few by priority, with their numbers. An agent was told the list
/// was there and not what was on it, so it never knew #12 was urgent unless it looked.
/// Nothing when nothing's open.
pub fn open_todos(root: &Path) -> String {
    use cellix_review::todos::{self, Priority, State};
    let items = todos::list(root);
    let mut open: Vec<&todos::Item> = items
        .iter()
        .filter(|item| item.parent.is_none() && item.effective != State::Done)
        .collect();
    if open.is_empty() {
        return String::new();
    }
    open.sort_by_key(|item| (std::cmp::Reverse(item.priority), item.number));
    let urgent = open
        .iter()
        .filter(|i| i.priority == Priority::Urgent)
        .count();
    let count = match (open.len(), urgent) {
        (1, _) => "1 open to-do".to_string(),
        (n, 0) => format!("{n} open to-dos"),
        (n, u) => format!("{n} open to-dos, {u} urgent"),
    };
    let named: Vec<String> = open
        .iter()
        .take(OPEN_NAMED)
        .map(|item| {
            let text: String = item.text.chars().take(60).collect();
            let doing = if item.effective == State::Doing {
                ", under way"
            } else {
                ""
            };
            match item.priority {
                Priority::None => format!("#{} {text}{doing}", item.number),
                p => format!("#{} {text} ({}{doing})", item.number, p.name()),
            }
        })
        .collect();
    let more = if open.len() > OPEN_NAMED {
        ", and more"
    } else {
        ""
    };
    format!(
        "- The list has {count}: {}{more}. `cellix todo list` shows them all.\n",
        named.join("; ")
    )
}

/// What an agent in a tracked project is told of Compass: a few lines, the rest in the skill.
const COMPASS: &str = "- The person tracks this project in Compass, which reads commits, \
     releases, the changelog, decision and progress files and to-dos by itself: don't record \
     those, or tests. Record only what can't be read from code, commits or files, when it \
     happens, as one plain sentence with its reason: `cellix compass note --kind \
     change|decision|reversed|dropped|paused|added|paper \"<sentence>\" --why \"<reason>\"`. A \
     run writes its metrics to `runs/<name>/results.json`; never type numbers into a note. \
     Notes wait for the person's yes. Plans they approve and their answers to your questions \
     are noted by Cellix itself. When they ask where the project stands or why something was \
     decided, run `cellix compass ask \"<their question>\"` and answer from what it gives, \
     citing it; submitted with `cellix compass answer`, the answer stays in Compass.\n";

/// What an agent in a research project is told besides: where its numbers go, so they come
/// into the results table, and how to say the paper no longer matches the work.
const RESEARCH: &str = "- It's research. Each run writes `runs/<name>/results.json`: \
     `{\"method\", \"dataset\", \"status\": \"running\"|\"done\", \"progress\": 0..1, \"metrics\": \
     {\"<name>\": <number>}, \"started\", \"finished\", \"note\"}`; published numbers to compare \
     with go in `runs/reference.json` as `[{\"name\", \"source\", \"metrics\": {...}}]`. When \
     the manuscript in `paper/` no longer matches the work, say which section with \
     `cellix compass note --kind paper`.\n";

/// The project the person tracks in Compass that one of these folders is in, by its folder.
fn tracked_folder(roots: &[PathBuf]) -> Option<PathBuf> {
    let tracking = cellix_review::compass::Tracking::load();
    roots
        .iter()
        .find_map(|root| tracking.find(root).map(|t| t.folder.clone()))
}

/// The most of a plan's reason a captured note keeps.
const CAPTURED_WHY: usize = 400;

/// A plan's title and its reason, as a captured note says them: its first heading, and the
/// first paragraph under a heading that gives the reason (Context, Why, Goal, Problem,
/// Background, Motivation), else its first paragraph.
pub fn plan_words(plan: &str) -> (String, String) {
    let mut title = String::new();
    let mut first = String::new();
    let mut reason = String::new();
    let mut paragraph = String::new();
    let mut under_reason = false;
    let mut fenced = false;
    let mut flush = |paragraph: &mut String, under_reason: bool| {
        let text = paragraph.trim().to_string();
        paragraph.clear();
        if text.is_empty() {
            return;
        }
        if first.is_empty() {
            first = text.clone();
        }
        if under_reason && reason.is_empty() {
            reason = text;
        }
    };
    for line in plan.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        if let Some(heading) = trimmed.strip_prefix('#') {
            flush(&mut paragraph, under_reason);
            let heading = heading.trim_start_matches('#').trim();
            if title.is_empty() {
                title = heading.to_string();
            }
            let lower = heading.to_lowercase();
            under_reason = [
                "context",
                "why",
                "goal",
                "problem",
                "background",
                "motivation",
            ]
            .iter()
            .any(|w| lower.starts_with(w));
            continue;
        }
        if trimmed.is_empty() {
            flush(&mut paragraph, under_reason);
            continue;
        }
        let words = trimmed.trim_start_matches(['-', '*', ' ']).trim();
        if !paragraph.is_empty() {
            paragraph.push(' ');
        }
        paragraph.push_str(words);
    }
    flush(&mut paragraph, under_reason);
    let why = if reason.is_empty() { first } else { reason };
    let clip = |text: String| -> String {
        let plain = text.replace(['*', '`'], "");
        match plain.char_indices().nth(CAPTURED_WHY) {
            Some((at, _)) => format!("{}…", plain[..at].trim_end()),
            None => plain,
        }
    };
    let title = if title.is_empty() {
        "A plan".to_string()
    } else {
        title.replace(['*', '`'], "")
    };
    (title, clip(why))
}

/// Notes, for the person's yes, a decision they made where they made it: a plan they
/// approved, or their answer to an agent's question, in a project they track. Its session is
/// kept, so the edits and commits that session makes next are linked to it.
fn capture(roots: &[PathBuf], input: &Value, (kind, title, why): (&str, &str, &str)) {
    let Some(root) = tracked_folder(roots) else {
        return;
    };
    let _ = cellix_review::compass::note(
        &root,
        cellix_review::compass::NoteKind::Decision,
        cellix_review::compass::NewNote {
            title: title.to_string(),
            why: why.to_string(),
            by: agent_of(input),
            captured: Some(kind.to_string()),
            session: Some(session_of(input)).filter(|s| !s.is_empty()),
            ..Default::default()
        },
    );
}

/// Each question the person answered with Claude Code's question tool, noted as a decision
/// for their yes: the question's header (or the question) and the answer, with the chosen
/// option's description as its reason where it has one.
fn capture_answers(roots: &[PathBuf], input: &Value) {
    let Some(questions) = input["tool_input"]["questions"].as_array() else {
        return;
    };
    let answers = &input["tool_response"]["answers"];
    for question in questions {
        let Some(asked) = question["question"].as_str() else {
            continue;
        };
        let answer = match &answers[asked] {
            Value::String(answer) => answer.clone(),
            Value::Array(many) => many
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", "),
            _ => continue,
        };
        if answer.trim().is_empty() {
            continue;
        }
        let header = question["header"].as_str().unwrap_or("").trim();
        let title = if header.is_empty() {
            format!("{} {}", asked.trim(), answer.trim())
        } else {
            format!("{header}: {}", answer.trim())
        };
        let described = question["options"].as_array().and_then(|options| {
            options
                .iter()
                .find(|o| o["label"].as_str() == Some(answer.trim()))
                .and_then(|o| o["description"].as_str())
                .filter(|d| !d.trim().is_empty())
        });
        let why = match described {
            Some(reason) => format!("{reason} (asked: {})", asked.trim()),
            None => format!("Your answer to “{}”", asked.trim()),
        };
        capture(roots, input, ("answer", &title, &why));
    }
}

/// Links the newest note captured in this session to what its work changed: a file an edit
/// wrote, or a commit and the files in it.
fn link_work(roots: &[PathBuf], input: &Value) {
    use cellix_review::compass;
    let tool = input["tool_name"].as_str().unwrap_or("");
    let edit = matches!(tool, "Edit" | "Write" | "MultiEdit" | "NotebookEdit");
    let command = input["tool_input"]["command"].as_str().unwrap_or("");
    let commit = tool == "Bash" && command.contains("git commit");
    if !edit && !commit {
        return;
    }
    let session = session_of(input);
    if session.is_empty() {
        return;
    }
    let Some(root) = tracked_folder(roots) else {
        return;
    };
    let notes = compass::notes(&root);
    let Some(note) = compass::captured_in(&notes, &session) else {
        return;
    };
    let base = dunce::canonicalize(&root).unwrap_or(root.clone());
    let relative = |path: &str| -> Option<String> {
        let path = Path::new(path);
        let full = dunce::canonicalize(path).ok()?;
        let inside = full.strip_prefix(&base).ok()?;
        Some(inside.to_string_lossy().replace('\\', "/"))
    };
    if edit {
        let file = input["tool_input"]["file_path"]
            .as_str()
            .or_else(|| input["tool_input"]["notebook_path"].as_str());
        if let Some(file) = file.and_then(relative) {
            let _ = compass::link(&root, note, compass::LINK_FILE, &file);
        }
        return;
    }
    let git = |args: &[&str]| -> Option<String> {
        let out = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(args)
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    let Some(hash) = git(&["rev-parse", "--short", "HEAD"]) else {
        return;
    };
    // A commit that refused leaves HEAD where it was, someone else's work: only one made
    // after the decision is its.
    let made = git(&["log", "-1", "--format=%ct", "HEAD"])
        .and_then(|secs| secs.parse::<u64>().ok())
        .map(|secs| secs * 1000);
    if note.commits.contains(&hash) || made.is_none_or(|made| made + 1000 < note.at) {
        return;
    }
    let _ = compass::link(&root, note, compass::LINK_COMMIT, &hash);
    // The commit's files, as its edits would have been: the note as it reads now, so each
    // is linked once.
    let notes = compass::notes(&root);
    let Some(note) = notes.iter().find(|n| n.id == note.id) else {
        return;
    };
    let files = git(&["show", "--name-only", "--format=", "HEAD"]).unwrap_or_default();
    let mut note = note.clone();
    for file in files.lines().filter(|f| !f.trim().is_empty()) {
        if compass::link(&root, &note, compass::LINK_FILE, file).unwrap_or(false) {
            note.files.push(file.to_string());
        }
    }
}

/// How the person tracks in Compass the project one of these folders is in, if they do.
fn tracked(roots: &[PathBuf]) -> Option<cellix_review::compass::Kind> {
    let tracking = cellix_review::compass::Tracking::load();
    roots
        .iter()
        .find_map(|root| tracking.find(root).map(|t| t.kind))
}

/// Handles one hook from Claude Code.
pub fn handle(kind: &str, stdin: &str) -> Option<String> {
    handle_for("Claude Code", kind, stdin)
}

/// Handles one hook from a named agent, and returns what to print for it, if anything.
pub fn handle_for(agent: &str, kind: &str, stdin: &str) -> Option<String> {
    handle_as(agent, kind, stdin, side_question())
}

/// `handle_for`, told whether the agent runs for a side question, under which every hook
/// does nothing at all: it asks Cellix nothing and leaves nothing anywhere.
fn handle_as(agent: &str, kind: &str, stdin: &str, side: bool) -> Option<String> {
    if side {
        return None;
    }
    // A prompt's checkpoint has its time from here, finding the project included.
    let began = crate::checkpoint::clock();
    // Without its details this can't be told from a stray call, and nothing here should
    // guess which project it's about, least of all from the folder it happens to run in.
    let mut input: Value = serde_json::from_str(stdin).ok()?;
    if !input.is_object() {
        return None;
    }
    as_claude_says(&mut input);
    input[AGENT_KEY] = json!(agent);
    let roots = roots(&input);
    if matches!(kind, "session-start" | "prompt")
        && let Some(held) = std::env::var_os(HELD_VAR)
        && is_held_program(Path::new(&held))
    {
        remember(
            Path::new(&held),
            agent,
            input["session_id"].as_str().unwrap_or(""),
            input["transcript_path"].as_str().unwrap_or(""),
        );
    }
    match kind {
        "session-start" => {
            tell(&roots, &input, AgentState::Idle, "Ready");
            let name = std::env::var(crate::team::NAME_VAR).ok();
            let open = project_root(&roots).map_or_else(String::new, |root| open_todos(&root));
            let compass = name.as_ref().and_then(|_| tracked(&roots));
            return in_cellix(agent, name.as_deref(), &open, compass);
        }
        // Cursor holds the prompt until its hook says it may go on.
        "prompt" if agent == "Cursor" => {
            on_prompt(&roots, &input, began);
            return Some(json!({"continue": true}).to_string());
        }
        "prompt" => return on_prompt(&roots, &input, began),
        // OpenCode's plugin says so as it starts on something, and when a question is answered.
        "working" => tell(&roots, &input, AgentState::Working, "Working"),
        "plan" if agent == "Gemini" => return on_gemini_plan(&roots, &input),
        "plan" => return on_plan(&roots, &input),
        // A permission dialog or a question on screen now: Claude Code's own notification of
        // one comes six seconds after it shows, and only if it's still there. Its plan has
        // its own hook.
        "asks" if input["tool_name"] == "ExitPlanMode" => {}
        "asks" => {
            let detail = request_words(&input, agent);
            tell_by(&roots, &input, AgentState::NeedsYou, &detail);
        }
        // A helper ended, which answers whatever it asked: denied, it may stop without a tool.
        "helper-ended" if !worker_of(&input).is_empty() => {
            tell_by(&roots, &input, AgentState::Working, HELPER_ENDED);
        }
        "notify" if asks(&input) => {
            let detail = asked_words(&input, agent);
            tell(&roots, &input, AgentState::NeedsYou, &detail);
        }
        // Waiting after a turn, which after an interrupt is the only word that it stopped.
        "notify" if idles(&input) => tell(&roots, &input, AgentState::Idle, "Waiting for you"),
        // A sign-in or an answered question: nothing to answer, so the state stays as it was.
        "notify" => {}
        "tool-done" | "tool-failed" => {
            on_tool(&roots, &input, kind == "tool-done");
            return on_tool_context(&roots, &input, kind == "tool-done");
        }
        // Cursor's stop says how the turn ended: it failed, or was stopped, or it finished.
        "stop" if input["status"] == "error" => {
            tell(&roots, &input, AgentState::Idle, &failure_words(&input));
        }
        "stop" if input["status"] == "aborted" => {
            tell(&roots, &input, AgentState::Idle, "Waiting for you");
        }
        "stop" => {
            tell(&roots, &input, AgentState::Idle, "Finished");
            if agent == "Codex" {
                return on_codex_stop(&roots, &input);
            }
        }
        // A turn cut short by the API: a limit, an outage, a sign-in. It isn't working.
        "stop-failed" => tell(&roots, &input, AgentState::Idle, &failure_words(&input)),
        "session-end" => tell(&roots, &input, AgentState::Ended, "Ended"),
        // Claude Code's PreCompact: the conversation is about to be summarised, by itself as
        // the context fills or by `/compact`. It's at work meanwhile.
        "compact" => {
            let detail = if input["trigger"] == "manual" {
                COMPACTING_ASKED
            } else {
                COMPACTING
            };
            tell(&roots, &input, AgentState::Working, detail);
        }
        _ => {}
    }
    None
}

#[cfg(test)]
mod tests {
    thread_local! {
        /// The name `own_name` gives in a test: none, unless the test sets one.
        pub(super) static OWN_NAME: std::cell::RefCell<Option<String>> =
            const { std::cell::RefCell::new(None) };
    }

    #[test]
    fn a_held_agent_leaves_word_of_how_to_resume_it() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("1-2.sock");
        super::remember(&socket, "Claude Code", "abc-123", "/t/abc-123.jsonl");
        let word: super::Resumable =
            serde_json::from_slice(&std::fs::read(dir.path().join("1-2.agent")).unwrap()).unwrap();
        assert_eq!(word.agent, "Claude Code");
        assert_eq!(word.session, "abc-123");
        assert_eq!(word.transcript, "/t/abc-123.jsonl");
        // A /clear starts a new session, which replaces it.
        super::remember(&socket, "Claude Code", "def-456", "");
        let text = std::fs::read_to_string(dir.path().join("1-2.agent")).unwrap();
        assert!(text.contains("def-456"), "{text}");
        // Nothing without an id, and nothing beside what isn't a host's socket.
        super::remember(&socket, "Claude Code", "", "");
        assert!(
            std::fs::read_to_string(dir.path().join("1-2.agent"))
                .unwrap()
                .contains("def-456")
        );
        super::remember(&dir.path().join("notes.txt"), "Claude Code", "x", "");
        assert!(!dir.path().join("notes.agent").exists());
    }

    use super::*;
    use crate::{Decision, Request, Server, SharedComments, start};
    use cellix_review::compass::Kind;
    use std::path::Path;

    /// An approved plan is noted by its first heading, with the paragraph under a heading
    /// that gives its reason, else its first paragraph; code in fences isn't read.
    #[test]
    fn an_approved_plan_is_noted_by_its_title_and_its_reason() {
        let plan = "# Offline sync for shared routes\n\n## Steps\n\n- Cache **tiles**\n\n\
                    ```\n# not a heading\n```\n\n## Context\n\nPeople lose signal on most \
                    walks,\nso a shared route has to open offline.\n\n## Risks\n\nNone.\n";
        let (title, why) = plan_words(plan);
        assert_eq!(title, "Offline sync for shared routes");
        assert_eq!(
            why,
            "People lose signal on most walks, so a shared route has to open offline."
        );
        let (title, why) = plan_words("# Rename the store\n\nOne file is simpler.\n");
        assert_eq!(title, "Rename the store");
        assert_eq!(why, "One file is simpler.");
        let (title, _) = plan_words("Just do it.");
        assert_eq!(title, "A plan");
    }

    #[test]
    fn each_plan_keeps_the_one_before_it() {
        let dir = tempfile::tempdir().unwrap();
        keep_versions(dir.path(), "first").unwrap();
        keep_versions(dir.path(), "first").unwrap();
        assert!(
            !dir.path().join("Plan v1.md").exists(),
            "the same plan again is no version"
        );
        keep_versions(dir.path(), "second").unwrap();
        let path = keep_versions(dir.path(), "third").unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), "third");
        let read = |name: &str| std::fs::read_to_string(dir.path().join(name)).unwrap();
        assert_eq!(read("Plan v1.md"), "first");
        assert_eq!(read("Plan v2.md"), "second");
    }

    #[test]
    fn an_agent_run_by_the_held_agent_leaves_its_resume_alone() {
        // Cellix holds Claude Code as 100, here started from a login shell as 150.
        let parents = |pid| match pid {
            150 => Some(100),
            300 => Some(250), // `claude -p` run by the agent's Bash tool, 250
            250 => Some(150),
            _ => None,
        };
        assert!(held_program(Some(100), Some(100), parents), "the program");
        assert!(
            held_program(Some(100), Some(150), parents),
            "under its shell"
        );
        assert!(!held_program(Some(100), Some(300), parents), "one it ran");
        assert!(
            held_program(None, Some(300), parents),
            "an older host says nothing"
        );
        // And end to end, where processes' parents can be read: a hook for another process
        // doesn't touch the record.
        if cfg!(not(unix)) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let held = dir.path().join("1-2.sock");
        std::fs::write(held.with_extension("pid"), "1").unwrap();
        assert!(!is_held_program(&held), "this test isn't pid 1's agent");
    }

    #[test]
    fn a_pipe_hides_a_failed_test_and_the_output_gives_it_away() {
        assert!(piped("cargo test | tail"));
        assert!(!piped("cargo test || true"));
        assert!(!piped("set -o pipefail; cargo test | tail"));
        assert!(reads_as_failed("test result: FAILED. 1 passed; 2 failed"));
        assert!(!reads_as_failed("test result: ok. 9 passed; 0 ignored"));
        assert!(!reads_as_failed(
            "test result: ok. 9 passed; 0 failed; 0 ignored"
        ));
        assert!(reads_as_failed("Tests: 1 failed, 5 passed, 6 total"));
    }

    #[test]
    fn a_failed_run_in_codex_or_gemini_is_not_taken_for_a_pass() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let server = start(&root, Arc::default()).unwrap();
        let run = |response: Value| {
            input(
                &root,
                json!({"tool_input": {"command": "cargo test"}, "tool_response": response}),
            )
        };
        // Codex's result as JSON in a string, with its exit code.
        let codex = json!({"exit_code": 101, "stdout": "error: test failed"}).to_string();
        handle_for("Codex", "tool-done", &run(Value::String(codex)));
        assert!(!next_test(&server).passed, "Codex's exit code");
        // Gemini CLI says the exit code in its words.
        let gemini =
            json!({"llmContent": "Command: cargo test\nExit Code: 101", "returnDisplay": "…"});
        handle_for("Gemini", "tool-done", &run(gemini));
        assert!(!next_test(&server).passed, "Gemini's words");
        // With no exit code at all, what the run printed decides.
        let failing = json!({"output": "test result: FAILED. 3 passed; 1 failed"});
        handle_for("Codex", "tool-done", &run(failing));
        assert!(!next_test(&server).passed, "the output");
        let passing = json!({"output": "test result: ok. 3 passed; 0 failed"});
        handle_for("Codex", "tool-done", &run(passing));
        assert!(next_test(&server).passed, "a pass still passes");
    }
    use std::sync::Arc;
    use std::time::Duration;

    fn input(dir: &Path, extra: Value) -> String {
        let mut value = json!({"cwd": dir, "session_id": "s1"});
        value
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        value.to_string()
    }

    fn comment() -> Comment {
        Comment {
            file: "a.rs".into(),
            line: 3,
            text: "why?".into(),
            ..Comment::default()
        }
    }

    #[test]
    fn comments_reach_an_agent_in_order_with_what_they_are_about() {
        let later = Comment {
            file: "b.rs".into(),
            line: 9,
            text: "wall clock is wrong here".into(),
            quote: "now = time.time()".into(),
            removed: true,
            thread: None,
        };
        let first = Comment {
            quote: "fn main() {".into(),
            ..comment()
        };
        let message = comments_message(&[later, first]);
        let a = message
            .find("a.rs line 3, on \"fn main() {\": why?")
            .expect(&message);
        let b = message.find("b.rs line 9 (a line your change removed), on \"now = time.time()\"");
        assert!(b.is_some_and(|b| b > a), "{message}");
    }

    #[test]
    fn nothing_breaks_with_no_cellix_running() {
        let dir = tempfile::tempdir().unwrap();
        for kind in ["session-start", "prompt", "notify", "stop", "session-end"] {
            assert_eq!(handle(kind, &input(dir.path(), json!({}))), None);
        }
        let plan = input(dir.path(), json!({"tool_input": {"plan": "# P"}}));
        assert_eq!(handle("plan", &plan), None, "Claude Code asks as usual");
        assert_eq!(handle("prompt", "not json"), None);
    }

    /// An agent started in Cellix's side pane is told at its session's start where it runs
    /// and what it can use: opening files and pages, the other agents and the person's
    /// terminal, and the review. One outside the pane, or whose start can't take it, isn't.
    #[test]
    fn an_agent_in_the_pane_is_told_what_cellix_offers_it() {
        for agent in ["Claude Code", "Codex", "Gemini"] {
            let output = in_cellix(agent, Some("claude-2"), "", None).unwrap();
            let parsed: Value = serde_json::from_str(&output).unwrap();
            let said = &parsed["hookSpecificOutput"];
            assert_eq!(said["hookEventName"], "SessionStart", "{agent}");
            let context = said["additionalContext"].as_str().unwrap();
            for wanted in [
                "inside Cellix",
                "`claude-2`",
                "cellix open <url>",
                "`terminal-browser open <url>`",
                "cellix agent read terminal",
                "cellix agent --skill",
                "cellix comments --take",
            ] {
                assert!(context.contains(wanted), "{agent} {wanted}: {context}");
            }
        }
        assert_eq!(
            in_cellix("Claude Code", None, "", Some(Kind::Product)),
            None,
            "outside the pane"
        );
        assert_eq!(in_cellix("Claude Code", Some("Not A Name"), "", None), None);
        assert_eq!(in_cellix("Cursor", Some("cursor"), "", None), None);
    }

    /// In a project the person tracks in Compass, an agent in the pane is told to record only
    /// what can't be read elsewhere, with its reason, and to keep numbers in results files; in
    /// one that isn't tracked, it hears nothing of Compass.
    #[test]
    fn an_agent_in_a_tracked_project_is_told_what_to_record() {
        let context = |tracked| {
            let output = in_cellix("Claude Code", Some("claude"), "", tracked).unwrap();
            let parsed: Value = serde_json::from_str(&output).unwrap();
            parsed["hookSpecificOutput"]["additionalContext"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let told = context(Some(Kind::Product));
        for wanted in [
            "Compass",
            "cellix compass note --kind",
            "--why",
            "runs/<name>/results.json",
            "never type numbers into a note",
            "wait for the person's yes",
            "don't record",
        ] {
            assert!(told.contains(wanted), "{wanted}: {told}");
        }
        let compass = told.lines().filter(|l| l.contains("Compass")).count();
        assert_eq!(compass, 1, "one paragraph: {told}");
        assert!(
            !told.contains("reference.json"),
            "a product hears nothing of runs"
        );
        assert!(!context(None).contains("Compass"));
    }

    /// An agent in a research project is told besides the shape of a run's results file and
    /// of the published numbers, and to say with a paper note when the manuscript is behind.
    #[test]
    fn an_agent_in_a_research_project_is_told_the_results_formats() {
        let output = in_cellix("Claude Code", Some("claude"), "", Some(Kind::Research)).unwrap();
        let parsed: Value = serde_json::from_str(&output).unwrap();
        let told = parsed["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap();
        for wanted in [
            "runs/<name>/results.json",
            "\"metrics\"",
            "\"status\": \"running\"|\"done\"",
            "runs/reference.json",
            "\"source\"",
            "--kind paper",
        ] {
            assert!(told.contains(wanted), "{wanted}: {told}");
        }
    }

    #[test]
    fn a_hook_with_no_details_asks_nothing_of_a_running_cellix() {
        for kind in ["prompt", "plan", "stop"] {
            assert_eq!(handle(kind, "not json"), None);
            assert_eq!(handle(kind, "[1, 2]"), None);
        }
    }

    #[test]
    fn the_next_prompt_carries_pending_comments() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let shared: SharedComments = Arc::new(std::sync::Mutex::new(vec![comment()]));
        let _server = start(&root, shared.clone()).unwrap();
        let hook = input(&root, json!({"prompt": "carry on"}));
        let output = handle("prompt", &hook).unwrap();
        let parsed: Value = serde_json::from_str(&output).unwrap();
        let context = parsed["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap();
        assert!(context.contains("a.rs line 3: why?"), "{context}");
        assert!(shared.lock().unwrap().is_empty(), "delivered once");
        assert_eq!(handle("prompt", &hook), None);
    }

    /// A side question (Ask) runs the agent's command line with `SIDE_QUESTION_VAR`, and every
    /// hook, Claude Code's, Codex's and Gemini's alike, then does nothing: the prompt hook
    /// takes no comment, and none tells Cellix the agent is working, so it isn't listed.
    #[test]
    fn under_a_side_question_every_hook_does_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let shared: SharedComments = Arc::new(std::sync::Mutex::new(vec![comment()]));
        let server = start(&root, shared.clone()).unwrap();
        let kinds = [
            "session-start",
            "prompt",
            "working",
            "plan",
            "notify",
            "tool-done",
            "tool-failed",
            "stop",
            "stop-failed",
            "session-end",
        ];
        for agent in [
            "Claude Code",
            "Codex",
            "Gemini",
            "OpenCode",
            "Copilot",
            "Cursor",
        ] {
            for kind in kinds {
                let hook = input(
                    &root,
                    json!({"prompt": "Explain this", "tool_input": {"command": "cargo test", "plan": "# P"},
                           "notification_type": "permission_prompt"}),
                );
                assert_eq!(handle_as(agent, kind, &hook, true), None, "{agent} {kind}");
            }
        }
        assert_eq!(shared.lock().unwrap().len(), 1, "no comment was taken");
        assert!(
            server.requests.try_recv().is_err(),
            "Cellix was told something"
        );
        assert!(!root.join(".cellix").exists(), "nothing was logged");
        // The same prompt, not a side question, takes the comment: the setup can tell.
        let hook = input(&root, json!({"prompt": "Explain this"}));
        let output = handle_as("Claude Code", "prompt", &hook, false).unwrap();
        assert!(output.contains("a.rs line 3: why?"), "{output}");
    }

    /// An agent working in a linked worktree of the project Cellix has open reaches that
    /// Cellix: its session's start is heard as ready, which `cellix agent run --cwd` waits on,
    /// and the commands find its socket from there. Both looked only at the worktree itself,
    /// which no Cellix serves (to-do #124). Its to-dos are still kept where they were.
    #[test]
    fn an_agent_in_a_linked_worktree_reaches_the_cellix_with_the_project_open() {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().canonicalize().unwrap().join("project");
        std::fs::create_dir(&main).unwrap();
        let git = |args: &[&str]| {
            let done = Command::new("git")
                .args([
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@t",
                    "-c",
                    "init.defaultBranch=main",
                ])
                .args(args)
                .current_dir(&main)
                .output()
                .unwrap();
            assert!(done.status.success(), "{args:?}: {done:?}");
        };
        git(&["init", "-q"]);
        std::fs::write(main.join("README.md"), "# Project\n").unwrap();
        git(&["add", "-A"]);
        git(&["commit", "-qm", "Start"]);
        git(&["worktree", "add", "-q", ".claude/worktrees/x", "-b", "x"]);
        let worktree = main.join(".claude/worktrees/x");
        assert!(
            !workspaces(&worktree).contains(&main),
            "{:?}",
            workspaces(&worktree)
        );
        assert_eq!(sockets(&worktree).last(), Some(&main));
        assert_eq!(
            sockets(&main),
            workspaces(&main),
            "nothing added outside a worktree"
        );
        assert_eq!(project_root(&workspaces(&worktree)), Some(worktree.clone()));

        let shared: SharedComments = Arc::new(std::sync::Mutex::new(Vec::new()));
        let server = start(&main, shared).unwrap();
        handle("session-start", &input(&worktree, json!({})));
        let heard = next_event(&server, Duration::from_secs(5)).expect("not heard");
        assert_eq!(heard.state, AgentState::Idle, "{heard:?}");
    }

    /// An agent holding harness work hears its pace from Cellix, by the name Cellix gave it:
    /// with its next prompt, and in Claude Code after a tool call too, since a long stretch
    /// of work has no prompt. Cellix saying nothing adds nothing.
    #[test]
    fn an_agent_holding_harness_work_hears_its_pace() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let shared: SharedComments = Arc::new(std::sync::Mutex::new(Vec::new()));
        let server = start(&root, shared).unwrap();
        OWN_NAME.with(|name| *name.borrow_mut() = Some("lead-1".into()));
        let told = "On #3 “Weigh the sample”: Pace: the person asks you to take the time the work needs. There's no time limit; you've been on it 20 min.";
        let answering = std::thread::spawn(move || {
            let mut asked = Vec::new();
            while let Ok(request) = server.requests.recv_timeout(Duration::from_secs(3)) {
                match request {
                    Request::Pace { name, reply } => {
                        // The third ask is within the quarter of an hour: nothing to say.
                        let _ = reply.send(if asked.len() < 2 {
                            told.into()
                        } else {
                            String::new()
                        });
                        asked.push(name);
                    }
                    Request::TakeThreads(reply) => {
                        let _ = reply.send("[]".to_string());
                    }
                    _ => {}
                }
            }
            asked
        });
        let tool = input(
            &root,
            json!({"tool_name": "Bash", "tool_input": {"command": "ls"}}),
        );
        let out: Value = serde_json::from_str(&handle("tool-done", &tool).unwrap()).unwrap();
        assert_eq!(out["hookSpecificOutput"]["hookEventName"], "PostToolUse");
        assert_eq!(out["hookSpecificOutput"]["additionalContext"], told);
        // A failed call's hook is answered under its own event's name: Claude Code runs it for
        // PostToolUseFailure, and an answer named PostToolUse is one it didn't ask for (Codex's
        // review of batch 2, 15).
        let failed: Value = serde_json::from_str(&handle("tool-failed", &tool).unwrap()).unwrap();
        assert_eq!(
            failed["hookSpecificOutput"]["hookEventName"],
            "PostToolUseFailure"
        );
        assert_eq!(failed["hookSpecificOutput"]["additionalContext"], told);
        assert_eq!(
            handle("prompt", &input(&root, json!({"prompt": "go on"}))),
            None
        );
        OWN_NAME.with(|name| *name.borrow_mut() = None);
        assert_eq!(answering.join().unwrap(), ["lead-1", "lead-1", "lead-1"]);
    }

    /// Ask Agent on one comment's card types that comment in, and its prompt goes alone: the
    /// hook asks whether the prompt is one sent that way and, told so, hands the agent nothing
    /// else. Another prompt still carries what waits.
    #[test]
    fn a_comment_asked_on_its_own_goes_alone() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let shared: SharedComments = Arc::new(std::sync::Mutex::new(vec![comment()]));
        let server = start(&root, shared.clone()).unwrap();
        let alone = "Comment 2 on note.md line 1, about \"ICL\": what is it?";
        let answering = std::thread::spawn(move || {
            let mut asked = Vec::new();
            while let Ok(request) = server.requests.recv_timeout(Duration::from_secs(3)) {
                match request {
                    Request::Alone { key, reply } => {
                        asked.push(key);
                        let _ = reply.send(key == crate::prompt_key(alone));
                    }
                    Request::TakeThreads(reply) => {
                        let _ = reply.send("[]".to_string());
                    }
                    _ => {}
                }
            }
            asked
        });
        // The agent may space it differently on the way to its hook.
        let spaced = format!("  {}\n", alone.replace(", about", ",\n about"));
        let hook = input(&root, json!({ "prompt": spaced }));
        assert_eq!(handle("prompt", &hook), None, "nothing else is handed over");
        assert_eq!(
            shared.lock().unwrap().len(),
            1,
            "the review's comment waits"
        );
        let other = input(&root, json!({"prompt": "carry on"}));
        let output = handle("prompt", &other).expect("the next prompt carries it");
        assert!(output.contains("a.rs line 3: why?"), "{output}");
        assert!(shared.lock().unwrap().is_empty());
        let asked = answering.join().unwrap();
        assert_eq!(asked.len(), 2, "each prompt asked once: {asked:?}");
    }

    #[test]
    fn plan_decision_reaches_the_hook() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let server = start(&root, Arc::default()).unwrap();
        let hook = input(&root, json!({"tool_input": {"plan": "# Plan\n"}}));
        let waiting = std::thread::spawn(move || handle("plan", &hook));
        loop {
            match server
                .requests
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
            {
                Request::Plan { path, reply } => {
                    assert_eq!(std::fs::read_to_string(path).unwrap(), "# Plan\n");
                    reply
                        .send(Decision::SendBack("Split step two".into()))
                        .unwrap();
                    break;
                }
                _ => continue,
            }
        }
        let output = waiting.join().unwrap().unwrap();
        let parsed: Value = serde_json::from_str(&output).unwrap();
        let answer = &parsed["hookSpecificOutput"];
        assert_eq!(answer["hookEventName"], "PermissionRequest");
        assert_eq!(answer["decision"]["behavior"], "deny");
        assert_eq!(answer["decision"]["message"], "Split step two");
    }

    #[test]
    fn a_plan_after_an_approved_one_starts_at_version_one() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let server = start(&root, Arc::default()).unwrap();
        // Sent back once, approved, then a new plan in the same session.
        let answers = [
            ("# One\n", Decision::SendBack("Fewer steps".into())),
            ("# One, shorter\n", Decision::Approve(None)),
            ("# Two\n", Decision::SendBack("Later".into())),
        ];
        let mut held = Vec::new();
        for (plan, decision) in answers {
            let hook = input(&root, json!({"tool_input": {"plan": plan}}));
            let waiting = std::thread::spawn(move || handle("plan", &hook));
            loop {
                if let Request::Plan { path, reply } = server
                    .requests
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap()
                {
                    let versions = (1..)
                        .map(|v| path.with_file_name(format!("Plan v{v}.md")))
                        .take_while(|p| p.exists())
                        .count();
                    held.push((path, versions));
                    reply.send(decision).unwrap();
                    break;
                }
            }
            waiting.join().unwrap();
        }
        assert_eq!(held[1].1, 1, "sent back, so the second is version 2");
        assert_eq!(held[2].1, 0, "after approval, a new plan is version 1");
        let away = held[2].0.with_file_name("Approved 1");
        let read = |name: &str| std::fs::read_to_string(away.join(name)).unwrap();
        assert_eq!(
            read("Plan.md"),
            "# One, shorter\n",
            "the approved plan is put away"
        );
        assert_eq!(read("Plan v1.md"), "# One\n");
    }

    /// Runs a hook on a thread, and answers the plan it holds with `decision`.
    fn answered(
        agent: &'static str,
        kind: &'static str,
        hook: String,
        decision: Decision,
    ) -> (Option<String>, String) {
        let root = hook_root(&hook);
        let server = start(&root, Arc::default()).unwrap();
        let waiting = std::thread::spawn(move || handle_for(agent, kind, &hook));
        loop {
            if let Request::Plan { path, reply } = server
                .requests
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
            {
                let held = std::fs::read_to_string(path).unwrap();
                reply.send(decision).unwrap();
                return (waiting.join().unwrap(), held);
            }
        }
    }

    fn hook_root(hook: &str) -> PathBuf {
        let parsed: Value = serde_json::from_str(hook).unwrap();
        PathBuf::from(parsed["cwd"].as_str().unwrap())
    }

    fn gemini_plan(root: &Path, text: &str) -> String {
        let plan = root.join("plan.md");
        std::fs::write(&plan, text).unwrap();
        input(root, json!({"tool_input": {"plan_path": plan}}))
    }

    #[test]
    fn gemini_is_held_at_leaving_plan_mode_and_told_what_to_change() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let hook = gemini_plan(&root, "# G\n");
        let sent = Decision::SendBack("Fewer steps".into());
        let (output, held) = answered("Gemini", "plan", hook, sent);
        assert_eq!(held, "# G\n");
        let parsed: Value = serde_json::from_str(&output.unwrap()).unwrap();
        assert_eq!(parsed["decision"], "deny");
        assert_eq!(parsed["reason"], "Fewer steps");
    }

    #[test]
    fn an_edit_to_geminis_plan_goes_back_in_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let hook = gemini_plan(&root, "# Old\n");
        let edited = Decision::Approve(Some("# New\n".into()));
        let (output, _) = answered("Gemini", "plan", hook, edited);
        let parsed: Value = serde_json::from_str(&output.unwrap()).unwrap();
        assert_eq!(parsed["decision"], "allow");
        assert_eq!(
            std::fs::read_to_string(root.join("plan.md")).unwrap(),
            "# New\n"
        );
    }

    /// A plan whose steps went to the harness's roles is approved through a hook as any other,
    /// its edit kept: what went where is typed into the agent's tab, not lost with the answer.
    #[test]
    fn a_plan_given_out_to_roles_is_still_approved_through_a_hook() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let hook = gemini_plan(&root, "# Old\n");
        let handed = Decision::Handed(Some("# New\n".into()), "Step 1 went to codex-1".into());
        let (output, _) = answered("Gemini", "plan", hook, handed);
        let parsed: Value = serde_json::from_str(&output.unwrap()).unwrap();
        assert_eq!(parsed["decision"], "allow");
        assert_eq!(
            std::fs::read_to_string(root.join("plan.md")).unwrap(),
            "# New\n"
        );
        // As the socket says it, and `cellix plan` reads it.
        let (verdict, text, handed) =
            crate::plan_answer("approve \"# New\\n\"\t\"Step 1 went to codex-1\"");
        assert_eq!(verdict, "approve");
        assert_eq!(text.as_deref(), Some("# New\n"));
        assert_eq!(handed.as_deref(), Some("Step 1 went to codex-1"));
        assert_eq!(
            crate::plan_answer("approve"),
            ("approve".into(), None, None)
        );
    }

    #[test]
    fn a_plan_from_codex_is_held_when_its_turn_ends() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let message = "Here it is.\n\n<proposed_plan>\n# C\n</proposed_plan>\n";
        let hook = input(&root, json!({"last_assistant_message": message}));
        let sent = Decision::SendBack("Say why".into());
        let (output, held) = answered("Codex", "stop", hook, sent);
        assert_eq!(held, "# C");
        let parsed: Value = serde_json::from_str(&output.unwrap()).unwrap();
        assert_eq!(parsed["decision"], "block");
        assert_eq!(parsed["reason"], "Say why");
    }

    #[test]
    fn approving_a_codex_plan_with_changes_hands_them_over() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let message = "<proposed_plan>\n# C\n</proposed_plan>";
        let hook = input(&root, json!({"last_assistant_message": message}));
        let changed = "# C\n\n## Reviewer notes\n- Keep the old API.".to_string();
        let (output, _) = answered("Codex", "stop", hook, Decision::Approve(Some(changed)));
        let parsed: Value = serde_json::from_str(&output.unwrap()).unwrap();
        assert_eq!(parsed["decision"], "block");
        assert!(
            parsed["reason"]
                .as_str()
                .unwrap()
                .contains("Keep the old API.")
        );
    }

    #[test]
    fn approving_a_codex_plan_lets_its_turn_end() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let message = "<proposed_plan>\n# C\n</proposed_plan>";
        let hook = input(&root, json!({"last_assistant_message": message}));
        let (output, _) = answered("Codex", "stop", hook, Decision::Approve(None));
        assert_eq!(output, None);
    }

    #[test]
    fn an_ordinary_codex_turn_isnt_held() {
        assert_eq!(proposed_plan("Done, the tests pass."), None);
        assert_eq!(proposed_plan("<proposed_plan>cut off"), None);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let _server = start(&root, Arc::default()).unwrap();
        let hook = input(&root, json!({"last_assistant_message": "All done."}));
        assert_eq!(handle_for("Codex", "stop", &hook), None);
    }

    #[test]
    fn plan_hooks_are_given_time_for_a_person_to_read() {
        let hooks = |text: &str| serde_json::from_str::<Value>(text).unwrap();
        let gemini = hooks(include_str!(
            "../../cellix/integrations/gemini/hooks/hooks.json"
        ));
        let before = &gemini["hooks"]["BeforeTool"][0];
        assert_eq!(before["matcher"], "exit_plan_mode");
        assert_eq!(
            before["hooks"][0]["timeout"], 86_400_000,
            "Gemini counts milliseconds"
        );
        let codex = hooks(include_str!(
            "../../cellix/integrations/codex/hooks/hooks.json"
        ));
        assert_eq!(codex["hooks"]["Stop"][0]["hooks"][0]["timeout"], 86_400);
    }

    #[test]
    fn an_edited_plan_is_written_only_to_claude_codes_own_plan_file() {
        let dir = tempfile::tempdir().unwrap();
        let plans = dir.path().join(".claude/plans");
        std::fs::create_dir_all(&plans).unwrap();
        let plan = plans.join("refunds.md");
        std::fs::write(&plan, "# Old").unwrap();
        assert!(write_plan_file(&plan, "# New", &plans));
        assert_eq!(std::fs::read_to_string(&plan).unwrap(), "# New");
        // Nothing outside its plans folder, nothing that isn't there yet, and no other kind.
        let settings = dir.path().join(".claude/settings.json");
        std::fs::write(&settings, "{}").unwrap();
        assert!(!write_plan_file(&settings, "# New", &plans));
        assert!(!write_plan_file(
            &plans.join("../settings.json"),
            "x",
            &plans
        ));
        assert!(!write_plan_file(&plans.join("new.md"), "x", &plans));
        assert!(!plans.join("new.md").exists());
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), "{}");
        // A Gemini plan path must be a Markdown file that's really there.
        assert!(is_plain_markdown(&plan));
        assert!(!is_plain_markdown(&settings));
        #[cfg(unix)]
        {
            let link = plans.join("link.md");
            std::os::unix::fs::symlink(&settings, &link).unwrap();
            assert!(!is_plain_markdown(&link));
            assert!(!write_plan_file(&link, "x", &plans));
        }
    }

    #[test]
    fn an_edited_plan_is_approved_as_edited() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let server = start(&root, Arc::default()).unwrap();
        let hook = input(
            &root,
            json!({"tool_input": {"plan": "# Old", "planFilePath": "/p.md"}}),
        );
        let waiting = std::thread::spawn(move || handle("plan", &hook));
        loop {
            if let Request::Plan { reply, .. } = server
                .requests
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
            {
                reply.send(Decision::Approve(Some("# New".into()))).unwrap();
                break;
            }
        }
        let output = waiting.join().unwrap().unwrap();
        let parsed: Value = serde_json::from_str(&output).unwrap();
        let answer = &parsed["hookSpecificOutput"]["decision"];
        assert_eq!(answer["behavior"], "allow");
        assert_eq!(answer["updatedInput"]["plan"], "# New");
        assert_eq!(answer["updatedInput"]["planFilePath"], "/p.md");
    }

    #[test]
    fn events_carry_the_agents_name() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let server = start(&root, Arc::default()).unwrap();
        handle_for("Codex", "session-start", &input(&root, json!({})));
        match server
            .requests
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
        {
            Request::Agent(event) => assert_eq!(event.agent, "Codex"),
            other => panic!("{other:?}"),
        }
    }

    /// A prompt tells Cellix what was asked, its first line that says anything, so a tab
    /// whose agent's title is only its program's name can go by it. A command names nothing.
    #[test]
    fn a_prompt_tells_cellix_what_was_asked() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let server = start(&root, Arc::default()).unwrap();
        let asked_of = |prompt: &str| {
            handle_for("Codex", "prompt", &input(&root, json!({"prompt": prompt})));
            loop {
                match server
                    .requests
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap()
                {
                    Request::Agent(event) => return event,
                    _ => continue,
                }
            }
        };
        let event = asked_of("\n  Fix the   login redirect\nand its test");
        assert_eq!(event.state, AgentState::Working);
        assert_eq!(event.prompt, "Fix the login redirect");
        assert_eq!(asked_of("/clear").prompt, "", "a command names nothing");
        let long = "word ".repeat(40);
        let cut = asked_of(&long).prompt;
        assert_eq!(cut.chars().count(), ASKED_LENGTH + 1, "{cut}");
        assert!(cut.ends_with('…'));
        // Every other piece of news carries no prompt.
        handle_for("Codex", "stop", &input(&root, json!({})));
        let stop = loop {
            match server
                .requests
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
            {
                Request::Agent(event) => break event,
                _ => continue,
            }
        };
        assert_eq!(stop.prompt, "");
    }

    #[test]
    fn a_failed_command_is_read_from_the_result() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let server = start(&root, Arc::default()).unwrap();
        let run = input(
            &root,
            json!({"tool_input": {"command": "cargo test"},
                   "tool_response": {"returnDisplay": "boom", "error": "exit 1"}}),
        );
        handle_for("Gemini", "tool-done", &run);
        let run = next_test(&server);
        assert!(!run.passed);
        assert_eq!(run.output, "boom");
    }

    #[test]
    fn test_runs_are_reported_and_other_commands_are_not() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let server = start(&root, Arc::default()).unwrap();
        let other = input(&root, json!({"tool_input": {"command": "ls"}}));
        handle("tool-done", &other);
        let run = input(
            &root,
            json!({"tool_input": {"command": "cargo test"}, "tool_response": {"stdout": "ok"}}),
        );
        handle("tool-failed", &run);
        // The first test run to arrive is the second command's: `ls` only says it's working.
        let run = next_test(&server);
        assert_eq!(run.command, "cargo test");
        assert!(!run.passed);
    }

    /// The next test run reported, past news of the agent working, which every tool sends.
    fn next_test(server: &Server) -> TestRun {
        loop {
            match server
                .requests
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
            {
                Request::Test(run) => return run,
                Request::Agent(event) => assert_eq!(event.state, AgentState::Working),
                other => panic!("{other:?}"),
            }
        }
    }

    /// The next news of an agent, or None if nothing comes for a while.
    fn next_event(server: &Server, wait: Duration) -> Option<AgentEvent> {
        match server.requests.recv_timeout(wait) {
            Ok(Request::Agent(event)) => Some(event),
            Ok(other) => panic!("{other:?}"),
            Err(_) => None,
        }
    }

    #[test]
    fn only_a_request_counts_as_needing_you() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let server = start(&root, Arc::default()).unwrap();
        // Claude Code's reminder after an idle turn asks for nothing: it says the agent is
        // waiting, which after an interrupt nothing else does.
        let idle = "Claude is waiting for your input";
        handle(
            "notify",
            &input(
                &root,
                json!({"notification_type": "idle_prompt", "message": idle}),
            ),
        );
        let event = next_event(&server, Duration::from_secs(5)).unwrap();
        assert_eq!(
            (event.state, event.detail.as_str()),
            (AgentState::Idle, "Waiting for you")
        );
        // Nor does the reminder without its type, a sign-in, or a question already answered,
        // and none is told.
        handle("notify", &input(&root, json!({"message": idle})));
        for kind in [
            "auth_success",
            "elicitation_complete",
            "elicitation_response",
        ] {
            handle(
                "notify",
                &input(&root, json!({"notification_type": kind, "message": "Done"})),
            );
        }
        // A permission prompt is, and comes first.
        let asking = "Claude needs your permission to use Bash";
        handle(
            "notify",
            &input(
                &root,
                json!({"notification_type": "permission_prompt", "message": asking}),
            ),
        );
        let event = next_event(&server, Duration::from_secs(5)).unwrap();
        assert_eq!(
            (event.state, event.detail.as_str()),
            (AgentState::NeedsYou, asking)
        );
        // Codex asks through its permission hook, with the command and no words of its own.
        let codex = input(
            &root,
            json!({"tool_name": "Bash", "tool_input": {"command": "cargo publish"}}),
        );
        handle_for("Codex", "notify", &codex);
        let event = next_event(&server, Duration::from_secs(5)).unwrap();
        assert_eq!(event.state, AgentState::NeedsYou);
        assert_eq!(event.detail, "Codex asks to run cargo publish");
        // Gemini says what kind of notification it sends.
        let gemini = input(
            &root,
            json!({"notification_type": "ToolPermission", "message": "Allow rm?"}),
        );
        handle_for("Gemini", "notify", &gemini);
        assert_eq!(
            next_event(&server, Duration::from_secs(5)).unwrap().state,
            AgentState::NeedsYou
        );
        assert_eq!(next_event(&server, Duration::from_millis(300)), None);
    }

    /// Claude Code's PreCompact says the agent compacts its context: by itself as it filled,
    /// or as asked with `/compact`. It's at work meanwhile (to-do 27).
    #[test]
    fn compacting_is_told_as_it_starts() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let server = start(&root, Arc::default()).unwrap();
        handle("compact", &input(&root, json!({"trigger": "auto"})));
        let event = next_event(&server, Duration::from_secs(5)).unwrap();
        assert_eq!(
            (event.state, event.detail.as_str()),
            (AgentState::Working, COMPACTING)
        );
        handle("compact", &input(&root, json!({"trigger": "manual"})));
        let event = next_event(&server, Duration::from_secs(5)).unwrap();
        assert_eq!(event.detail, COMPACTING_ASKED);
    }

    /// A notification that says only that the agent asks is told with what it asks, from the
    /// call its transcript ends on: "Claude Code needs your permission" said not what for, so
    /// Notifications and the terminal's notification didn't either (to-do 63). A call already
    /// answered isn't taken for the one it waits on.
    #[test]
    fn a_vague_permission_says_what_it_asks_from_the_transcript() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let server = start(&root, Arc::default()).unwrap();
        let transcript = root.join("s1.jsonl");
        let call = |id: &str, command: &str| {
            json!({"type": "assistant", "message": {"content": [
                {"type": "text", "text": "Publishing."},
                {"type": "tool_use", "id": id, "name": "Bash", "input": {"command": command}},
            ]}})
            .to_string()
        };
        let result = json!({"type": "user", "message": {"content": [
            {"type": "tool_result", "tool_use_id": "t1", "content": "ok"},
        ]}})
        .to_string();
        let lines = [
            call("t1", "cargo test"),
            result,
            call("t2", "cargo publish"),
        ];
        std::fs::write(&transcript, lines.join("\n") + "\n").unwrap();
        let vague = |message: &str| {
            input(
                &root,
                json!({"notification_type": "permission_prompt", "message": message,
                       "transcript_path": transcript}),
            )
        };
        handle("notify", &vague("Claude Code needs your permission"));
        let event = next_event(&server, Duration::from_secs(5)).unwrap();
        assert_eq!(event.state, AgentState::NeedsYou);
        assert_eq!(event.detail, "Claude Code asks to run cargo publish");
        // Claude Code's own words name the tool and not the command: the call says the rest.
        handle("notify", &vague("Claude needs your permission to use Bash"));
        let event = next_event(&server, Duration::from_secs(5)).unwrap();
        assert_eq!(event.detail, "Claude Code asks to run cargo publish");
        // A file's edit says the file.
        let edit = json!({"type": "assistant", "message": {"content": [
            {"type": "tool_use", "id": "t3", "name": "Edit",
             "input": {"file_path": "src/queue.rs", "old_string": "a", "new_string": "b"}},
        ]}});
        std::fs::write(&transcript, edit.to_string() + "\n").unwrap();
        handle("notify", &vague("Claude needs your permission to use Edit"));
        let event = next_event(&server, Duration::from_secs(5)).unwrap();
        assert_eq!(event.detail, "Claude Code asks to use Edit on src/queue.rs");
        // Its last call answered, the words stay as they came.
        let mut done = vec![call("t1", "cargo test")];
        done.push(
            json!({"type": "user", "message": {"content": [
                {"type": "tool_result", "tool_use_id": "t1", "content": "ok"},
            ]}})
            .to_string(),
        );
        std::fs::write(&transcript, done.join("\n") + "\n").unwrap();
        handle("notify", &vague("Claude needs your permission to use Bash"));
        let event = next_event(&server, Duration::from_secs(5)).unwrap();
        assert_eq!(event.detail, "Claude needs your permission to use Bash");
    }

    #[test]
    fn a_turn_the_api_cut_short_is_not_left_working() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let server = start(&root, Arc::default()).unwrap();
        // Claude Code's StopFailure, where a Stop would have come.
        handle(
            "stop-failed",
            &input(&root, json!({"error_type": "rate_limit"})),
        );
        let event = next_event(&server, Duration::from_secs(5)).unwrap();
        assert_eq!(
            (event.state, event.detail.as_str()),
            (AgentState::Idle, "Stopped: rate limit")
        );
        // And an elicitation is a question, as a permission prompt is.
        let asking = json!({"notification_type": "elicitation_dialog", "message": "Which port?"});
        handle("notify", &input(&root, asking));
        let event = next_event(&server, Duration::from_secs(5)).unwrap();
        assert_eq!(event.state, AgentState::NeedsYou);
    }

    #[test]
    fn a_tool_that_ran_means_the_request_was_answered() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let server = start(&root, Arc::default()).unwrap();
        let asking = json!({"notification_type": "permission_prompt", "message": "Claude needs your permission to use Edit"});
        handle("notify", &input(&root, asking));
        let event = next_event(&server, Duration::from_secs(5)).unwrap();
        assert_eq!(event.state, AgentState::NeedsYou);
        // On Unix, it says which process it is, so one that's gone can be let go.
        assert_eq!(event.pid.is_some(), cfg!(unix));
        // Approved in the agent, the tool runs, and its hook says the agent is working.
        let edited = json!({"tool_name": "Edit", "tool_input": {"file_path": "notes.txt"}});
        handle("tool-done", &input(&root, edited));
        let event = next_event(&server, Duration::from_secs(5)).unwrap();
        assert_eq!(event.state, AgentState::Working);
    }

    /// Claude Code's newer task tools say one task at a time: each is a to-do of the
    /// workspace's, found again by the id its own task id gives, and an update to one made
    /// before Cellix heard of it brings it in.
    #[test]
    fn claude_codes_tasks_are_the_workspaces_to_dos() {
        use cellix_review::todos::{self, State};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir(root.join(".git")).unwrap();
        let call = |tool: &str, given: Value, said: Value| {
            let call = json!({"tool_name": tool, "tool_input": given, "tool_response": said});
            handle("tool-done", &input(&root, call));
        };
        call(
            "TaskCreate",
            json!({"subject": "Read the sort", "description": "The quick one", "activeForm": "Reading the sort"}),
            json!({"task": {"id": "1", "subject": "Read the sort"}}),
        );
        call(
            "TaskCreate",
            json!({"subject": "Swap the lists"}),
            json!({"task": {"id": "2", "subject": "Swap the lists"}}),
        );
        let items = todos::list(&root);
        assert_eq!(items.len(), 2, "{items:?}");
        assert_eq!(items[0].text, "Read the sort");
        assert_eq!(items[0].description, "The quick one");
        assert_eq!(
            (items[0].owner.as_str(), items[0].source.as_str()),
            ("Claude Code", "claude:s1")
        );
        assert_eq!(items[0].state, State::Todo);
        assert_eq!((items[0].number, items[1].number), (1, 2));

        // Updates find their task: started, finished, renamed, deleted.
        call(
            "TaskUpdate",
            json!({"taskId": "1", "status": "in_progress"}),
            json!({"success": true}),
        );
        assert_eq!(todos::list(&root)[0].state, State::Doing);
        call(
            "TaskUpdate",
            json!({"taskId": "1", "status": "completed"}),
            json!({"success": true}),
        );
        call(
            "TaskUpdate",
            json!({"taskId": "2", "subject": "Swap both lists"}),
            json!({"success": true}),
        );
        let items = todos::list(&root);
        assert_eq!(items[0].state, State::Done);
        assert_eq!(items[1].text, "Swap both lists");
        call(
            "TaskUpdate",
            json!({"taskId": "2", "status": "deleted"}),
            json!({"success": true}),
        );
        assert_eq!(todos::list(&root).len(), 1);

        // A task made before Cellix was there comes in with its first update that says its
        // words, and one that says only a state waits for that.
        call(
            "TaskUpdate",
            json!({"taskId": "7", "status": "in_progress"}),
            json!({"success": true}),
        );
        assert_eq!(todos::list(&root).len(), 1);
        call(
            "TaskUpdate",
            json!({"taskId": "7", "subject": "Run the tests", "status": "in_progress"}),
            json!({"success": true}),
        );
        let items = todos::list(&root);
        assert_eq!(items.len(), 2);
        assert_eq!(
            (items[1].text.as_str(), items[1].state),
            ("Run the tests", State::Doing)
        );
        // A second create for the same task adds nothing.
        call(
            "TaskCreate",
            json!({"subject": "Read the sort"}),
            json!({"task": {"id": "1"}}),
        );
        assert_eq!(todos::list(&root).len(), 2);
    }

    /// An agent starting in the pane is told what's left on the list: how many, how many
    /// urgent, and the first by priority with their numbers, never more than a few.
    #[test]
    fn an_agent_starting_is_told_what_is_left_to_do() {
        use cellix_review::todos::{self, Priority, State};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(open_todos(root), "", "nothing open, nothing said");
        let add = |text: &str, priority: Priority| {
            todos::add_new(
                root,
                todos::New {
                    text,
                    owner: "you",
                    source: "you",
                    priority,
                    ..Default::default()
                },
            )
            .unwrap()
        };
        add("Write the notes", Priority::None);
        let crash = add("Fix the crash", Priority::Urgent);
        add("Tidy the menu", Priority::Low);
        let done = add("Read the sort", Priority::High);
        add("Name the release", Priority::High);
        todos::set(root, &done, State::Done).unwrap();
        todos::set(root, &crash, State::Doing).unwrap();
        let said = open_todos(root);
        assert_eq!(
            said,
            "- The list has 4 open to-dos, 1 urgent: #2 Fix the crash (urgent, under way); \
             #5 Name the release (high); #3 Tidy the menu (low), and more. `cellix todo list` \
             shows them all.\n"
        );
        let context = in_cellix("Claude Code", Some("claude-2"), &said, None).unwrap();
        let context: Value = serde_json::from_str(&context).unwrap();
        let words = context["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap();
        assert!(words.ends_with(&said), "{words}");
        assert!(words.contains("`cellix todo` keeps the workspace's shared to-do list."));
    }

    #[test]
    fn claude_codes_to_dos_are_written_as_a_replace() {
        use cellix_review::todos::{self, State};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        // The rule finds a repository's top by `.git`: this is the folder a Cellix serving
        // it would keep its log in.
        std::fs::create_dir(root.join(".git")).unwrap();
        let write = |todos: serde_json::Value| {
            let call = json!({"tool_name": "TodoWrite", "tool_input": {"todos": todos}});
            handle("tool-done", &input(&root, call));
        };
        write(json!([
            {"content": "Read the sort", "status": "completed", "activeForm": "Reading the sort"},
            {"content": "Swap the lists", "status": "in_progress", "activeForm": "Swapping the lists"},
            {"content": "Run the tests", "status": "pending", "activeForm": "Running the tests"},
        ]));
        let items = todos::list(&root);
        assert_eq!(items.len(), 3, "{items:?}");
        assert_eq!(items[0].text, "Read the sort");
        assert_eq!(items[0].state, State::Done);
        assert_eq!(items[0].owner, "Claude Code");
        assert_eq!(items[0].source, "claude:s1");
        assert_eq!(items[1].state, State::Doing);
        assert_eq!(items[1].active, "Swapping the lists");
        assert_eq!(items[2].state, State::Todo);
        // Each is numbered in the workspace's one sequence, as the log writes it.
        let numbers: Vec<u64> = items.iter().map(|item| item.number).collect();
        assert_eq!(numbers, [1, 2, 3]);
        assert!(
            items.iter().all(|item| item.kept),
            "the numbers are written"
        );

        // The next list keeps the item it still has, with its id; the one gone goes; a new
        // one arrives.
        let first = items[0].id.clone();
        write(json!([
            {"content": "Read the sort", "status": "pending", "activeForm": "Reading the sort"},
            {"content": "Write the notes", "status": "pending", "activeForm": "Writing the notes"},
        ]));
        let items = todos::list(&root);
        assert_eq!(items.len(), 2, "{items:?}");
        assert_eq!(items[0].id, first);
        assert_eq!(items[0].state, State::Todo);
        assert_eq!(items[1].text, "Write the notes");
        // The kept item keeps its number, and so does the second, matched by its place in the
        // list as a rename is: the merge keeps its id, and the number goes with the id.
        assert_eq!((items[0].number, items[1].number), (1, 2));
        // A third, new, takes the next number: the third's 3 is retired with it.
        write(json!([
            {"content": "Read the sort", "status": "pending", "activeForm": "Reading the sort"},
            {"content": "Write the notes", "status": "pending", "activeForm": "Writing the notes"},
            {"content": "Tag the release", "status": "pending", "activeForm": "Tagging it"},
        ]));
        let items = todos::list(&root);
        assert_eq!(items.len(), 3, "{items:?}");
        assert_eq!(items[2].number, 4, "{items:?}");
        assert_eq!(items[0].id, first, "{items:?}");

        // A call that failed, and one whose list isn't what it should be, write nothing.
        let log = root.join(".cellix/todos.jsonl");
        let before = std::fs::read(&log).unwrap();
        let failed = json!({"tool_name": "TodoWrite", "tool_input": {"todos": []}});
        handle("tool-failed", &input(&root, failed));
        assert_eq!(std::fs::read(&log).unwrap(), before);
        write(json!([{"content": 3, "status": "pending"}]));
        assert_eq!(std::fs::read(&log).unwrap(), before);
    }

    /// What an agent changes is logged for the audit trail with who it was: a file it edited
    /// or wrote, the files a patch touched, and the commit a `git commit` it ran made. A
    /// call that only reads, or that failed, logs nothing (to-do 29).
    #[test]
    fn an_agents_changes_and_commits_are_logged_for_the_audit_trail() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let git = |args: &[&str]| {
            let status = Command::new("git").arg("-C").arg(&root).args(args).status();
            assert!(status.unwrap().success());
        };
        git(&["init", "-q"]);
        std::fs::write(root.join("a.rs"), "fn a() {}\n").unwrap();
        let tool =
            |name: &str, args: Value| input(&root, json!({"tool_name": name, "tool_input": args}));
        handle(
            "tool-done",
            &tool("Edit", json!({"file_path": root.join("a.rs")})),
        );
        handle(
            "tool-done",
            &tool("Read", json!({"file_path": root.join("a.rs")})),
        );
        handle("tool-failed", &tool("Write", json!({"file_path": "b.rs"})));
        let patch = "*** Begin Patch\n*** Update File: src/c.rs\n@@\n-a\n+b\n*** End Patch\n";
        handle_for(
            "Codex",
            "tool-done",
            &tool("apply_patch", json!({"command": ["apply_patch", patch]})),
        );
        handle_for(
            "Codex",
            "tool-done",
            &tool("apply_patch", json!({"input": patch})),
        );
        git(&["add", "."]);
        git(&[
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.com",
            "commit",
            "-qm",
            "a",
        ]);
        let made = cellix_review::head(&root).unwrap();
        let commit = "git add -A && git commit -m 'Add a'";
        handle("tool-done", &tool("Bash", json!({"command": commit})));
        let trail = tasks::trail(&root);
        assert_eq!(trail.files["a.rs"].agent, "Claude Code", "{trail:?}");
        assert_eq!(trail.files["src/c.rs"].agent, "Codex", "{trail:?}");
        assert!(!trail.files.contains_key("b.rs"), "it failed");
        assert_eq!(
            trail.commit(&made[..7]).map(|t| t.agent.as_str()),
            Some("Claude Code")
        );
        assert!(commits("cd x && git -c a=b commit -m y"));
        assert!(!commits("git log --grep commit"), "a word in a log search");
    }

    #[test]
    fn an_agents_work_is_logged_for_the_task_view() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let git = |args: &[&str]| {
            let status = Command::new("git").arg("-C").arg(&root).args(args).status();
            assert!(status.unwrap().success());
        };
        git(&["init", "-q"]);
        std::fs::write(root.join("a.rs"), "fn a() {}\n").unwrap();
        git(&["add", "."]);
        git(&[
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.com",
            "commit",
            "-qm",
            "a",
        ]);
        let server = start(&root, Arc::default()).unwrap();
        handle(
            "prompt",
            &input(&root, json!({"prompt": "Add a refund route"})),
        );
        // Plans sent back once and then approved, as the reviewer answers them.
        for decision in [
            Decision::SendBack("Only paid orders".into()),
            Decision::Approve(None),
        ] {
            let hook = input(&root, json!({"tool_input": {"plan": "# Refunds\n"}}));
            let waiting = std::thread::spawn(move || handle("plan", &hook));
            loop {
                let request = server
                    .requests
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap();
                if let Request::Plan { reply, .. } = request {
                    reply.send(decision).unwrap();
                    break;
                }
            }
            waiting.join().unwrap();
        }
        let run = input(
            &root,
            json!({"tool_input": {"command": "cargo test"}, "tool_response": {"stdout": "FAILED"}}),
        );
        handle("tool-failed", &run);

        let events = tasks::load(&root);
        let found = tasks::tasks(&events, |_| None);
        assert_eq!(found.len(), 1, "{events:?}");
        let task = &found[0];
        assert_eq!(
            (task.name.as_str(), task.agent.as_str()),
            ("Add a refund route", "Claude Code")
        );
        let turn = task.turns().next().unwrap();
        assert!(
            turn.commit.is_some(),
            "the prompt is logged with its checkpoint"
        );
        assert_eq!(turn.tests.len(), 1);
        assert!(!turn.tests[0].passed);
        let outcomes: Vec<&tasks::Outcome> = task.plans().map(|p| &p.outcome).collect();
        assert_eq!(
            outcomes[0],
            &tasks::Outcome::SentBack("Only paid orders".into())
        );
        assert!(matches!(outcomes[1], tasks::Outcome::Approved(Some(_))));
        // The log stays out of the project's changes.
        let ignore = std::fs::read_to_string(root.join(".cellix/.gitignore")).unwrap();
        assert!(ignore.contains("tasks.jsonl"));
    }

    /// OpenCode's plugin, Copilot CLI's hooks and Cursor's, each sending what its own docs say
    /// it sends: the same news reaches Cellix, under each one's own session.
    #[test]
    fn opencode_copilot_and_cursor_report_through_the_same_hooks() {
        use AgentState::{Idle, NeedsYou, Working};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let shared: SharedComments = Arc::default();
        let server = start(&root, shared.clone()).unwrap();
        let news = || {
            let event = next_event(&server, Duration::from_secs(5)).unwrap();
            (event.agent, event.session, event.state, event.detail)
        };
        let with = |base: Value, extra: Value| {
            let mut value = base;
            let fields = extra.as_object().unwrap().clone();
            value.as_object_mut().unwrap().extend(fields);
            value.to_string()
        };

        // Copilot CLI, its hooks named as Claude Code's are, which gets it to send `session_id`.
        let copilot = |extra| {
            let base =
                json!({"session_id": "cp-1", "timestamp": "2026-11-17T12:00:00Z", "cwd": root});
            with(base, extra)
        };
        let asking = json!({"hook_event_name": "Notification", "notification_type": "permission_prompt",
                            "message": "Allow cargo publish?"});
        handle_for("Copilot", "notify", &copilot(asking));
        let asked = (
            "Copilot".into(),
            "cp-1".into(),
            NeedsYou,
            "Allow cargo publish?".into(),
        );
        assert_eq!(news(), asked);
        let idle = json!({"hook_event_name": "Notification", "notification_type": "agent_idle"});
        handle_for("Copilot", "notify", &copilot(idle));
        assert_eq!(news().2, Idle);
        let tool = json!({"hook_event_name": "PostToolUse", "tool_name": "bash",
                          "tool_input": {"command": "ls"}, "tool_result": {"result_type": "success"}});
        handle_for("Copilot", "tool-done", &copilot(tool));
        assert_eq!(news().2, Working);
        handle_for(
            "Copilot",
            "stop",
            &copilot(json!({"hook_event_name": "Stop", "stop_reason": "end_turn"})),
        );
        assert_eq!(news().3, "Finished");

        // Cursor names the session `conversation_id`, gives its workspace's folders, and holds
        // a prompt until its hook says go on. It can't be handed comments, so they wait.
        let cursor = |extra| {
            let base = json!({"conversation_id": "cu-1", "generation_id": "g-1", "model": "x",
                              "cursor_version": "2.0", "workspace_roots": [root], "user_email": null});
            with(base, extra)
        };
        shared.lock().unwrap().push(comment());
        let said = handle_for(
            "Cursor",
            "prompt",
            &cursor(json!({"prompt": "Fix it", "attachments": []})),
        );
        assert_eq!(said.as_deref(), Some(r#"{"continue":true}"#));
        assert_eq!(
            news(),
            ("Cursor".into(), "cu-1".into(), Working, "Working".into())
        );
        assert_eq!(shared.lock().unwrap().len(), 1, "the comment waits");
        handle_for(
            "Cursor",
            "stop",
            &cursor(json!({"status": "error", "loop_count": 0})),
        );
        assert_eq!(news().3, "Stopped on an error");
        handle_for(
            "Cursor",
            "stop",
            &cursor(json!({"status": "aborted", "loop_count": 0})),
        );
        assert_eq!(news().3, "Waiting for you");
        handle_for(
            "Cursor",
            "stop",
            &cursor(json!({"status": "completed", "loop_count": 0})),
        );
        assert_eq!(news().3, "Finished");

        // OpenCode's plugin says it's working as it starts on something.
        handle_for(
            "OpenCode",
            "working",
            &input(&root, json!({"session_id": "oc-1"})),
        );
        assert_eq!(
            news(),
            ("OpenCode".into(), "oc-1".into(), Working, "Working".into())
        );
    }

    /// Claude Code says it's asking as the dialog or question shows, from the worker that
    /// asks, and each tool finishing says which worker it was: Cellix holds "needs you" until
    /// the one that asked goes on. Its own notification comes six seconds later, if at all.
    #[test]
    fn claude_code_says_who_asks_as_it_asks() {
        use AgentState::{NeedsYou, Working};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let server = start(&root, Arc::default()).unwrap();
        let news = || {
            let event = next_event(&server, Duration::from_secs(5)).unwrap();
            (event.state, event.detail, event.by)
        };
        let claude = |extra: Value| {
            let mut value = json!({"cwd": root, "session_id": "cc-1"});
            let fields = extra.as_object().unwrap().clone();
            value.as_object_mut().unwrap().extend(fields);
            value.to_string()
        };
        let question = json!({"hook_event_name": "PreToolUse", "tool_name": "AskUserQuestion",
            "tool_input": {"questions": [{"question": "Which database?", "options": []}]}});
        assert_eq!(handle("asks", &claude(question)), None);
        let asked = "Claude Code asks: Which database?".to_string();
        assert_eq!(news(), (NeedsYou, asked, Some(String::new())));

        // A helper's permission dialog, said by the helper.
        let edit = json!({"hook_event_name": "PermissionRequest", "tool_name": "Bash",
            "tool_input": {"command": "rm -r build"}, "agent_id": "a1"});
        assert_eq!(handle("asks", &claude(edit)), None);
        let words = "Claude Code asks to run rm -r build".to_string();
        assert_eq!(news(), (NeedsYou, words, Some("a1".into())));

        // A tool finishing says whose it was.
        let done = json!({"hook_event_name": "PostToolUse", "tool_name": "Read",
            "tool_input": {}, "tool_response": {}, "agent_id": "a2"});
        handle("tool-done", &claude(done));
        assert_eq!(news(), (Working, "Working".into(), Some("a2".into())));

        // A helper ending says so; the agent's own end of a turn is the whole session's.
        let ended = json!({"hook_event_name": "SubagentStop", "agent_id": "a1"});
        handle("helper-ended", &claude(ended));
        assert_eq!(news(), (Working, HELPER_ENDED.into(), Some("a1".into())));
        handle("stop", &claude(json!({"hook_event_name": "Stop"})));
        assert_eq!(news().2, None);

        // The plan has its own hook, and the main agent's SubagentStop has no helper.
        let plan = json!({"hook_event_name": "PermissionRequest", "tool_name": "ExitPlanMode",
            "tool_input": {"plan": "x"}});
        handle("asks", &claude(plan));
        handle(
            "helper-ended",
            &claude(json!({"hook_event_name": "SubagentStop"})),
        );
        assert!(next_event(&server, Duration::from_millis(300)).is_none());
    }

    /// Kiro CLI's hooks, each sent what its docs say it sends: the hook's event, `cwd` and
    /// `session_id`, the prompt in `USER_PROMPT` rather than in the JSON, and a call it's about to
    /// ask the person about as `PermissionRequest`, with the tool and what it's on. Its prompt
    /// hook can't hand it comments, so they wait, and nothing is printed for it to read.
    #[test]
    fn kiro_reports_through_the_same_hooks() {
        use AgentState::{Ended, Idle, NeedsYou, Working};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let shared: SharedComments = Arc::default();
        let server = start(&root, shared.clone()).unwrap();
        let news = || {
            let event = next_event(&server, Duration::from_secs(5)).unwrap();
            assert_eq!(
                (event.agent.as_str(), event.session.as_str()),
                ("Kiro", "f2946a26")
            );
            (event.state, event.detail, event.prompt)
        };
        let kiro = |event: &str, extra: Value| {
            let mut value =
                json!({"hook_event_name": event, "cwd": root, "session_id": "f2946a26"});
            let fields = extra.as_object().unwrap().clone();
            value.as_object_mut().unwrap().extend(fields);
            value.to_string()
        };
        let spawned = kiro("agentSpawn", json!({}));
        assert_eq!(handle_for("Kiro", "session-start", &spawned), None);
        assert_eq!(news().0, Idle);

        // The prompt, from `USER_PROMPT`, names its tab; a prompt in the JSON is kept.
        shared.lock().unwrap().push(comment());
        let submitted = kiro("UserPromptSubmit", json!({}));
        let prompt = with_prompt(&submitted, Some("Add a refund route"));
        assert_eq!(handle_for("Kiro", "prompt", &prompt), None);
        let asked = (Working, "Working".into(), "Add a refund route".into());
        assert_eq!(news(), asked);
        assert_eq!(shared.lock().unwrap().len(), 1, "the comment waits");
        let given = kiro("UserPromptSubmit", json!({"prompt": "Keep this"}));
        assert!(with_prompt(&given, Some("Not this")).contains("Keep this"));
        assert_eq!(with_prompt("not json", Some("x")), "not json");

        // Asking leave to run a command, or to use a tool on a file, needs the person.
        let run = json!({"tool_name": "execute_bash", "tool_input": {"command": "cargo publish"},
                         "permission": {"capability": "shell", "command": "cargo publish"}});
        handle_for("Kiro", "notify", &kiro("PermissionRequest", run));
        let asks = (
            NeedsYou,
            "Kiro asks to run cargo publish".into(),
            String::new(),
        );
        assert_eq!(news(), asks);
        let write = json!({"tool_name": "fs_write", "tool_input": {"content": "…"},
                           "permission": {"capability": "fs_write", "paths": ["src/orders.rs"]}});
        handle_for("Kiro", "notify", &kiro("PermissionRequest", write));
        assert_eq!(news().1, "Kiro asks to use fs_write on src/orders.rs");

        // A tool starting and ending is working; a test run's exit status says how it went.
        let starts = kiro("PreToolUse", json!({"tool_name": "execute_bash"}));
        handle_for("Kiro", "working", &starts);
        assert_eq!(news().0, Working);
        let ran = json!({"tool_name": "execute_bash", "tool_input": {"command": "cargo test"},
                         "tool_response": {"exit_status": "101", "stdout": "error: test failed"}});
        handle_for("Kiro", "tool-done", &kiro("PostToolUse", ran));
        assert!(!next_test(&server).passed, "its exit status");

        handle_for("Kiro", "stop", &kiro("Stop", json!({})));
        assert_eq!(news(), (Idle, "Finished".into(), String::new()));
        handle_for("Kiro", "session-end", &kiro("SessionEnd", json!({})));
        assert_eq!(news().0, Ended);
    }

    /// A test run is a command part that starts with a test program, not any command holding
    /// one of their words: the person's agent built a paper with tectonic and ended with a
    /// `grep`, which Cellix took for a failed test run that needed them.
    #[test]
    fn a_test_run_is_a_part_that_starts_with_a_test_program() {
        let theirs = "S=~/scratch/sem_search/main_pbrev3.eUGmz1; cd artifacts/paper/B && \
            tectonic -X compile --keep-intermediates --outdir build main.tex > $S/build.log 2>&1; \
            echo build=$?; grep -o \"newlabel{paper:contentend}{{[0-9]*}{[0-9]*}\" build/main.aux; \
            cd ../../.. && echo digest jest pytest done";
        assert_eq!(test_part(theirs), None, "a build, not a test run");
        assert!(!is_test_command("cat tests/go test notes.md"));
        assert!(!is_test_command("ls ~/src/cargo test-data"));
        assert_eq!(
            test_part("cd crates/x && cargo test -p x 2>&1 | tail -20").as_deref(),
            Some("cargo test -p x 2>")
        );
        assert_eq!(
            test_part("RUST_LOG=1 env cargo nextest run").as_deref(),
            Some("cargo nextest run")
        );
        assert_eq!(
            test_part("./harness/x verify").as_deref(),
            Some("harness/x verify")
        );
        assert!(is_test_command("pytest -q tests/"));
        assert!(is_test_command("npm test"));
        assert!(is_test_command("time go test ./..."));
    }

    /// A plan isn't written, nor asked about, where another account could have made the folder
    /// the sockets are in: here a link stands in its place (claude-check on 0.40.1, 1).
    #[cfg(unix)]
    #[test]
    fn a_plan_is_never_written_through_a_link_to_the_sockets() {
        const CHILD: &str = "CELLIX_TEST_SOCKETS_OF_ITS_OWN";
        // In a process of its own, as every test here shares one sockets' folder otherwise.
        if std::env::var_os(CHILD).is_none() {
            let tmp = tempfile::Builder::new()
                .prefix("cxf-")
                .tempdir_in("/tmp")
                .unwrap();
            let test = std::thread::current();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", test.name().unwrap()])
                .env(CHILD, "1")
                .env("TMPDIR", tmp.path())
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && said.contains("1 passed"),
                "{said}"
            );
            return;
        }
        let root = std::env::temp_dir().join("work");
        let theirs = std::env::temp_dir().join("theirs");
        std::fs::create_dir(&theirs).unwrap();
        let socket = crate::socket_path(&root);
        std::os::unix::fs::symlink(&theirs, socket.parent().unwrap()).unwrap();
        std::fs::write(&socket, "").unwrap();
        // And the plan's own folder made there first, so nothing but the check stops it.
        let plans = socket.with_extension("").join("s1");
        std::fs::create_dir_all(&plans).unwrap();
        let input = serde_json::json!({"session_id": "s1"});
        assert_eq!(super::review_plan(&[root], &input, "# Plan\n"), None);
        let kept = std::fs::read_dir(&plans).unwrap().count();
        assert_eq!(kept, 0, "the plan went through a link");
    }
}
