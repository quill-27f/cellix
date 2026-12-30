//! An agent that speaks the Agent Client Protocol (ACP, agentclientprotocol.com), hosted in a
//! side-pane tab Cellix draws itself rather than in a terminal. Zed's and JetBrains' protocol
//! has a registry of agents (Gemini CLI's `--acp`, the Claude and Codex adapters, goose,
//! OpenCode, Qwen Code and forty more), so one client hosts them all without a plugin each.
//!
//! The protocol is JSON-RPC 2.0, one message to a line, over the agent's standard input and
//! output. Cellix is the client: it starts the agent's command line in the project's folder,
//! says `initialize` (protocol version 1, reading and writing text files, terminals), opens a
//! session (`session/new`, the folder, no MCP servers), and sends each message the person
//! types as `session/prompt`. The agent streams what it does as `session/update`
//! notifications: its reply's chunks, its thoughts, tool calls and their progress, and a plan,
//! which `Session` keeps as the conversation the tab shows. It asks the client for what the
//! person must allow (`session/request_permission`), for files (`fs/read_text_file`,
//! `fs/write_text_file`), which go through Cellix so an open file's unsaved words are what's
//! read and a write lands in the editor too, and for commands (`terminal/*`), which Cellix runs.
//!
//! `Session` is the protocol's state and the conversation, with no process: it takes the
//! agent's messages and queues Cellix's, so it's tested with plain JSON. `Acp` is a session
//! with its agent's process, its threads and the commands it asked Cellix to run. The crate
//! `agent-client-protocol` (Apache-2.0) is async, on futures, and brings its own runtime's
//! worth of crates; Cellix's loop is threads and a wake pipe, and the part of the protocol a
//! client needs is a few hundred lines of serde_json, so it's spoken here directly.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

pub(crate) mod edit;

/// The protocol version Cellix speaks. An agent answering with another is told so and closed.
pub const PROTOCOL_VERSION: u64 = 1;

/// JSON-RPC's code for a method nobody here answers.
const METHOD_NOT_FOUND: i64 = -32601;
/// JSON-RPC's code for parameters that don't make sense.
const INVALID_PARAMS: i64 = -32602;
/// JSON-RPC's code for something going wrong while answering.
const INTERNAL_ERROR: i64 = -32603;
/// ACP's code for a session that needs the person signed in first.
const AUTH_REQUIRED: i64 = -32000;

/// How much of a command's output Cellix keeps when the agent sets no limit.
const OUTPUT_KEPT: usize = 1 << 20;
/// How many of the agent's last lines on its error output are kept, to say why it failed.
const STDERR_KEPT: usize = 40;

/// How long a prompt waits for its turn's checkpoint before the tab says that's what it waits
/// for, before it can be sent without one, and before it goes without one by itself (#397). A
/// first checkpoint of a large project takes a while and is worth it; one that never ends, as
/// behind a filter or a disk that hangs, would hold the prompt for ever.
const HOLD_SAID: Duration = Duration::from_secs(1);
const HOLD_OFFERED: Duration = Duration::from_secs(3);
const HOLD_MOST: Duration = Duration::from_secs(20);
/// How long a checkpoint's git that was ended is waited for. One that can't be ended, stuck in
/// a disk that's gone, doesn't hold the prompt either.
const HOLD_ENDING: Duration = Duration::from_secs(2);
/// Why a turn sent without a checkpoint can't be undone, said the same wherever Undo stands.
pub const NO_CHECKPOINT: &str = "This turn has no checkpoint, so it can't be undone";
/// What's said of one that was given up as git was naming it.
const NOT_CONFIRMED: &str =
    "Cellix couldn't confirm this turn's checkpoint. Undo checks for it first";

/// Where the session stands, as the tab and the Agents list say it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Started; `initialize` or `session/new` hasn't been answered yet.
    Starting,
    /// The agent wants the person signed in before a session: its ways to sign in.
    SignIn(Vec<AuthMethod>),
    /// A session is open and nothing is under way: ready for a message.
    Ready,
    /// A prompt is under way.
    Working,
    /// The agent can't go on: it ended, failed to start, or speaks another version. The words
    /// say why.
    Failed(String),
}

/// What the tab's mark and the attention counts make of a session: the four states every
/// agent in the side pane has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Starting, or a turn under way.
    Running,
    /// Waiting on the person: a permission asked, or a sign-in.
    NeedsYou,
    /// Ready for a message, after a turn or before the first.
    Done,
    /// Ended or failed.
    Failed,
}

/// One way the agent offers to sign in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthMethod {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
}

/// A tool call's state, as the agent reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolStatus {
    Pending,
    InProgress,
    Completed,
    Failed,
}

impl ToolStatus {
    fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "pending" => Self::Pending,
            "in_progress" => Self::InProgress,
            "completed" => Self::Completed,
            "failed" => Self::Failed,
            _ => return None,
        })
    }
}

/// A tool call the agent made, as it last said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tool {
    pub id: String,
    /// What it's doing in the agent's words: "Read src/main.rs", "Run cargo test".
    pub title: String,
    /// The protocol's kind: read, edit, delete, move, search, execute, think, fetch, other.
    pub kind: String,
    pub status: ToolStatus,
    /// The files it touches, as the agent named them.
    pub paths: Vec<String>,
    /// What it said or printed, in short: its text content, or a diff's counts.
    pub output: String,
    /// Commands Cellix runs for it, whose output is shown with it.
    pub terminals: Vec<String>,
}

/// One step of the agent's plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub content: String,
    /// pending, in_progress or completed.
    pub status: String,
}

/// What a note in the conversation is: Cellix's own word, not the agent's or the person's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Quiet,
    Error,
}

/// One thing in the conversation, in the order it came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// What the person sent.
    You(String),
    /// The agent's reply, its chunks joined.
    Agent(String),
    /// What the agent says it's thinking.
    Thought(String),
    Tool(Tool),
    Plan(Vec<Step>),
    /// Cellix's word: a turn stopped, an error.
    Note(String, Tone),
}

/// A choice the person makes on a permission.
pub use cellix_wire::state::program::Choice as Answer;

/// A permission the agent is waiting on.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    /// The request's id, to answer it by: the agent's, used only for its reply.
    id: Value,
    /// Cellix's own id for this ask, fresh each time one is installed: an agent's ids may
    /// repeat, and a new process in the same tab starts its own again (0.39.2).
    occurrence: u64,
    /// What it wants to do, as the tool call's title.
    pub title: String,
    /// The tool call's kind, as `Tool::kind`.
    pub kind: String,
    /// The tool call's id, where the request gave it.
    pub tool: Option<String>,
    /// The options it offers: id, the agent's name for it, and its kind (allow_once,
    /// allow_always, reject_once, reject_always).
    options: Vec<(String, String, String)>,
    /// What an answer to it would allow, as the tool call last said it (`asked_fields`).
    fields: Vec<(&'static str, Value)>,
    /// How many times the tool call has changed what an answer would allow since it asked, so
    /// a row shown before answers nothing after (#172). A status or a progress line isn't one.
    changed: u64,
}

impl Ask {
    /// Which ask this is, as Cellix numbered it when it came, for what a press on it names.
    pub fn request(&self) -> String {
        self.occurrence.to_string()
    }

    /// Which ask this is, as its card names it to what a press on it names: the request, and
    /// each change to what an answer would allow since, so a card drawn before an update
    /// answers nothing after it (codex-106 on 6aaa16f3, 2; claude-1).
    pub fn card_request(&self) -> String {
        format!("{}.{}", self.occurrence, self.changed)
    }

    /// How many times what an answer would allow has changed since it asked (#172).
    pub fn changed(&self) -> u64 {
        self.changed
    }

    /// Takes in a `tool_call_update` for its tool call: what changes what an answer would
    /// allow counts as a change, each update once, even where a later one puts it back.
    fn take_update(&mut self, update: &Value) {
        let mut changed = false;
        for (key, value) in asked_fields(update) {
            match self.fields.iter_mut().find(|(k, _)| *k == key) {
                Some((_, old)) if *old == value => {}
                Some((_, old)) => {
                    *old = value;
                    changed = true;
                }
                // No diff before and none now is no change.
                None if key == "content" && value == json!([]) => {}
                None => {
                    self.fields.push((key, value));
                    changed = true;
                }
            }
        }
        if changed {
            self.changed += 1;
            // What it's shown by follows what it asks now: a call turned into another
            // kind or title is drawn, checked and answered as that (codex-106 on 6aaa16f3, 2).
            if let Some(title) = self.field("title").and_then(Value::as_str) {
                self.title = title.to_string();
            }
            if let Some(kind) = self.field("kind").and_then(Value::as_str) {
                self.kind = kind.to_string();
            }
        }
    }

    /// What the request says under `key` (`asked_fields`), as it stands.
    pub fn field(&self, key: &str) -> Option<&Value> {
        (self.fields.iter())
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v)
    }

    /// Whether the agent offers what `answer` means.
    pub fn offers(&self, answer: Answer) -> bool {
        self.option_for(answer).is_some()
    }

    /// The option an answer picks: exactly the kind it means, or none. Allow never stands in
    /// for always, nor Deny for never again: a card offers only what the agent does, each
    /// under its own name (claude-5, for 0.39.2).
    fn option_for(&self, answer: Answer) -> Option<&str> {
        let wanted = match answer {
            Answer::Allow => "allow_once",
            Answer::AlwaysAllow => "allow_always",
            Answer::Deny => "reject_once",
            Answer::AlwaysDeny => "reject_always",
        };
        (self.options.iter())
            .find(|(_, _, kind)| kind == wanted)
            .map(|(id, _, _)| id.as_str())
    }
}

/// What the agent asks of Cellix that Cellix's editor answers: files, read as the editor has
/// them and written through it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Want {
    Read {
        id: Value,
        path: PathBuf,
        /// The first line wanted, from 1.
        line: Option<usize>,
        limit: Option<usize>,
    },
    Write {
        id: Value,
        path: PathBuf,
        content: String,
    },
}

/// What happened that the rest of Cellix hears of: the task log, the needs-you counts and
/// notifications.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// A prompt went: a turn began, with what was asked.
    TurnStarted(String),
    /// The turn ended, by the protocol's stop reason (end_turn, cancelled, max_tokens,
    /// max_turn_requests, refusal) or `error`.
    TurnEnded(String),
    /// The agent asks the person something.
    Asking(String),
    /// The session can't go on.
    Failed(String),
}

/// Our requests in flight, by what answers them.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Sent {
    Initialize,
    Authenticate,
    NewSession,
    Prompt,
}

/// Value with the id type JSON-RPC allows here.
type Id = Value;

/// An ACP session's state and conversation, without its process: the agent's messages go in
/// through `receive`, Cellix's come out of `outbox`.
#[derive(Debug)]
pub struct Session {
    pub phase: Phase,
    pub entries: Vec<Entry>,
    /// The permission waiting on the person, if any.
    pub ask: Option<Ask>,
    /// What each tool call has said of what an answer would allow (`asked_fields`), as it
    /// stands, by its id: an ask about one starts from it (#172; codex-106 on 6aaa16f3, 2).
    tool_fields: HashMap<String, Vec<(&'static str, Value)>>,
    /// The agent's own name for itself, from `initialize`.
    pub agent_title: Option<String>,
    /// The folder the session works in.
    pub root: PathBuf,
    session_id: Option<String>,
    next_id: u64,
    sent: HashMap<u64, Sent>,
    /// The JSON-RPC messages for the agent, oldest first.
    pub outbox: Vec<Value>,
    /// What only Cellix's editor can answer.
    pub wants: Vec<Want>,
    /// What the rest of Cellix should hear of.
    pub news: Vec<News>,
    /// The person pressed Stop: the turn's end is a cancel whatever the agent says.
    cancelling: bool,
    /// When the turn under way began, for the tab's "for 2m".
    pub since: Option<Instant>,
    /// The last turn failed, until the next begins: what makes the tab say Failed.
    pub turn_failed: bool,
    /// The ways to sign in the agent offered as it started.
    auth_methods: Vec<AuthMethod>,
}

impl Session {
    pub fn new(root: PathBuf) -> Self {
        Self {
            phase: Phase::Starting,
            entries: Vec::new(),
            ask: None,
            tool_fields: HashMap::new(),
            agent_title: None,
            root,
            session_id: None,
            next_id: 0,
            sent: HashMap::new(),
            outbox: Vec::new(),
            wants: Vec::new(),
            news: Vec::new(),
            cancelling: false,
            since: None,
            turn_failed: false,
            auth_methods: Vec::new(),
        }
    }

    /// Opens the conversation: `initialize`, saying what Cellix offers.
    pub fn start(&mut self) {
        let params = json!({
            "protocolVersion": PROTOCOL_VERSION,
            "clientCapabilities": {
                "fs": {"readTextFile": true, "writeTextFile": true},
                "terminal": true,
            },
            "clientInfo": {
                "name": "cellix",
                "title": "Cellix",
                "version": env!("CARGO_PKG_VERSION"),
            },
        });
        self.request("initialize", params, Sent::Initialize);
    }

    /// The four states the rest of Cellix knows an agent by.
    pub fn status(&self) -> Status {
        match &self.phase {
            Phase::Failed(_) => Status::Failed,
            Phase::SignIn(_) => Status::NeedsYou,
            _ if self.ask.is_some() => Status::NeedsYou,
            Phase::Starting | Phase::Working => Status::Running,
            Phase::Ready if self.turn_failed => Status::Failed,
            Phase::Ready => Status::Done,
        }
    }

    /// Whether a message can go now.
    pub fn can_send(&self) -> bool {
        self.phase == Phase::Ready
    }

    /// Sends what the person typed as a prompt. False while that can't be, as during a turn.
    pub fn send(&mut self, text: &str) -> bool {
        let text = text.trim_end();
        if !self.can_send() || text.trim().is_empty() {
            return false;
        }
        let Some(session) = self.session_id.clone() else {
            return false;
        };
        self.entries.push(Entry::You(text.to_string()));
        self.request(
            "session/prompt",
            json!({"sessionId": session, "prompt": [{"type": "text", "text": text}]}),
            Sent::Prompt,
        );
        self.phase = Phase::Working;
        self.since = Some(Instant::now());
        self.turn_failed = false;
        self.cancelling = false;
        self.news.push(News::TurnStarted(text.to_string()));
        true
    }

    /// Stops the turn under way: `session/cancel`, and any permission waiting is answered as
    /// cancelled, as the protocol asks. The turn ends when the agent answers the prompt.
    pub fn cancel(&mut self) -> bool {
        if self.phase != Phase::Working {
            return false;
        }
        if let Some(ask) = self.ask.take() {
            self.respond(ask.id, json!({"outcome": {"outcome": "cancelled"}}));
        }
        if !self.cancelling {
            self.cancelling = true;
            if let Some(session) = &self.session_id {
                self.notify("session/cancel", json!({"sessionId": session}));
            }
        }
        true
    }

    /// Takes back the prompt under way if it hasn't been sent, as if it never had been: its
    /// words.
    fn take_back(&mut self) -> Option<String> {
        if self.phase != Phase::Working || self.cancelling {
            return None;
        }
        let at = (self.outbox.iter())
            .position(|message| message["method"].as_str() == Some("session/prompt"))?;
        let prompt = self.outbox.remove(at);
        if let Some(id) = prompt["id"].as_u64() {
            self.sent.remove(&id);
        }
        let text = (prompt.pointer("/params/prompt/0/text"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let said = (self.entries.iter())
            .rposition(|entry| matches!(entry, Entry::You(said) if *said == text));
        if let Some(said) = said {
            self.entries.remove(said);
        }
        (self.news).retain(|news| !matches!(news, News::TurnStarted(_)));
        self.phase = Phase::Ready;
        self.since = None;
        Some(text)
    }

    /// Whether Stop was pressed and the agent hasn't yet ended the turn.
    pub fn is_cancelling(&self) -> bool {
        self.cancelling
    }

    /// Answers the permission waiting.
    pub fn answer(&mut self, answer: Answer) -> bool {
        // An answer the agent doesn't offer answers nothing: the ask still waits.
        let Some(option) = (self.ask.as_ref()).and_then(|ask| ask.option_for(answer)) else {
            return false;
        };
        let outcome = json!({"outcome": "selected", "optionId": option});
        let Some(ask) = self.ask.take() else {
            return false;
        };
        self.respond(ask.id, json!({"outcome": outcome}));
        true
    }

    /// Signs in the way the agent offered, then opens the session again.
    pub fn sign_in(&mut self, method: &str) {
        self.request(
            "authenticate",
            json!({"methodId": method}),
            Sent::Authenticate,
        );
        self.phase = Phase::Starting;
    }

    /// Answers a `Want` with what the editor read or wrote, or an error's words.
    pub fn reply(&mut self, id: Value, result: Result<Value, String>) {
        match result {
            Ok(value) => self.respond(id, value),
            Err(words) => self.respond_error(id, INTERNAL_ERROR, &words),
        }
    }

    /// The agent ended: what it printed last on its error output says why, where it said
    /// anything.
    pub fn ended(&mut self, why: String) {
        if matches!(self.phase, Phase::Failed(_)) {
            return;
        }
        if self.phase == Phase::Working {
            self.news.push(News::TurnEnded("error".to_string()));
        }
        self.ask = None;
        self.since = None;
        self.entries.push(Entry::Note(why.clone(), Tone::Error));
        self.news.push(News::Failed(why.clone()));
        self.phase = Phase::Failed(why);
    }

    /// Takes one message from the agent.
    pub fn receive(&mut self, message: Value) {
        let method = message.get("method").and_then(Value::as_str);
        let id = message.get("id").cloned();
        match (method, id) {
            (Some(method), Some(id)) => {
                let params = message.get("params").cloned().unwrap_or(Value::Null);
                self.asked(method, id, params);
            }
            (Some(method), None) => {
                if method == "session/update"
                    && let Some(update) = message.pointer("/params/update")
                {
                    self.update(update);
                }
            }
            (None, Some(id)) => self.answered(&id, &message),
            (None, None) => {}
        }
    }

    fn request(&mut self, method: &str, params: Value, sent: Sent) {
        self.next_id += 1;
        let id = self.next_id;
        self.sent.insert(id, sent);
        self.outbox
            .push(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.outbox
            .push(json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    fn respond(&mut self, id: Id, result: Value) {
        self.outbox
            .push(json!({"jsonrpc": "2.0", "id": id, "result": result}));
    }

    fn respond_error(&mut self, id: Id, code: i64, message: &str) {
        self.outbox
            .push(json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}));
    }

    /// An answer to one of our requests.
    fn answered(&mut self, id: &Value, message: &Value) {
        let Some(sent) = id.as_u64().and_then(|id| self.sent.remove(&id)) else {
            return;
        };
        let result = message.get("result");
        let error = message.get("error");
        let error_words = error.map(|error| {
            error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("the agent gave an error")
                .to_string()
        });
        match sent {
            Sent::Initialize => {
                if let Some(words) = error_words {
                    return self.fail(format!("The agent wouldn't start: {words}"));
                }
                let result = result.cloned().unwrap_or(Value::Null);
                let version = result.get("protocolVersion").and_then(Value::as_u64);
                if version != Some(PROTOCOL_VERSION) {
                    let said = version.map_or("no version".to_string(), |v| format!("version {v}"));
                    return self.fail(format!(
                        "The agent speaks the protocol's {said}; Cellix speaks version {PROTOCOL_VERSION}."
                    ));
                }
                let info = result.get("agentInfo");
                self.agent_title = info
                    .and_then(|info| info.get("title").or_else(|| info.get("name")))
                    .and_then(Value::as_str)
                    .map(str::to_string);
                self.auth_methods = auth_methods(&result);
                self.new_session();
            }
            Sent::Authenticate => {
                if let Some(words) = error_words {
                    self.entries.push(Entry::Note(
                        format!("Signing in failed: {words}"),
                        Tone::Error,
                    ));
                    self.phase = Phase::SignIn(self.auth_methods.clone());
                    return;
                }
                self.new_session();
            }
            Sent::NewSession => {
                let code = error.and_then(|e| e.get("code")).and_then(Value::as_i64);
                if code == Some(AUTH_REQUIRED) && !self.auth_methods.is_empty() {
                    self.phase = Phase::SignIn(self.auth_methods.clone());
                    self.news.push(News::Asking("sign in".to_string()));
                    return;
                }
                if let Some(words) = error_words {
                    return self.fail(format!("The agent wouldn't open a session: {words}"));
                }
                let session = result
                    .and_then(|r| r.get("sessionId"))
                    .and_then(Value::as_str);
                match session {
                    Some(session) => {
                        self.session_id = Some(session.to_string());
                        self.phase = Phase::Ready;
                    }
                    None => self.fail("The agent opened no session.".to_string()),
                }
            }
            Sent::Prompt => {
                let reason = if let Some(words) = error_words {
                    self.entries.push(Entry::Note(words, Tone::Error));
                    self.turn_failed = true;
                    "error".to_string()
                } else {
                    let reason = result
                        .and_then(|r| r.get("stopReason"))
                        .and_then(Value::as_str)
                        .unwrap_or("end_turn")
                        .to_string();
                    let reason = if self.cancelling {
                        "cancelled".to_string()
                    } else {
                        reason
                    };
                    if let Some(note) = stop_note(&reason) {
                        let tone = if reason == "refusal" {
                            Tone::Error
                        } else {
                            Tone::Quiet
                        };
                        self.entries.push(Entry::Note(note.to_string(), tone));
                    }
                    reason
                };
                self.cancelling = false;
                self.ask = None;
                self.since = None;
                if !matches!(self.phase, Phase::Failed(_)) {
                    self.phase = Phase::Ready;
                }
                self.news.push(News::TurnEnded(reason));
            }
        }
    }

    fn new_session(&mut self) {
        let cwd = self.root.display().to_string();
        self.request(
            "session/new",
            json!({"cwd": cwd, "mcpServers": []}),
            Sent::NewSession,
        );
        self.phase = Phase::Starting;
    }

    fn fail(&mut self, why: String) {
        self.entries.push(Entry::Note(why.clone(), Tone::Error));
        self.news.push(News::Failed(why.clone()));
        self.phase = Phase::Failed(why);
    }

    /// A request from the agent. Files go to the editor; terminals are `Acp`'s, which takes
    /// them out of `outbox` before they'd be refused here.
    fn asked(&mut self, method: &str, id: Id, params: Value) {
        match method {
            "session/request_permission" => {
                if self.cancelling {
                    return self.respond(id, json!({"outcome": {"outcome": "cancelled"}}));
                }
                let call = params.get("toolCall").cloned().unwrap_or(Value::Null);
                let call_id = call.get("toolCallId").and_then(Value::as_str);
                // The tool call it's about, as the conversation has it, fills in what the
                // request leaves out.
                let known = call_id.and_then(|call_id| self.tool(call_id).cloned());
                let title = call
                    .get("title")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| known.as_ref().map(|tool| tool.title.clone()))
                    .unwrap_or_else(|| "Use a tool".to_string());
                let kind = call
                    .get("kind")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| known.as_ref().map(|tool| tool.kind.clone()))
                    .unwrap_or_else(|| "other".to_string());
                if known.is_none() && call_id.is_some() {
                    // Asked before it was announced: it shows in the conversation as well.
                    let mut update = call.clone();
                    update["sessionUpdate"] = json!("tool_call");
                    update["title"] = json!(title);
                    self.update(&update);
                }
                let options = params
                    .get("options")
                    .and_then(Value::as_array)
                    .map(|options| {
                        options
                            .iter()
                            .filter_map(|option| {
                                let word = |key: &str| {
                                    option.get(key).and_then(Value::as_str).map(str::to_string)
                                };
                                Some((word("optionId")?, word("name")?, word("kind")?))
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                if options.is_empty() {
                    return self.respond_error(id, INVALID_PARAMS, "no options to choose from");
                }
                // A second ask while one waits answers the first as cancelled: one card at a
                // time, and the agent's latest is what it waits on.
                if let Some(old) = self.ask.take() {
                    self.respond(old.id, json!({"outcome": {"outcome": "cancelled"}}));
                }
                self.news.push(News::Asking(title.clone()));
                let tool = call_id.map(str::to_string);
                static ASKS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
                // One request: the tool call as announced and updated, what the ask says over
                // it, and the title and kind it's shown by.
                let mut fields = (call_id.and_then(|id| self.tool_fields.get(id)))
                    .cloned()
                    .unwrap_or_default();
                merge_fields(&mut fields, &call);
                set_field(&mut fields, "title", json!(title));
                set_field(&mut fields, "kind", json!(kind));
                self.ask = Some(Ask {
                    id,
                    occurrence: ASKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
                    title,
                    kind,
                    tool,
                    options,
                    fields,
                    changed: 0,
                });
            }
            "fs/read_text_file" => match params.get("path").and_then(Value::as_str) {
                Some(path) => {
                    let number = |key: &str| {
                        params
                            .get(key)
                            .and_then(Value::as_u64)
                            .and_then(|n| usize::try_from(n).ok())
                    };
                    self.wants.push(Want::Read {
                        id,
                        path: self.absolute(path),
                        line: number("line"),
                        limit: number("limit"),
                    });
                }
                None => self.respond_error(id, INVALID_PARAMS, "no path"),
            },
            "fs/write_text_file" => {
                let path = params.get("path").and_then(Value::as_str);
                let content = params.get("content").and_then(Value::as_str);
                match (path, content) {
                    (Some(path), Some(content)) => self.wants.push(Want::Write {
                        id,
                        path: self.absolute(path),
                        content: content.to_string(),
                    }),
                    _ => self.respond_error(id, INVALID_PARAMS, "a path and content are needed"),
                }
            }
            _ => self.respond_error(id, METHOD_NOT_FOUND, &format!("{method} isn't offered")),
        }
    }

    /// A path the agent gave, made absolute in the session's folder: the protocol wants
    /// absolute paths, and some agents send them relative all the same.
    fn absolute(&self, path: &str) -> PathBuf {
        let path = Path::new(path);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.root.join(path)
        }
    }

    /// The tool call by its id.
    pub fn tool(&self, id: &str) -> Option<&Tool> {
        self.entries.iter().rev().find_map(|entry| match entry {
            Entry::Tool(tool) if tool.id == id => Some(tool),
            _ => None,
        })
    }

    fn tool_mut(&mut self, id: &str) -> Option<&mut Tool> {
        self.entries.iter_mut().rev().find_map(|entry| match entry {
            Entry::Tool(tool) if tool.id == id => Some(tool),
            _ => None,
        })
    }

    /// A `session/update`: the conversation grows.
    fn update(&mut self, update: &Value) {
        let kind = update.get("sessionUpdate").and_then(Value::as_str);
        match kind {
            Some("agent_message_chunk") => self.chunk(update, false),
            Some("agent_thought_chunk") => self.chunk(update, true),
            Some("user_message_chunk") => {
                if let Some(text) = update.get("content").map(content_words) {
                    match self.entries.last_mut() {
                        Some(Entry::You(words)) => words.push_str(&text),
                        _ => self.entries.push(Entry::You(text)),
                    }
                }
            }
            Some("tool_call") | Some("tool_call_update") => {
                let Some(id) = update.get("toolCallId").and_then(Value::as_str) else {
                    return;
                };
                // An update for a call never announced is shown all the same, by what it
                // says.
                if self.tool(id).is_none() {
                    self.entries.push(Entry::Tool(Tool {
                        id: id.to_string(),
                        title: String::new(),
                        kind: "other".to_string(),
                        status: ToolStatus::Pending,
                        paths: Vec::new(),
                        output: String::new(),
                        terminals: Vec::new(),
                    }));
                }
                merge_fields(self.tool_fields.entry(id.to_string()).or_default(), update);
                if let Some(ask) = self.ask.as_mut()
                    && ask.tool.as_deref() == Some(id)
                {
                    ask.take_update(update);
                }
                if let Some(tool) = self.tool_mut(id) {
                    merge_tool(tool, update);
                    if tool.title.is_empty() {
                        tool.title = "Tool".to_string();
                    }
                }
            }
            Some("plan") => {
                let steps: Vec<Step> = update
                    .get("entries")
                    .and_then(Value::as_array)
                    .map(|entries| {
                        entries
                            .iter()
                            .filter_map(|entry| {
                                Some(Step {
                                    content: entry.get("content")?.as_str()?.to_string(),
                                    status: entry
                                        .get("status")
                                        .and_then(Value::as_str)
                                        .unwrap_or("pending")
                                        .to_string(),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                // The plan is said whole each time: it replaces the turn's plan where it has
                // one, so it reads as one list being ticked off.
                let turn_start = self
                    .entries
                    .iter()
                    .rposition(|entry| matches!(entry, Entry::You(_)))
                    .unwrap_or(0);
                let earlier = self.entries[turn_start..]
                    .iter_mut()
                    .rev()
                    .find(|entry| matches!(entry, Entry::Plan(_)));
                match earlier {
                    Some(entry) => *entry = Entry::Plan(steps),
                    None => self.entries.push(Entry::Plan(steps)),
                }
            }
            _ => {}
        }
    }

    fn chunk(&mut self, update: &Value, thought: bool) {
        let Some(text) = update.get("content").map(content_words) else {
            return;
        };
        match (self.entries.last_mut(), thought) {
            (Some(Entry::Agent(words)), false) | (Some(Entry::Thought(words)), true) => {
                words.push_str(&text)
            }
            (_, false) => self.entries.push(Entry::Agent(text)),
            (_, true) => self.entries.push(Entry::Thought(text)),
        }
    }

    /// The conversation as lines of words, as a terminal's screen would read: what
    /// `cellix agent read` gives of an ACP agent, and what Find looks through.
    pub fn as_text(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for entry in &self.entries {
            match entry {
                Entry::You(text) => lines.extend(text.lines().map(|l| format!("> {l}"))),
                Entry::Agent(text) | Entry::Thought(text) | Entry::Note(text, _) => {
                    lines.extend(text.lines().map(str::to_string));
                }
                Entry::Tool(tool) => {
                    let mark = match tool.status {
                        ToolStatus::Completed => "✓",
                        ToolStatus::Failed => "✗",
                        ToolStatus::InProgress | ToolStatus::Pending => "·",
                    };
                    lines.push(format!("{mark} {}", tool.title));
                }
                Entry::Plan(steps) => {
                    for step in steps {
                        let mark = if step.status == "completed" {
                            "✓"
                        } else {
                            "·"
                        };
                        lines.push(format!("{mark} {}", step.content));
                    }
                }
            }
            lines.push(String::new());
        }
        lines
    }
}

/// The words of a content block: its text, or what stands for a picture or a link.
fn content_words(content: &Value) -> String {
    match content.get("type").and_then(Value::as_str) {
        Some("text") => content
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        Some("image") => "[picture]".to_string(),
        Some("audio") => "[sound]".to_string(),
        Some("resource_link") => content
            .get("name")
            .or_else(|| content.get("uri"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        Some("resource") => content
            .pointer("/resource/text")
            .or_else(|| content.pointer("/resource/uri"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        _ => String::new(),
    }
}

/// What a tool call says that an answer to its permission would allow: its title, kind, raw
/// input, locations and diffs. Its status, and text or a terminal's output in its content, are
/// how it's going, not what it would do (claude-1, #172). Content in any other shape, a diff
/// not in a list or an item of a type not known here, is kept as it came: what a row can't
/// show, so it takes no Allow (codex-106 on 155d8805).
fn asked_fields(call: &Value) -> Vec<(&'static str, Value)> {
    ["title", "kind", "rawInput", "locations", "content"]
        .into_iter()
        .filter_map(|key| {
            let value = call.get(key)?;
            let value = match value.as_array() {
                Some(items) if key == "content" => Value::Array(
                    items
                        .iter()
                        .filter(|item| !progress(item))
                        .cloned()
                        .collect(),
                ),
                _ => value.clone(),
            };
            Some((key, value))
        })
        .collect()
}

/// A piece of a tool call's content that says how it's going: its text, or a terminal's
/// output.
fn progress(item: &Value) -> bool {
    matches!(
        item.get("type").and_then(Value::as_str),
        Some("content" | "terminal")
    )
}

/// Takes what `update` says of what an answer would allow into `fields`.
fn merge_fields(fields: &mut Vec<(&'static str, Value)>, update: &Value) {
    for (key, value) in asked_fields(update) {
        set_field(fields, key, value);
    }
}

fn set_field(fields: &mut Vec<(&'static str, Value)>, key: &'static str, value: Value) {
    match fields.iter_mut().find(|(k, _)| *k == key) {
        Some((_, old)) => *old = value,
        None => fields.push((key, value)),
    }
}

/// Takes what a `tool_call` or `tool_call_update` says into the call as it stands.
fn merge_tool(tool: &mut Tool, update: &Value) {
    if let Some(title) = update.get("title").and_then(Value::as_str) {
        tool.title = title.to_string();
    }
    if let Some(kind) = update.get("kind").and_then(Value::as_str) {
        tool.kind = kind.to_string();
    }
    if let Some(status) = update
        .get("status")
        .and_then(Value::as_str)
        .and_then(ToolStatus::parse)
    {
        tool.status = status;
    }
    if let Some(locations) = update.get("locations").and_then(Value::as_array) {
        tool.paths = locations
            .iter()
            .filter_map(|location| location.get("path").and_then(Value::as_str))
            .map(str::to_string)
            .collect();
    }
    if let Some(content) = update.get("content").and_then(Value::as_array) {
        let mut words = Vec::new();
        let mut terminals = Vec::new();
        for item in content {
            match item.get("type").and_then(Value::as_str) {
                Some("content") => {
                    if let Some(block) = item.get("content") {
                        let text = content_words(block);
                        if !text.trim().is_empty() {
                            words.push(text);
                        }
                    }
                }
                Some("diff") => {
                    let path = item.get("path").and_then(Value::as_str).unwrap_or("");
                    let old = item.get("oldText").and_then(Value::as_str).unwrap_or("");
                    let new = item.get("newText").and_then(Value::as_str).unwrap_or("");
                    let (added, removed) = line_counts(old, new);
                    if !path.is_empty() && !tool.paths.iter().any(|p| p == path) {
                        tool.paths.push(path.to_string());
                    }
                    words.push(format!("+{added} −{removed}"));
                }
                Some("terminal") => {
                    if let Some(id) = item.get("terminalId").and_then(Value::as_str) {
                        terminals.push(id.to_string());
                    }
                }
                _ => {}
            }
        }
        tool.output = words.join("\n");
        tool.terminals = terminals;
    }
}

/// Lines added and taken away between two texts, by the lines neither shares at the start
/// and end: what a diff's counts say, near enough for a line in the conversation.
fn line_counts(old: &str, new: &str) -> (usize, usize) {
    let old: Vec<&str> = old.lines().collect();
    let new: Vec<&str> = new.lines().collect();
    let front = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let back = old[front..]
        .iter()
        .rev()
        .zip(new[front..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    (new.len() - front - back, old.len() - front - back)
}

/// The ways to sign in an `initialize` answer offers.
fn auth_methods(result: &Value) -> Vec<AuthMethod> {
    result
        .get("authMethods")
        .and_then(Value::as_array)
        .map(|methods| {
            methods
                .iter()
                .filter_map(|method| {
                    Some(AuthMethod {
                        id: method.get("id")?.as_str()?.to_string(),
                        name: method
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("Sign in")
                            .to_string(),
                        description: method
                            .get("description")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// What the conversation says when a turn ends otherwise than by the agent finishing.
fn stop_note(reason: &str) -> Option<&'static str> {
    Some(match reason {
        "cancelled" => "Stopped.",
        "max_tokens" => "Stopped: the reply reached its length limit.",
        "max_turn_requests" => "Stopped: the turn took too many steps.",
        "refusal" => "The agent declined to go on.",
        _ => return None,
    })
}

/// Splits a command line into its words as a shell would for plain words and quotes: a
/// registry's `npx -y @scope/agent --acp`, or a path with spaces in quotes. No expansion.
pub fn split_command(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut chars = line.chars();
    let mut quote: Option<char> = None;
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') => {
                if let Some(next) = chars.next() {
                    word.push(next);
                }
            }
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                started = true;
            }
            (None, '\\') => {
                if let Some(next) = chars.next() {
                    word.push(next);
                    started = true;
                }
            }
            (None, c) if c.is_whitespace() => {
                if started || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            (None, c) => word.push(c),
        }
    }
    if started || !word.is_empty() {
        words.push(word);
    }
    words
}

/// What the agent's process says to Cellix's loop.
enum Heard {
    Line(String),
    Ended,
}

/// A command the agent asked Cellix to run (`terminal/create`): its output as it comes, cut
/// from the start past the agent's limit, and how it ended.
struct Run {
    child: Child,
    output: Arc<Mutex<(String, bool)>>,
    exit: Option<(Option<i32>, Option<String>)>,
    /// `terminal/wait_for_exit` requests waiting for it to end.
    waiting: Vec<Id>,
}

/// What the thread that takes a held prompt's checkpoint tells the tab, which alone decides
/// whether the prompt goes and with what.
pub enum Told {
    /// Git is about to name this checkpoint.
    Naming(cellix_review::Turn),
    Done(cellix_review::Saved),
}

/// What's done as the agent has been given a held prompt, with its turn's checkpoint. It hands on what waits for the disk: it runs where the window does.
type AsItGoes = Box<dyn FnOnce(Option<cellix_review::Turn>) + Send>;

/// What the tab says of a prompt that's held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    /// So briefly that nothing is said.
    Briefly,
    /// The checkpoint it waits for is named.
    Said,
    /// And it can be sent without.
    Offered,
    /// It's going without, once that checkpoint's git has ended.
    Going,
}

/// A prompt held while its turn's checkpoint is taken, so the agent's first change falls
/// inside its own turn in Review. Dropped, it ends the checkpoint's git.
///
/// Whether the prompt goes is decided here and nowhere else, as it's sent, with nothing that
/// waits on the disk in between: until then it can be taken back (codex-review on #397).
pub struct Hold {
    pub id: u64,
    told: Receiver<Told>,
    git: cellix_review::Stop,
    /// How the project's prompts stood before the checkpoint began.
    began: cellix_review::tasks::Began,
    pub since: Instant,
    /// When its checkpoint was given up.
    given_up: Option<Instant>,
    naming: Option<cellix_review::Turn>,
    as_it_goes: Option<AsItGoes>,
    /// What was last said of it.
    said: Held,
}

impl Hold {
    /// The hold, what the checkpoint's thread tells it by, and what that thread's git runs
    /// under.
    pub fn new(
        began: cellix_review::tasks::Began,
        as_it_goes: AsItGoes,
    ) -> (crate::wake::Sender<Told>, cellix_review::Stop, Self) {
        let (tell, told) = crate::wake::channel();
        let git = cellix_review::Stop::default();
        static HOLDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let hold = Self {
            id: HOLDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            told,
            git: git.clone(),
            began,
            since: Instant::now(),
            given_up: None,
            naming: None,
            as_it_goes: Some(as_it_goes),
            said: Held::Briefly,
        };
        (tell, git, hold)
    }

    fn stands(&self) -> Held {
        if self.given_up.is_some() {
            return Held::Going;
        }
        match self.since.elapsed() {
            held if held >= HOLD_OFFERED => Held::Offered,
            held if held >= HOLD_SAID => Held::Said,
            _ => Held::Briefly,
        }
    }

    pub(crate) fn give_up(&mut self) {
        self.git.out_of_time();
        self.given_up.get_or_insert_with(Instant::now);
    }

    /// What came of the checkpoint, once the prompt may go.
    fn over(&mut self) -> Option<cellix_review::Saved> {
        loop {
            match self.told.try_recv() {
                Ok(Told::Naming(turn)) => self.naming = Some(turn),
                Ok(Told::Done(saved)) => return Some(saved),
                Err(TryRecvError::Empty) => break,
                // Its thread is gone, or never began: that's no checkpoint either.
                Err(TryRecvError::Disconnected) => {
                    self.give_up();
                    return Some(self.unheard());
                }
            }
        }
        // Its git was told to end and hasn't, as one stuck in a disk that's gone. It starts no
        // other, so what it was doing is all it can still do.
        let waited = self.given_up.is_some_and(|at| at.elapsed() >= HOLD_ENDING);
        waited.then(|| self.unheard())
    }

    /// The prompt goes.
    fn go(mut self, turn: Option<cellix_review::Turn>) {
        if let Some(as_it_goes) = self.as_it_goes.take() {
            as_it_goes(turn);
        }
    }

    /// What a checkpoint nothing more is heard of may have come to.
    fn unheard(&mut self) -> cellix_review::Saved {
        (self.naming.take()).map_or(cellix_review::Saved::No, cellix_review::Saved::Unsure)
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.git.stop();
    }
}

/// An ACP agent's process with its session.
pub struct Acp {
    pub session: Session,
    /// The command line it was started with, for the tab's tooltip and Start Again.
    pub command: Vec<String>,
    child: Option<Child>,
    input: Option<Sender<String>>,
    heard: Receiver<Heard>,
    stderr: Arc<Mutex<VecDeque<String>>>,
    runs: HashMap<String, Run>,
    next_run: u64,
    /// What's queued waits while this is open: a turn's checkpoint being taken.
    pub hold: Option<Hold>,
    /// A prompt the agent was never given, as it had ended by then: for the box again.
    unsent: Option<String>,
}

impl Acp {
    /// Starts an agent's command line in a folder and says `initialize` to it. A command
    /// that can't start is a session that failed, with the reason in its conversation.
    pub fn start(command: Vec<String>, root: &Path) -> Self {
        let session = Session::new(root.to_path_buf());
        let (heard_tx, heard) = crate::wake::channel();
        let stderr = Arc::new(Mutex::new(VecDeque::new()));
        let mut acp = Self {
            session,
            command: command.clone(),
            child: None,
            input: None,
            heard,
            stderr: stderr.clone(),
            runs: HashMap::new(),
            next_run: 0,
            hold: None,
            unsent: None,
        };
        let Some((program, args)) = command.split_first() else {
            acp.session
                .ended("No command to start the agent with.".to_string());
            return acp;
        };
        let mut process = Command::new(program);
        process
            .args(args)
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Hooks see this and stay out of it: an ACP agent is no terminal agent's session.
            .env("CELLIX_ACP", "1")
            .env_remove("CELLIX_HELD");
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut process, 0);
        let mut child = match process.spawn() {
            Ok(child) => child,
            Err(error) => {
                let why = if error.kind() == std::io::ErrorKind::NotFound {
                    format!("{program} wasn't found. Is it installed, and on the PATH?")
                } else {
                    format!("{program} couldn't start: {error}")
                };
                acp.session.ended(why);
                return acp;
            }
        };
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let errors = child.stderr.take();
        if let Some(stdin) = stdin {
            acp.input = Some(writer(stdin));
        }
        if let Some(stdout) = stdout {
            std::thread::Builder::new()
                .name("acp-read".into())
                .spawn(move || {
                    let mut lines = BufReader::new(stdout);
                    let mut line = String::new();
                    loop {
                        line.clear();
                        match lines.read_line(&mut line) {
                            Ok(0) | Err(_) => break,
                            Ok(_) => {
                                if heard_tx.send(Heard::Line(line.clone())).is_err() {
                                    return;
                                }
                            }
                        }
                    }
                    let _ = heard_tx.send(Heard::Ended);
                })
                .ok();
        }
        if let Some(errors) = errors {
            std::thread::Builder::new()
                .name("acp-stderr".into())
                .spawn(move || {
                    for line in BufReader::new(errors).lines() {
                        let Ok(line) = line else { break };
                        let mut kept = stderr.lock().unwrap_or_else(|e| e.into_inner());
                        if kept.len() == STDERR_KEPT {
                            kept.pop_front();
                        }
                        kept.push_back(line);
                    }
                })
                .ok();
        }
        acp.child = Some(child);
        acp.session.start();
        acp.flush();
        acp
    }

    /// Takes in what the agent said and runs what it asked, then sends what's queued. Says
    /// whether anything changed, so the tab is drawn again.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        loop {
            match self.heard.try_recv() {
                Ok(Heard::Line(line)) => {
                    changed = true;
                    let line = line.trim();
                    if line.is_empty() {
                        continue;
                    }
                    let Ok(message) = serde_json::from_str::<Value>(line) else {
                        // Not JSON: an agent printing to its output by mistake. Kept as it
                        // would be on its error output.
                        self.keep_stderr(line);
                        continue;
                    };
                    if !self.terminal(&message) {
                        self.session.receive(message);
                    }
                }
                Ok(Heard::Ended) | Err(TryRecvError::Disconnected) => {
                    if self.child.is_some() {
                        changed = true;
                        self.end();
                    }
                    break;
                }
                Err(TryRecvError::Empty) => break,
            }
        }
        changed |= self.watch_runs();
        changed |= self.watch_hold();
        self.flush();
        changed
    }

    /// The agent ended: why, from how it exited and what it last printed to its error output.
    fn end(&mut self) {
        let status = self.child.take().and_then(|mut child| {
            let _ = child.kill();
            child.wait().ok()
        });
        self.input = None;
        // One that waited for its checkpoint never went.
        self.give_back();
        let last: Vec<String> = {
            let kept = self.stderr.lock().unwrap_or_else(|e| e.into_inner());
            kept.iter()
                .filter(|line| !line.trim().is_empty())
                .rev()
                .take(3)
                .cloned()
                .collect()
        };
        let mut why = match status.and_then(|status| status.code()) {
            Some(0) | None => "The agent ended.".to_string(),
            Some(code) => format!("The agent ended with exit code {code}."),
        };
        if !last.is_empty() {
            let said: Vec<String> = last.into_iter().rev().collect();
            why = format!("{why} It said: {}", said.join(" "));
        }
        self.session.ended(why);
        for (_, mut run) in self.runs.drain() {
            kill_tree(&mut run.child);
        }
    }

    fn keep_stderr(&self, line: &str) {
        let mut kept = self.stderr.lock().unwrap_or_else(|e| e.into_inner());
        if kept.len() == STDERR_KEPT {
            kept.pop_front();
        }
        kept.push_back(line.to_string());
    }

    /// How the prompt under way is held, while it is.
    pub fn held(&self) -> Option<Held> {
        self.hold.as_ref().map(Hold::stands)
    }

    /// Lets a held prompt go without its checkpoint, whose git is ended: one that came later
    /// would hold what the agent did first as if it had been there before.
    pub fn send_without(&mut self) {
        if let Some(hold) = &mut self.hold {
            hold.give_up();
        }
    }

    /// Takes back the prompt under way if it hasn't been sent: its words. Held, it never has.
    pub fn take_back(&mut self) -> Option<String> {
        let text = self.session.take_back()?;
        self.hold = None;
        Some(text)
    }

    /// Lets go of a prompt that can't be given to the agent any more, keeping its words.
    fn give_back(&mut self) {
        self.unsent = self.take_back().or(self.unsent.take());
    }

    /// The words of a prompt the agent was never given, once.
    fn unsent(&mut self) -> Option<String> {
        self.unsent.take()
    }

    #[cfg(test)]
    pub fn kill_for_test(&mut self) {
        self.child.as_mut().unwrap().kill().unwrap();
    }

    /// Ends a hold that has lasted long enough, and says whether what's said of it changed.
    fn watch_hold(&mut self) -> bool {
        let Some(hold) = &mut self.hold else {
            return false;
        };
        if hold.since.elapsed() >= HOLD_MOST {
            hold.give_up();
        }
        let stands = hold.stands();
        std::mem::replace(&mut hold.said, stands) != stands
    }

    /// Sends what the session queued, a held prompt once its checkpoint is over with. It's said
    /// to have gone, and logged, only once the agent's input has it.
    pub fn flush(&mut self) {
        let mut going = None;
        if let Some(hold) = &mut self.hold {
            let Some(saved) = hold.over() else {
                return;
            };
            going = Some(match saved {
                // Another prompt went meanwhile, so this may be from before its changes.
                cellix_review::Saved::Yes(_) | cellix_review::Saved::Unsure(_)
                    if hold.began.crossed() =>
                {
                    (None, Some(NO_CHECKPOINT))
                }
                cellix_review::Saved::Yes(turn) => (Some(turn), None),
                // Named in the log, it's undone to only if it's found there then.
                cellix_review::Saved::Unsure(turn) => (Some(turn), Some(NOT_CONFIRMED)),
                cellix_review::Saved::No if hold.given_up.is_some() => (None, Some(NO_CHECKPOINT)),
                cellix_review::Saved::No => (None, None),
            });
        }
        while let Some(message) = self.session.outbox.first() {
            let line = format!("{message}\n");
            let given = (self.input.as_ref()).is_some_and(|input| input.send(line).is_ok());
            if !given {
                self.give_back();
                self.session.outbox.clear();
                return;
            }
            self.session.outbox.remove(0);
        }
        // All of it was taken, a held prompt too.
        if let Some((turn, note)) = going
            && let Some(hold) = self.hold.take()
        {
            if let Some(note) = note {
                let note = Entry::Note(format!("{note}."), Tone::Quiet);
                self.session.entries.push(note);
            }
            hold.go(turn);
        }
    }

    /// Stops the agent's process, and every command it had Cellix run.
    pub fn stop(&mut self) {
        self.input = None;
        if let Some(mut child) = self.child.take() {
            kill_tree(&mut child);
        }
        for (_, mut run) in self.runs.drain() {
            kill_tree(&mut run.child);
        }
    }

    /// What a command Cellix runs for the agent has printed, its last lines, for its tool
    /// call in the conversation.
    pub fn run_output(&self, id: &str) -> Option<String> {
        let run = self.runs.get(id)?;
        let output = run.output.lock().unwrap_or_else(|e| e.into_inner());
        Some(output.0.clone())
    }

    /// Answers a `terminal/*` request, which is Cellix's to run. False for anything else.
    fn terminal(&mut self, message: &Value) -> bool {
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            return false;
        };
        if !method.starts_with("terminal/") {
            return false;
        }
        let Some(id) = message.get("id").cloned() else {
            return true;
        };
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let terminal = params
            .get("terminalId")
            .and_then(Value::as_str)
            .map(str::to_string);
        match method {
            "terminal/create" => match self.create_run(&params) {
                Ok(terminal) => self.session.respond(id, json!({"terminalId": terminal})),
                Err(words) => self.session.respond_error(id, INTERNAL_ERROR, &words),
            },
            "terminal/output" => match terminal.as_deref().and_then(|t| self.runs.get_mut(t)) {
                Some(run) => {
                    if run.exit.is_none() {
                        run.exit = exited(&mut run.child);
                    }
                    let (output, truncated) = {
                        let kept = run.output.lock().unwrap_or_else(|e| e.into_inner());
                        kept.clone()
                    };
                    let mut answer = json!({"output": output, "truncated": truncated});
                    if let Some(exit) = &run.exit {
                        answer["exitStatus"] = exit_json(exit);
                    }
                    self.session.respond(id, answer);
                }
                None => self.unknown_terminal(id),
            },
            "terminal/wait_for_exit" => {
                match terminal.as_deref().and_then(|t| self.runs.get_mut(t)) {
                    Some(run) => match &run.exit {
                        Some(exit) => {
                            let answer = exit_json(exit);
                            self.session.respond(id, answer);
                        }
                        None => run.waiting.push(id),
                    },
                    None => self.unknown_terminal(id),
                }
            }
            "terminal/kill" => match terminal.as_deref().and_then(|t| self.runs.get_mut(t)) {
                Some(run) => {
                    kill_tree(&mut run.child);
                    self.session.respond(id, json!({}));
                }
                None => self.unknown_terminal(id),
            },
            "terminal/release" => match terminal.as_deref().and_then(|t| self.runs.remove(t)) {
                Some(mut run) => {
                    kill_tree(&mut run.child);
                    for waiting in run.waiting.drain(..) {
                        self.session.respond_error(
                            waiting,
                            INTERNAL_ERROR,
                            "the terminal was released",
                        );
                    }
                    self.session.respond(id, json!({}));
                }
                None => self.unknown_terminal(id),
            },
            _ => {
                self.session
                    .respond_error(id, METHOD_NOT_FOUND, &format!("{method} isn't offered"))
            }
        }
        true
    }

    fn unknown_terminal(&mut self, id: Id) {
        self.session
            .respond_error(id, INVALID_PARAMS, "no terminal by that id");
    }

    /// Runs a command for the agent, its output and errors gathered together.
    fn create_run(&mut self, params: &Value) -> Result<String, String> {
        let program = params
            .get("command")
            .and_then(Value::as_str)
            .ok_or("no command")?;
        let args: Vec<&str> = params
            .get("args")
            .and_then(Value::as_array)
            .map(|args| args.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let cwd = params
            .get("cwd")
            .and_then(Value::as_str)
            .map(|cwd| self.session.absolute(cwd))
            .unwrap_or_else(|| self.session.root.clone());
        let limit = params
            .get("outputByteLimit")
            .and_then(Value::as_u64)
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(OUTPUT_KEPT);
        let mut command = if args.is_empty() && program.contains(char::is_whitespace) {
            // A whole command line in one string, as some agents send: the shell runs it.
            let mut shell = Command::new("sh");
            shell.arg("-c").arg(program);
            shell
        } else {
            let mut plain = Command::new(program);
            plain.args(&args);
            plain
        };
        command
            .current_dir(&cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(env) = params.get("env").and_then(Value::as_array) {
            for pair in env {
                let name = pair.get("name").and_then(Value::as_str);
                let value = pair.get("value").and_then(Value::as_str);
                if let (Some(name), Some(value)) = (name, value) {
                    command.env(name, value);
                }
            }
        }
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command
            .spawn()
            .map_err(|error| format!("{program} couldn't start: {error}"))?;
        let output = Arc::new(Mutex::new((String::new(), false)));
        for stream in [
            child
                .stdout
                .take()
                .map(|s| Box::new(s) as Box<dyn Read + Send>),
            child
                .stderr
                .take()
                .map(|s| Box::new(s) as Box<dyn Read + Send>),
        ]
        .into_iter()
        .flatten()
        {
            let output = output.clone();
            std::thread::Builder::new()
                .name("acp-run".into())
                .spawn(move || gather(stream, &output, limit))
                .ok();
        }
        self.next_run += 1;
        let terminal = format!("cellix-{}", self.next_run);
        self.runs.insert(
            terminal.clone(),
            Run {
                child,
                output,
                exit: None,
                waiting: Vec::new(),
            },
        );
        Ok(terminal)
    }

    /// Answers the waits on commands that have ended. Says whether one did.
    fn watch_runs(&mut self) -> bool {
        let mut answers = Vec::new();
        for run in self.runs.values_mut() {
            if run.exit.is_none() {
                run.exit = exited(&mut run.child);
            }
            if let Some(exit) = &run.exit {
                for waiting in run.waiting.drain(..) {
                    answers.push((waiting, exit_json(exit)));
                }
            }
        }
        let any = !answers.is_empty();
        for (id, answer) in answers {
            self.session.respond(id, answer);
        }
        any
    }

    /// Whether anything of the agent's runs: its own process, or a command it had Cellix run.
    /// A conversation kept open after the agent ended runs nothing.
    pub fn running(&self) -> bool {
        self.child.is_some() || self.runs_going()
    }

    /// Whether a command Cellix runs for the agent is still going: the loop keeps looking
    /// while one is, since its end pokes nothing.
    pub fn runs_going(&self) -> bool {
        self.runs.values().any(|run| run.exit.is_none())
    }
}

/// A file's bytes as the hash a buffer keeps of its file (`Buffer::disk_hash`): enough to tell
/// whether the file is still those bytes, without a copy of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bytes(pub(crate) u64);

impl Bytes {
    pub(crate) fn of(bytes: &[u8]) -> Self {
        Self(cellix_core::content_hash(bytes))
    }
}

/// How much an agent was given of one version of a file: all of it, or the parts it asked for.
#[derive(Clone, Debug)]
pub(crate) struct Given {
    /// The very text it was, or None where there was no file.
    pub(crate) version: Option<Bytes>,
    len: usize,
    parts: Vec<std::ops::Range<usize>>,
}

impl Given {
    pub(crate) fn new(text: &str) -> Self {
        Self {
            version: Some(Bytes::of(text.as_bytes())),
            len: text.len(),
            parts: Vec::new(),
        }
    }

    /// Told that there's no such file: it may only be made, while there's still none.
    pub(crate) fn nothing() -> Self {
        Self {
            version: None,
            len: 0,
            parts: Vec::new(),
        }
    }

    /// Adds the part `other` was given, where it's of the same version; else `other` is what the
    /// agent knows now.
    pub(crate) fn add(&mut self, other: Self) {
        if (self.version, self.len) == (other.version, other.len) {
            for part in other.parts {
                self.join(part);
            }
        } else {
            *self = other;
        }
    }

    pub(crate) fn part(mut self, part: std::ops::Range<usize>) -> Self {
        self.join(part);
        self
    }

    /// Adds a part, made one with those it meets or overlaps: the parts stay as few as the gaps
    /// between them, however often the same is read, by however many names.
    fn join(&mut self, mut part: std::ops::Range<usize>) {
        self.parts.retain(|known| {
            let apart = known.end < part.start || part.end < known.start;
            if !apart {
                part = known.start.min(part.start)..known.end.max(part.end);
            }
            apart
        });
        self.parts.push(part);
    }

    /// How many parts it's kept as.
    #[cfg(test)]
    pub(crate) fn pieces(&self) -> usize {
        self.parts.len()
    }

    /// Forgets the parts, not which version they were of: another conversation goes on from here,
    /// that was given none of them.
    pub(crate) fn forget_parts(&mut self) {
        self.parts.clear();
    }

    /// Whether the parts together are the whole text.
    pub(crate) fn whole(&self) -> bool {
        self.len == 0 || self.parts.contains(&(0..self.len))
    }
}

/// An ACP agent's tab in the side pane: the agent, what the person is writing to it, and how
/// far the conversation is scrolled. Messages typed in, or sent by Cellix or another agent,
/// while a turn is under way wait and go, in order, as it ends.
pub struct Tab {
    pub acp: Acp,
    pub input: crate::field::TextBox,
    /// Workspace-relative file references for the next prompt.
    pub(crate) context: Vec<PathBuf>,
    /// Changes actually written by Cellix, shared between clients.
    pub(crate) edits: Vec<edit::Edit>,
    /// What the agent was last given of each file it read or wrote through Cellix, a tab's
    /// unsaved text where it had any: a write is taken only where that very text still stands,
    /// so it never erases a change the agent didn't read, on disk or in a tab (#138, #304). By
    /// each name it asked for the file by: a link may lead elsewhere since.
    pub(crate) given: Vec<(PathBuf, Given)>,
    /// Rows the conversation is scrolled back from its end: 0 follows what comes.
    pub back: usize,
    /// Messages waiting for the turn under way to end.
    pub queued: Vec<String>,
    /// What the turn under way, or the last, was asked: the prompt its news carries.
    pub asked: Option<String>,
    /// How the last turn ended, by the protocol's stop reason, until another begins.
    pub ended: Option<String>,
    /// What the rest of Cellix was last told the agent is doing, so it's told only changes.
    pub said: Option<(cellix_agent::AgentState, String)>,
    /// The ask its row shows, as Cellix numbered it and the changes counted on it, and the
    /// inbox occurrence that stands for it: renewed at each change, once (#172).
    pub listed: Option<((String, u64), u64)>,
    /// How its card shows a request longer than it holds (#185).
    pub card: CardView,
}

/// How a card shows a request longer than it holds: opened to scroll, and from which row, for
/// the request it names (`Ask::card_request`); another request starts it over (#185).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CardView {
    pub of: String,
    pub open: bool,
    pub top: usize,
    /// Allow was pressed with rows unread: the count says from where.
    pub refused: bool,
    /// An edit's diffs shown under its compact card's rows, on a press on its change.
    pub diffs: bool,
}

impl Tab {
    pub fn new(acp: Acp) -> Self {
        Self {
            acp,
            input: crate::field::TextBox::new(""),
            context: Vec::new(),
            edits: Vec::new(),
            given: Vec::new(),
            back: 0,
            queued: Vec::new(),
            asked: None,
            ended: None,
            said: None,
            listed: None,
            card: CardView::default(),
        }
    }

    /// A key while the tab has the keyboard: typing goes in the box, Enter sends it,
    /// Shift+Enter or Alt+Enter starts a new line, Esc stops the turn under way, and the page
    /// keys scroll the conversation.
    pub fn key(&mut self, key: cellix_input::KeyEvent) -> bool {
        use cellix_input::Key;
        match key.key {
            Key::Enter if key.mods.shift || key.mods.alt => {
                self.input.insert("\n");
                true
            }
            Key::Enter => {
                self.submit();
                true
            }
            Key::Esc => self.stop(),
            Key::PageUp => {
                self.back = self.back.saturating_add(10);
                true
            }
            Key::PageDown => {
                self.back = self.back.saturating_sub(10);
                true
            }
            _ => self.input.key(key),
        }
    }

    /// Text put in the box, as a paste is.
    pub fn paste(&mut self, text: &str) {
        self.input.insert(text);
    }

    /// Sends what's in the box: now if the agent is ready, else once the turn under way ends.
    pub fn submit(&mut self) {
        let mut text = self.input.text().trim_end().to_string();
        if text.trim().is_empty() {
            return;
        }
        if !self.context.is_empty() {
            text.push_str("\n\nWorkspace files");
            for path in self.context.drain(..) {
                text.push_str("\n@");
                text.push_str(&path.to_string_lossy());
            }
        }
        self.input.clear();
        self.back = 0;
        if !self.acp.session.send(&text) {
            self.queued.push(text);
        }
    }

    /// Stops the turn under way. While its prompt is still held it's taken back instead: its
    /// words are in the box again, then those of the messages that waited behind it, in order,
    /// then what was being written.
    pub fn stop(&mut self) -> bool {
        let Some(text) = self.acp.take_back() else {
            return self.acp.session.cancel();
        };
        self.put_back(text);
        true
    }

    /// Puts a prompt the agent was never given in the box again. Says whether there was one.
    pub fn take_unsent(&mut self) -> bool {
        let unsent = self.acp.unsent();
        let found = unsent.is_some();
        if let Some(text) = unsent {
            self.put_back(text);
        }
        found
    }

    fn put_back(&mut self, text: String) {
        self.asked = None;
        let mut words = vec![text];
        words.append(&mut self.queued);
        if !self.input.text().trim().is_empty() {
            words.push(self.input.text().to_string());
        }
        self.input.set(words.join("\n\n"));
    }

    /// Sends the next message waiting, once the agent is ready for it. Says whether one went.
    pub fn send_queued(&mut self) -> bool {
        if self.queued.is_empty() || !self.acp.session.can_send() {
            return false;
        }
        let text = self.queued.remove(0);
        self.acp.session.send(&text)
    }
}

impl Drop for Acp {
    fn drop(&mut self) {
        self.stop();
    }
}

/// How a command ended, if it has.
fn exited(child: &mut Child) -> Option<(Option<i32>, Option<String>)> {
    let status = child.try_wait().ok()??;
    #[cfg(unix)]
    let signal = std::os::unix::process::ExitStatusExt::signal(&status).map(|s| match s {
        9 => "SIGKILL".to_string(),
        15 => "SIGTERM".to_string(),
        2 => "SIGINT".to_string(),
        other => format!("signal {other}"),
    });
    #[cfg(not(unix))]
    let signal = None;
    Some((status.code(), signal))
}

fn exit_json((code, signal): &(Option<i32>, Option<String>)) -> Value {
    json!({"exitCode": code, "signal": signal})
}

/// Gathers a stream into a command's output, cut from the start past its limit, at a
/// character's edge.
fn gather(mut stream: Box<dyn Read + Send>, output: &Mutex<(String, bool)>, limit: usize) {
    let mut buffer = [0u8; 8192];
    loop {
        let read = match stream.read(&mut buffer) {
            Ok(0) | Err(_) => return,
            Ok(read) => read,
        };
        let mut kept = output.lock().unwrap_or_else(|e| e.into_inner());
        kept.0.push_str(&String::from_utf8_lossy(&buffer[..read]));
        if kept.0.len() > limit {
            let mut cut = kept.0.len() - limit;
            while !kept.0.is_char_boundary(cut) {
                cut += 1;
            }
            kept.0.drain(..cut);
            kept.1 = true;
        }
    }
}

/// Ends a process and what it started: its process group, which it leads.
fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    if let Ok(pid) = i32::try_from(child.id()) {
        // SAFETY: a signal to a process group this process made; nothing else is touched.
        unsafe { libc::kill(-pid, libc::SIGTERM) };
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// A thread that writes lines to the agent in order, so nothing Cellix sends waits on the
/// agent reading.
fn writer(mut stdin: ChildStdin) -> Sender<String> {
    let (sender, receiver) = mpsc::channel::<String>();
    std::thread::Builder::new()
        .name("acp-write".into())
        .spawn(move || {
            for line in receiver {
                if stdin.write_all(line.as_bytes()).is_err() || stdin.flush().is_err() {
                    break;
                }
            }
        })
        .ok();
    sender
}

/// Reads a file's text for the agent as `fs/read_text_file` asks, from `line` (1-based) for
/// `limit` lines.
pub fn lines_of(text: &str, line: Option<usize>, limit: Option<usize>) -> String {
    text[lines_in(text, line, limit)].to_string()
}

/// Where in `text` those lines are, in bytes.
pub(crate) fn lines_in(
    text: &str,
    line: Option<usize>,
    limit: Option<usize>,
) -> std::ops::Range<usize> {
    let skip = line.unwrap_or(1).saturating_sub(1);
    let mut lines = text.split_inclusive('\n').map(str::len);
    let start = lines.by_ref().take(skip).sum::<usize>();
    let taken: usize = lines.take(limit.unwrap_or(usize::MAX)).sum();
    start..start + taken
}

#[cfg(test)]
mod tests;
