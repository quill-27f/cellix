//! An agent's transcript, read back as a page: what it was asked, what it said, each tool it
//! ran with what went in and what came back, in order. Claude Code keeps one JSON line per
//! event in `~/.claude/projects/<project>/<session>.jsonl`, Codex in a rollout log under
//! `~/.codex/sessions`. Everything in them is the agent's or a tool's text: it's shown, never
//! acted on, and what a tool printed goes in code blocks, so none of it is laid out as the
//! page's own.
//!
//! The same lines say how many tokens each reply took in, which is how full the agent's
//! context is, and that's what the agent's tab shows.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

/// Where Cellix keeps the pages it makes of transcripts, inside the project's `.cellix`.
pub const PAGES: &str = ".cellix/transcripts";
/// A step's output past this many lines is cut to its last ones.
const SHOWN_LINES: usize = 12;
/// What an agent's window is taken to be when its log doesn't say.
const WINDOW: u64 = 200_000;
/// From here the tab warns that the agent will soon compact, and from `FULL` that it's about to.
pub const WARN: u8 = 80;
pub const FULL: u8 = 95;
/// How much of a long prompt or input a step's one line keeps.
const SUMMARY: usize = 80;

/// One thing the agent did or said within a turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Text(String),
    Thinking(String),
    Tool(Tool),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tool {
    pub name: String,
    /// The input on one line: the command, the file, the pattern.
    pub summary: String,
    /// What came back.
    pub output: String,
    pub failed: bool,
    /// A word on the result, as `42 lines` or `+18 −2`.
    pub note: String,
    /// Whether its output is worth showing: a command's is, a file read whole isn't.
    pub show_output: bool,
    /// Its id in the log, which its result names.
    id: String,
}

/// A prompt and everything the agent did about it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Turn {
    pub prompt: String,
    pub items: Vec<Item>,
    /// Context at the turn's first reply and its last.
    pub context: Option<(u64, u64)>,
}

/// How full the context is, and what the session has used.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    /// Tokens the last reply took in, which is what the next one starts from.
    pub context: u64,
    pub window: u64,
    /// Every reply's input and output, added up.
    pub input: u64,
    pub output: u64,
    pub model: String,
}

impl Usage {
    /// How full the context is, in percent, once anything has been used.
    pub fn percent(&self) -> Option<u8> {
        if self.context == 0 || self.window == 0 {
            return None;
        }
        Some((self.context * 100 / self.window).min(100) as u8)
    }

    /// The tooltip on the agent's tab.
    pub fn describe(&self) -> String {
        let percent = self.percent().unwrap_or(0);
        let mut text = format!(
            "Context {} of {} ({percent}%)",
            tokens(self.context),
            tokens(self.window)
        );
        if percent >= FULL {
            text.push_str(", it compacts any moment");
        } else if percent >= WARN {
            text.push_str(", it compacts soon");
        }
        text.push_str(&format!(
            " · session {} in, {} out · right-click to open the transcript",
            tokens(self.input),
            tokens(self.output)
        ));
        text
    }
}

/// A count of tokens as a person reads it: 940, 41k, 3.1M.
pub fn tokens(count: u64) -> String {
    if count >= 1_000_000 {
        let tenths = (count + 50_000) / 100_000;
        if tenths.is_multiple_of(10) {
            format!("{}M", tenths / 10)
        } else {
            format!("{}.{}M", tenths / 10, tenths % 10)
        }
    } else if count >= 1_000 {
        format!("{}k", (count + 500) / 1_000)
    } else {
        count.to_string()
    }
}

/// Most of a transcript a page reads. A chat can run to hundreds of megabytes, where reading
/// and laying all of it out would freeze the window for many seconds; what's recent is what a
/// page is for, and the page says what it leaves out.
pub const TAIL_BYTES: u64 = 16 * 1_000_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Transcript {
    pub title: String,
    pub agent: String,
    pub turns: Vec<Turn>,
    pub usage: Usage,
    /// How big the transcript is when only its last `TAIL_BYTES` were read: the whole chat,
    /// which the page says isn't all shown here. None when it was read whole.
    pub whole: Option<u64>,
    /// A bounded stretch of a longer chat, read around words someone searched for: its page
    /// says so instead of saying the chat is cut short.
    pub window: bool,
    /// The words a search found, with a bounded window of their source, shown on a window's
    /// page even when the stretch holds no whole turn, as a giant tool-output line doesn't.
    pub found: Option<String>,
}

impl Transcript {
    /// What the agent last said: the words of the last turn that has any, after its last
    /// tool call, which is its answer rather than what it said on the way.
    pub fn last_reply(&self) -> Option<String> {
        let turn = self
            .turns
            .iter()
            .rev()
            .find(|t| t.items.iter().any(|i| matches!(i, Item::Text(_))))?;
        let after = turn
            .items
            .iter()
            .rposition(|i| matches!(i, Item::Tool(_)))
            .map_or(0, |at| at + 1);
        let words = |items: &[Item]| -> Vec<String> {
            let text = items.iter().filter_map(|i| match i {
                Item::Text(text) if !text.trim().is_empty() => Some(text.trim().to_string()),
                _ => None,
            });
            text.collect()
        };
        let answer = words(&turn.items[after..]);
        let answer = if answer.is_empty() {
            words(&turn.items)
        } else {
            answer
        };
        (!answer.is_empty()).then(|| answer.join("\n\n"))
    }
}

/// Reads a transcript, as Claude Code or Codex writes one, telling them apart by its lines.
pub fn read(path: &Path) -> std::io::Result<Transcript> {
    let text = std::fs::read_to_string(path)?;
    Ok(parse(&text))
}

/// Reads the last `most` bytes of a transcript, or all of it when it's that small. The line
/// the tail starts in the middle of is dropped: a chat's turns are what's shown, and its
/// recent ones are what a person looks through.
pub fn read_tail(path: &Path, most: u64) -> std::io::Result<Transcript> {
    let mut file = std::fs::File::open(path)?;
    let length = file.metadata()?.len();
    if length <= most {
        return read(path);
    }
    file.seek(SeekFrom::Start(length - most))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    let text = text.split_once('\n').map_or("", |(_, rest)| rest);
    let mut transcript = parse(text);
    transcript.whole = Some(length);
    Ok(transcript)
}

pub fn parse(text: &str) -> Transcript {
    let codex = text
        .lines()
        .take(5)
        .any(|line| line.contains("\"payload\""));
    if codex {
        parse_codex(text)
    } else {
        parse_claude(text)
    }
}

/// Takes `<system-reminder>` and the like out of what the user is shown to have typed:
/// Claude Code adds them to a prompt, and the person never wrote them.
fn typed(text: &str) -> String {
    let mut rest = text;
    let mut kept = String::new();
    while let Some(start) = rest.find("<system-reminder>") {
        kept.push_str(&rest[..start]);
        match rest[start..].find("</system-reminder>") {
            Some(end) => rest = &rest[start + end + "</system-reminder>".len()..],
            None => rest = "",
        }
    }
    kept.push_str(rest);
    let kept = kept.trim();
    // A slash command shows as what was typed.
    if let Some(name) = between(kept, "<command-name>", "</command-name>") {
        let args = between(kept, "<command-args>", "</command-args>").unwrap_or("");
        return format!("{} {}", name.trim(), args.trim())
            .trim()
            .to_string();
    }
    if kept.starts_with("<local-command") || kept.starts_with("<command-") {
        return String::new();
    }
    kept.to_string()
}

fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let start = text.find(open)? + open.len();
    let end = text[start..].find(close)? + start;
    Some(&text[start..end])
}

/// The text of a tool's result, which is a string or a list of text blocks.
fn result_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn one_line(text: &str) -> String {
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let first = first.trim();
    let more = text.trim().lines().count() > 1;
    if first.chars().count() > SUMMARY {
        let cut: String = first.chars().take(SUMMARY).collect();
        format!("{cut}…")
    } else if more {
        format!("{first} …")
    } else {
        first.to_string()
    }
}

fn line_count(text: &str) -> usize {
    if text.is_empty() {
        0
    } else {
        text.lines().count()
    }
}

/// A tool call as a step: its one line, and whether what it returns is worth showing.
fn tool(name: &str, input: &Value, cwd: &str, id: &str) -> Tool {
    let text = |key: &str| input[key].as_str().unwrap_or("").to_string();
    let path = |key: &str| {
        let full = text(key);
        let relative = full
            .strip_prefix(cwd)
            .map(|r| r.trim_start_matches('/'))
            .filter(|r| !cwd.is_empty() && !r.is_empty());
        relative.map_or(full.clone(), str::to_string)
    };
    let (summary, note, show_output) = match name {
        "Bash" | "shell" | "exec_command" | "local_shell" => {
            let command = match &input["command"] {
                Value::Array(words) => words
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" "),
                _ => text("command").if_empty(text("cmd")),
            };
            (one_line(&command), String::new(), true)
        }
        "Read" => (path("file_path"), String::new(), false),
        "Edit" | "MultiEdit" => {
            let (old, new) = match input["edits"].as_array() {
                Some(edits) => edits.iter().fold((0, 0), |(o, n), edit| {
                    (
                        o + line_count(edit["old_string"].as_str().unwrap_or("")),
                        n + line_count(edit["new_string"].as_str().unwrap_or("")),
                    )
                }),
                None => (
                    line_count(&text("old_string")),
                    line_count(&text("new_string")),
                ),
            };
            (path("file_path"), format!("+{new} −{old}"), false)
        }
        "Write" => {
            let lines = line_count(&text("content"));
            (path("file_path"), crate::lines_word(lines), false)
        }
        "Grep" | "Glob" => {
            let place = path("path");
            let summary = if place.is_empty() {
                text("pattern")
            } else {
                format!("{} in {place}", text("pattern"))
            };
            (summary, String::new(), false)
        }
        "WebFetch" => (text("url"), String::new(), false),
        "WebSearch" => (text("query"), String::new(), false),
        "Task" | "Agent" => (one_line(&text("description")), String::new(), true),
        "TodoWrite" => {
            let count = input["todos"].as_array().map_or(0, Vec::len);
            (format!("{count} to-dos"), String::new(), false)
        }
        _ => {
            // The first text it was given says best what it was for.
            let first = input
                .as_object()
                .and_then(|o| o.values().find_map(Value::as_str))
                .unwrap_or("");
            (one_line(first), String::new(), true)
        }
    };
    Tool {
        name: name.to_string(),
        summary,
        note,
        show_output,
        id: id.to_string(),
        ..Tool::default()
    }
}

trait IfEmpty {
    fn if_empty(self, other: String) -> String;
}

impl IfEmpty for String {
    fn if_empty(self, other: String) -> String {
        if self.is_empty() { other } else { self }
    }
}

/// Puts a tool's result on its step, found by the id they share.
fn settle(turns: &mut [Turn], id: &str, output: String, failed: bool) {
    let steps = turns
        .iter_mut()
        .rev()
        .flat_map(|t| t.items.iter_mut().rev());
    for item in steps {
        if let Item::Tool(tool) = item
            && tool.id == id
        {
            if !failed {
                tool.note = match tool.name.as_str() {
                    "Read" => crate::lines_word(line_count(&output)),
                    // Claude Code's search says how much it found first.
                    "Grep" | "Glob" => match output.lines().next() {
                        Some(first) if first.starts_with("Found ") => first[6..].to_string(),
                        _ => format!("{} found", line_count(&output)),
                    },
                    _ if tool.show_output && tool.note.is_empty() => "ok".to_string(),
                    _ => std::mem::take(&mut tool.note),
                };
            }
            tool.output = output;
            tool.failed = failed;
            return;
        }
    }
}

/// Adds a reply's context to its turn: the first sets where it started, each sets the end.
fn note_context(turns: &mut [Turn], context: u64) {
    if let Some(turn) = turns.last_mut() {
        turn.context = Some(match turn.context {
            Some((start, _)) => (start, context),
            None => (context, context),
        });
    }
}

fn last_turn(turns: &mut Vec<Turn>) -> &mut Turn {
    if turns.is_empty() {
        turns.push(Turn::default());
    }
    turns.last_mut().expect("just made sure")
}

/// The window a Claude model has, by its id and how much of it is used.
fn claude_window(model: &str, context: u64) -> u64 {
    cellix_agent::context::claude_window(model, context)
}

/// Whether a user entry is Claude Code's own: a reminder (`isMeta`), the summary it continues
/// a compacted session with (`isCompactSummary`), or a line shown only in its transcript.
pub(crate) fn written_by_claude_code(entry: &Value) -> bool {
    ["isMeta", "isCompactSummary", "isVisibleInTranscriptOnly"]
        .iter()
        .any(|flag| entry[*flag].as_bool() == Some(true))
}

fn parse_claude(text: &str) -> Transcript {
    let mut transcript = Transcript {
        agent: "Claude Code".to_string(),
        ..Transcript::default()
    };
    let mut turns: Vec<Turn> = Vec::new();
    let mut counted = String::new();
    for line in text.lines() {
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        // A subagent's own work, which its Task step stands for.
        if entry["isSidechain"].as_bool() == Some(true) {
            continue;
        }
        let cwd = entry["cwd"].as_str().unwrap_or("");
        match entry["type"].as_str() {
            Some("custom-title") => {
                if let Some(title) = entry["customTitle"].as_str() {
                    transcript.title = title.to_string();
                }
            }
            // Compacted: the context the last reply had is gone until the next reply says.
            Some("system") if entry["subtype"] == "compact_boundary" => {
                transcript.usage.context = 0;
            }
            Some("summary") if transcript.title.is_empty() => {
                transcript.title = entry["summary"].as_str().unwrap_or("").to_string();
            }
            // What Claude Code wrote itself isn't a prompt: a reminder, or the summary that
            // carries a compacted session on.
            Some("user") if !written_by_claude_code(&entry) => {
                let content = &entry["message"]["content"];
                if let Some(said) = content.as_str() {
                    let said = typed(said);
                    if !said.is_empty() {
                        turns.push(Turn {
                            prompt: said,
                            ..Turn::default()
                        });
                    }
                    continue;
                }
                for block in content.as_array().into_iter().flatten() {
                    match block["type"].as_str() {
                        Some("tool_result") => {
                            let id = block["tool_use_id"].as_str().unwrap_or("");
                            let output = result_text(&block["content"]);
                            let failed = block["is_error"].as_bool() == Some(true);
                            settle(&mut turns, id, output, failed);
                        }
                        Some("text") => {
                            let said = typed(block["text"].as_str().unwrap_or(""));
                            if !said.is_empty() {
                                turns.push(Turn {
                                    prompt: said,
                                    ..Turn::default()
                                });
                            }
                        }
                        _ => {}
                    }
                }
            }
            Some("assistant") => {
                let message = &entry["message"];
                let model = message["model"].as_str().unwrap_or("");
                if !model.is_empty() && !model.starts_with('<') {
                    transcript.usage.model = model.to_string();
                }
                let usage = &message["usage"];
                let id = message["id"].as_str().unwrap_or("");
                if usage.is_object() && id != counted {
                    // One reply is written a block a line, each with the same usage.
                    counted = id.to_string();
                    let field = |key: &str| usage[key].as_u64().unwrap_or(0);
                    let context = field("input_tokens")
                        + field("cache_creation_input_tokens")
                        + field("cache_read_input_tokens");
                    if context > 0 {
                        transcript.usage.context = context;
                        transcript.usage.input += context;
                        transcript.usage.output += field("output_tokens");
                        note_context(&mut turns, context);
                    }
                }
                for block in message["content"].as_array().into_iter().flatten() {
                    let item = match block["type"].as_str() {
                        Some("text") => {
                            let said = block["text"].as_str().unwrap_or("").trim();
                            (!said.is_empty()).then(|| Item::Text(said.to_string()))
                        }
                        Some("thinking") => {
                            let thought = block["thinking"].as_str().unwrap_or("").trim();
                            (!thought.is_empty()).then(|| Item::Thinking(thought.to_string()))
                        }
                        Some("tool_use") => Some(Item::Tool(tool(
                            block["name"].as_str().unwrap_or("Tool"),
                            &block["input"],
                            cwd,
                            block["id"].as_str().unwrap_or(""),
                        ))),
                        _ => None,
                    };
                    if let Some(item) = item {
                        last_turn(&mut turns).items.push(item);
                    }
                }
            }
            _ => {}
        }
    }
    let usage = &mut transcript.usage;
    usage.window = claude_window(&usage.model, usage.context);
    transcript.turns = turns;
    transcript
}

/// Whether what Codex gave the model as the user's is its own setup: its instructions and
/// surroundings, which it hands over as user text.
fn codex_setup(said: &str) -> bool {
    said.starts_with("<environment_context>")
        || said.starts_with("<user_instructions>")
        || said.starts_with("# AGENTS.md")
}

fn parse_codex(text: &str) -> Transcript {
    let mut transcript = Transcript {
        agent: "Codex".to_string(),
        ..Transcript::default()
    };
    let mut turns: Vec<Turn> = Vec::new();
    let mut cwd = String::new();
    for line in text.lines() {
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let payload = &entry["payload"];
        match (entry["type"].as_str(), payload["type"].as_str()) {
            (Some("session_meta"), _) => {
                cwd = payload["cwd"].as_str().unwrap_or("").to_string();
            }
            (Some("turn_context"), _) => {
                if let Some(model) = payload["model"].as_str() {
                    transcript.usage.model = model.to_string();
                }
            }
            (Some("response_item"), Some("message")) => {
                let said: Vec<&str> = payload["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|b| b["text"].as_str())
                    .collect();
                let said = said.join("\n");
                match payload["role"].as_str() {
                    Some("user") => {
                        let said = typed(&said);
                        if !said.is_empty() && !codex_setup(&said) {
                            turns.push(Turn {
                                prompt: said,
                                ..Turn::default()
                            });
                        }
                    }
                    Some("assistant") if !said.trim().is_empty() => {
                        last_turn(&mut turns)
                            .items
                            .push(Item::Text(said.trim().to_string()));
                    }
                    _ => {}
                }
            }
            (Some("response_item"), Some("reasoning")) => {
                let thought: Vec<&str> = payload["summary"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|b| b["text"].as_str())
                    .collect();
                let thought = thought.join("\n");
                if !thought.trim().is_empty() {
                    last_turn(&mut turns)
                        .items
                        .push(Item::Thinking(thought.trim().to_string()));
                }
            }
            (
                Some("response_item"),
                Some(kind @ ("function_call" | "custom_tool_call" | "local_shell_call")),
            ) => {
                let id = payload["call_id"].as_str().unwrap_or("");
                let name = payload["name"].as_str().unwrap_or(match kind {
                    "local_shell_call" => "local_shell",
                    _ => "tool",
                });
                // A function's arguments come as JSON in a string, a custom tool's as text.
                let input = match kind {
                    "local_shell_call" => payload["action"].clone(),
                    "custom_tool_call" => {
                        serde_json::json!({ "input": payload["input"].as_str().unwrap_or("") })
                    }
                    _ => payload["arguments"]
                        .as_str()
                        .and_then(|a| serde_json::from_str(a).ok())
                        .unwrap_or(Value::Null),
                };
                last_turn(&mut turns)
                    .items
                    .push(Item::Tool(tool(name, &input, &cwd, id)));
            }
            (Some("response_item"), Some("function_call_output" | "custom_tool_call_output")) => {
                let id = payload["call_id"].as_str().unwrap_or("");
                // Shell output comes wrapped with its exit code.
                let raw = &payload["output"];
                let wrapped = raw
                    .as_str()
                    .and_then(|o| serde_json::from_str::<Value>(o).ok())
                    .filter(Value::is_object);
                let (output, failed) = match wrapped {
                    Some(o) => (
                        o["output"].as_str().unwrap_or("").to_string(),
                        o["metadata"]["exit_code"].as_i64().is_some_and(|c| c != 0),
                    ),
                    None => (result_text(raw), false),
                };
                settle(&mut turns, id, output, failed);
            }
            (Some("event_msg"), Some("token_count")) => {
                let info = &payload["info"];
                let last = &info["last_token_usage"];
                let total = &info["total_token_usage"];
                if let Some(context) = last["input_tokens"].as_u64() {
                    transcript.usage.context = context;
                    note_context(&mut turns, context);
                }
                if let Some(input) = total["input_tokens"].as_u64() {
                    transcript.usage.input = input;
                }
                if let Some(output) = total["output_tokens"].as_u64() {
                    transcript.usage.output = output;
                }
                if let Some(window) = info["model_context_window"].as_u64() {
                    transcript.usage.window = window;
                }
            }
            _ => {}
        }
    }
    if transcript.usage.window == 0 {
        transcript.usage.window = WINDOW;
    }
    transcript.turns = turns;
    transcript
}

/// Where a step starts on the page, and how a comment there names it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Anchor {
    /// Counting from one.
    pub line: usize,
    pub name: String,
}

/// A fence longer than any run of backticks in `text`, so nothing in it can close it.
fn fence(text: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in text.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    "`".repeat((longest + 1).max(3))
}

/// Text as inline code, whatever backticks it holds.
fn code(text: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in text.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let ticks = "`".repeat(longest + 1);
    if longest == 0 {
        format!("{ticks}{text}{ticks}")
    } else {
        format!("{ticks} {text} {ticks}")
    }
}

/// Builds the page, and where each step on it starts.
struct Page {
    text: String,
    line: usize,
    anchors: Vec<Anchor>,
    /// Steps in a row make one tight list, so they read as rows, not paragraphs.
    listing: bool,
}

impl Page {
    fn push(&mut self, block: &str) {
        self.end_list();
        self.text.push_str(block);
        self.text.push_str("\n\n");
        self.line += block.lines().count().max(1) + 1;
    }

    /// One row of a list of steps.
    fn item(&mut self, line: &str) {
        self.text.push_str("- ");
        self.text.push_str(line);
        self.text.push('\n');
        self.line += 1;
        self.listing = true;
    }

    fn end_list(&mut self) {
        if std::mem::take(&mut self.listing) {
            self.text.push('\n');
            self.line += 1;
        }
    }

    /// Marks the next block as the start of a step.
    fn anchor(&mut self, name: String) {
        self.anchors.push(Anchor {
            line: self.line,
            name,
        });
    }
}

/// The transcript as a Markdown page, and its steps' places on it.
pub fn page(transcript: &Transcript) -> (String, Vec<Anchor>) {
    let mut page = Page {
        text: String::new(),
        line: 1,
        anchors: Vec::new(),
        listing: false,
    };
    let title = if transcript.title.trim().is_empty() {
        let first = transcript.turns.first().map_or("", |t| t.prompt.as_str());
        let named = one_line(first);
        if named.is_empty() {
            format!("{} transcript", transcript.agent)
        } else {
            named
        }
    } else {
        transcript.title.trim().to_string()
    };
    page.anchor("the title".to_string());
    page.push(&format!("# {}", title.replace('\n', " ")));
    let steps: usize = transcript
        .turns
        .iter()
        .map(|t| {
            t.items
                .iter()
                .filter(|i| matches!(i, Item::Tool(_)))
                .count()
        })
        .sum();
    let turns = transcript.turns.len();
    let mut about = vec![transcript.agent.clone()];
    if !transcript.usage.model.is_empty() {
        about.push(model_name(&transcript.usage.model));
    }
    let plural = |n: usize, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
    about.push(format!(
        "{}, {}",
        plural(turns, "turn"),
        plural(steps, "step")
    ));
    if let Some(percent) = transcript.usage.percent() {
        about.push(format!(
            "context {} of {} ({percent}%)",
            tokens(transcript.usage.context),
            tokens(transcript.usage.window)
        ));
    }
    about.push("read only".to_string());
    page.push(&format!("*{}*", about.join(" · ")));
    // A chat too big to read whole says so here, where reading starts: what's missing is
    // everything before the tail this page was made from.
    if transcript.window {
        let mut note = String::from(
            "> [!NOTE] A stretch of a longer chat\n\
             > This page holds the turns around the words you found. Show All Turns reads \
             every turn.",
        );
        if let Some(found) = &transcript.found {
            note.push_str(&format!("\n> Found: {found}"));
        }
        page.push(&note);
    } else if let Some(whole) = transcript.whole {
        let mb = |bytes: u64| format!("{:.0} MB", bytes as f64 / 1_000_000.0);
        page.push(&format!(
            "> [!NOTE] Earlier turns aren't shown\n\
             > This chat is {}, and its page holds the last {}.",
            mb(whole),
            mb(TAIL_BYTES)
        ));
    }
    for (number, turn) in transcript.turns.iter().enumerate() {
        let number = number + 1;
        let context = turn.context.map_or(String::new(), |(start, end)| {
            format!(" · context {} → {}", tokens(start), tokens(end))
        });
        page.anchor(format!("turn {number}"));
        page.push(&format!("## Turn {number}{context}"));
        if !turn.prompt.is_empty() {
            page.anchor(format!("turn {number}, your prompt"));
            let quoted: Vec<String> = turn.prompt.lines().map(|l| format!("> {l}")).collect();
            page.push(&format!("> [!NOTE] You\n{}", quoted.join("\n")));
        }
        let mut step = 0;
        for item in &turn.items {
            match item {
                Item::Text(said) => {
                    let after = if step == 0 {
                        String::new()
                    } else {
                        format!(" after step {step}")
                    };
                    page.anchor(format!("turn {number}, its reply{after}"));
                    page.push(said);
                }
                Item::Thinking(thought) => {
                    page.anchor(format!("turn {number}, its thinking"));
                    let first = one_line(thought);
                    page.push(&format!("*Thinking:* {}", first.replace('*', "\\*")));
                }
                Item::Tool(tool) => {
                    step += 1;
                    let name = format!(
                        "turn {number}, step {step} ({} {})",
                        tool.name, tool.summary
                    );
                    page.anchor(name);
                    let mut line = tool.name.clone();
                    if !tool.summary.is_empty() {
                        line.push(' ');
                        line.push_str(&code(&tool.summary));
                    }
                    if tool.failed {
                        // Marked, so the step that went wrong is the one the eye finds.
                        line.push_str(" · ==failed==");
                    } else if !tool.note.is_empty() {
                        line.push_str(&format!(" · {}", tool.note));
                    }
                    page.item(&line);
                    let output = tool.output.trim_end();
                    if (tool.show_output || tool.failed) && !output.trim().is_empty() {
                        let shown = shown_output(output, tool.failed);
                        let fence = fence(&shown);
                        page.push(&format!("{fence}\n{shown}\n{fence}"));
                    }
                }
            }
        }
    }
    page.end_list();
    (page.text, page.anchors)
}

/// What of a step's output the page shows: its last lines, and from a failure the lines
/// that say what failed too, with what's left out said where it was.
fn shown_output(output: &str, failed: bool) -> String {
    let lines: Vec<&str> = output.lines().collect();
    if lines.len() <= SHOWN_LINES {
        return lines.join("\n");
    }
    let mut keep = vec![false; lines.len()];
    for flag in keep.iter_mut().rev().take(SHOWN_LINES / 2) {
        *flag = true;
    }
    if failed {
        let telling = |line: &str| {
            let lower = line.to_lowercase();
            ["error", "fail", "panic", "exception"]
                .iter()
                .any(|word| lower.contains(word))
        };
        let mut kept = 0;
        for index in 0..lines.len() {
            if kept < SHOWN_LINES && telling(lines[index]) {
                keep[index] = true;
                if let Some(next) = keep.get_mut(index + 1) {
                    *next = true;
                }
                kept += 1;
            }
        }
    } else {
        for flag in keep.iter_mut().rev().take(SHOWN_LINES) {
            *flag = true;
        }
    }
    let mut shown = Vec::new();
    let mut gap = 0;
    for (line, kept) in lines.iter().zip(keep) {
        if kept {
            if gap > 0 {
                shown.push(format!("… {gap} lines left out"));
                gap = 0;
            }
            shown.push((*line).to_string());
        } else {
            gap += 1;
        }
    }
    shown.join("\n")
}

/// A Claude model as people say it: `claude-opus-5-5` is Opus 5.5. Others stay as named.
fn model_name(model: &str) -> String {
    let Some(rest) = model.strip_prefix("claude-") else {
        return model.to_string();
    };
    let mut parts = rest.split('-');
    let Some(family) = parts
        .next()
        .filter(|f| !f.is_empty() && f.chars().all(|c| c.is_ascii_alphabetic()))
    else {
        return model.to_string();
    };
    let version: Vec<&str> = parts
        .take_while(|p| p.len() <= 2 && p.chars().all(|c| c.is_ascii_digit()))
        .collect();
    let mut named: String = family[..1].to_uppercase() + &family[1..];
    if !version.is_empty() {
        named.push(' ');
        named.push_str(&version.join("."));
    }
    named
}

/// The name of the step a line of the page is in.
pub fn step_at(anchors: &[Anchor], line: usize) -> Option<&str> {
    anchors
        .iter()
        .take_while(|a| a.line <= line)
        .last()
        .map(|a| a.name.as_str())
}

/// The file beside a page that keeps its steps' places.
pub fn anchors_file(page: &Path) -> PathBuf {
    page.with_extension("steps.json")
}

/// The steps of a page written by `write_page`, if it is one.
pub fn anchors_of(page: &Path) -> Vec<Anchor> {
    std::fs::read(anchors_file(page))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Writes the page of a transcript into the project, and where its steps are beside it.
pub fn write_page(root: &Path, name: &str, transcript: &Transcript) -> std::io::Result<PathBuf> {
    write_page_with_text(root, name, transcript).map(|(path, _)| path)
}

pub fn write_page_with_text(
    root: &Path,
    name: &str,
    transcript: &Transcript,
) -> std::io::Result<(PathBuf, String)> {
    let folder = root.join(PAGES);
    std::fs::create_dir_all(&folder)?;
    // Like threads and plans, these are Cellix's notes, not the project's.
    let ignore = folder.join(".gitignore");
    if !ignore.exists() {
        std::fs::write(&ignore, "*\n")?;
    }
    let path = folder.join(format!("{name}.md"));
    let (text, anchors) = page(transcript);
    // Unchanged, it's left alone, so an open page isn't read again for nothing.
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        std::fs::write(&path, &text)?;
        std::fs::write(anchors_file(&path), serde_json::to_vec(&anchors)?)?;
    }
    Ok((path, text))
}

/// Whether a file is one of these pages.
pub fn is_page(root: &Path, path: &Path) -> bool {
    path.starts_with(root.join(PAGES)) && path.extension().is_some_and(|e| e == "md")
}

/// The page's file name for an agent's session.
pub fn page_name(agent: &str, session: &str) -> String {
    let agent: String = agent
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_lowercase();
    let session: String = session
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(36)
        .collect();
    format!("{agent}-{session}")
}

/// What a page's tab says: whose transcript it is, from its file's name.
pub fn page_title(page: &Path) -> String {
    let stem = page.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let agent = match stem.split('-').next().unwrap_or("") {
        "claudecode" => "Claude Code",
        "codex" => "Codex",
        "geminicli" => "Gemini CLI",
        _ => "Agent",
    };
    if stem.ends_with("-all") {
        format!("Transcript · {agent} · All")
    } else if stem.contains("-at-") {
        format!("Transcript · {agent} · Found")
    } else {
        format!("Transcript · {agent}")
    }
}

/// What a stopped read of all a chat's turns says.
pub const STOPPED: &str = "Reading the chat stopped";

/// Reads every turn of a chat and writes its page, or stops when `cancel` says so: a stopped
/// read leaves no page behind, whether it's stopped before the page is written or just after.
pub fn write_all(
    root: &Path,
    name: &str,
    source: &Path,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<PathBuf, String> {
    use std::sync::atomic::Ordering;
    let mut ask = |_: u64| !cancel.load(Ordering::SeqCst);
    let transcript = read_whole(source, &mut ask)
        .map_err(|e| format!("Could not read the chat: {e}"))?
        .ok_or_else(|| STOPPED.to_string())?;
    let page = write_page(root, name, &transcript)
        .map_err(|e| format!("Could not write all of the chat: {e}"))?;
    if cancel.load(Ordering::SeqCst) {
        let _ = std::fs::remove_file(&page);
        return Err(STOPPED.to_string());
    }
    Ok(page)
}

/// Reads a chat's whole file in bounded takes, `ask` being given the bytes read so far before
/// each and stopping it by returning false. None means it was stopped before the end.
pub fn read_whole(
    path: &Path,
    ask: &mut dyn FnMut(u64) -> bool,
) -> std::io::Result<Option<Transcript>> {
    let mut file = std::fs::File::open(path)?;
    let mut buf = vec![0u8; SEARCH_CHUNK];
    let mut text = String::new();
    let mut read = 0u64;
    loop {
        if !ask(read) {
            return Ok(None);
        }
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        read += n as u64;
        text.push_str(&String::from_utf8_lossy(&buf[..n]));
    }
    Ok(Some(parse(&text)))
}

/// Most matches a search of a whole chat keeps: a bounded window of what it found, earliest
/// first, rather than every hit in a chat that says a word a thousand times.
pub const MAX_SOURCE_MATCHES: usize = 50;
/// Bytes a match's snippet shows before and after its words.
const SNIPPET: usize = 80;
/// Bytes read at a time by a search of a chat's own file, and so how often it can be stopped.
const SEARCH_CHUNK: usize = 256 * 1024;
/// Bytes of source a found page holds either side of its match: a bounded page, never the
/// whole chat.
pub const AROUND_BYTES: u64 = 256 * 1024;

/// One hit in a chat's own file: where it is, its line counting from one, and a bounded window
/// of the source around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceMatch {
    pub at: u64,
    pub line: usize,
    pub before: String,
    pub found: String,
    pub after: String,
}

impl SourceMatch {
    /// The words with their bounded window around them on one line, for a list.
    pub fn snippet(&self) -> String {
        let mut out = String::new();
        if !self.before.is_empty() {
            out.push('…');
            out.push_str(&self.before);
            out.push(' ');
        }
        out.push_str(&self.found);
        if !self.after.is_empty() {
            out.push(' ');
            out.push_str(&self.after);
            out.push('…');
        }
        out
    }
}

/// What a search of a chat's own file found, and whether it stopped at its window's end with
/// more still there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub matches: Vec<SourceMatch>,
    pub more: bool,
}

/// Searches a chat's own file for `query`, in bounded reads and a bounded window: `ask` is
/// given the bytes read so far before each read and stops it by returning false. A line may
/// run to megabytes, as a tool's output does; it is scanned as it streams, never held whole,
/// and a match's snippet is cut from the bytes either side of it. At most `most` matches are
/// kept, earliest first. None means it was stopped.
pub fn search_source(
    path: &Path,
    query: &str,
    most: usize,
    ask: &mut dyn FnMut(u64) -> bool,
) -> std::io::Result<Option<Found>> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(Some(Found::default()));
    }
    let needle = query.as_bytes();
    let mut file = std::fs::File::open(path)?;
    let mut chunk = vec![0u8; SEARCH_CHUNK];
    // Bytes kept from the last read: enough for a match across the seam and the words before
    // it, so nothing re-reads or re-scans a line that has gone past.
    let keep = SNIPPET + needle.len();
    let mut carry: Vec<u8> = Vec::new();
    // The line number of carry's first byte, counting from one.
    let mut carry_line = 1usize;
    let mut read = 0u64;
    // Matches before this byte are already kept or were found to be beyond the window.
    let mut emitted_to = 0u64;
    let mut found = Found::default();
    loop {
        if !ask(read) {
            return Ok(None);
        }
        let n = file.read(&mut chunk)?;
        let eof = n == 0;
        let base = read - carry.len() as u64;
        let mut buffer = std::mem::take(&mut carry);
        buffer.extend_from_slice(&chunk[..n]);
        read += n as u64;
        let mut from = 0usize;
        while from + needle.len() <= buffer.len() {
            let Some(seen) = find_bytes(&buffer[from..], needle) else {
                break;
            };
            let index = from + seen;
            let at = base + index as u64;
            from = index + 1;
            if at < emitted_to {
                continue;
            }
            if found.matches.len() >= most {
                found.more = true;
                return Ok(Some(found));
            }
            let after = index + needle.len();
            // The snippet's words after the match must be in hand before it's kept; a match
            // at the end of a read waits for the next one, and at the file's end takes what
            // it has.
            if !eof && after + SNIPPET > buffer.len() {
                break;
            }
            let line = carry_line + buffer[..index].iter().filter(|b| **b == b'\n').count();
            found.matches.push(SourceMatch {
                at,
                line,
                before: side(&buffer[..index], false),
                found: String::from_utf8_lossy(&buffer[index..after]).into_owned(),
                after: side(&buffer[after..], true),
            });
            emitted_to = at + needle.len() as u64;
        }
        if eof {
            break;
        }
        // Keep the seam, counting the lines that pass out of it.
        let cut = buffer.len().saturating_sub(keep);
        carry_line += buffer[..cut].iter().filter(|b| **b == b'\n').count();
        carry = buffer[cut..].to_vec();
    }
    Ok(Some(found))
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Up to `SNIPPET` bytes from the end of a line's prefix (the words before a match), or the
/// start of its suffix (the words after), whitespace as one space. Only the bytes kept are
/// turned into text: a match in a megabyte line doesn't build the megabytes before it.
fn side(bytes: &[u8], from_start: bool) -> String {
    let kept = if from_start {
        &bytes[..bytes.len().min(SNIPPET)]
    } else {
        &bytes[bytes.len().saturating_sub(SNIPPET)..]
    };
    String::from_utf8_lossy(kept)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// A bounded stretch of a chat's own file around byte `at`, as the turns it holds: from the
/// line after `at - span`, to the line before `at + span`. A `window` transcript says so on
/// its page, and its turns are numbered from one within the stretch.
pub fn read_around(path: &Path, at: u64, span: u64, found: &str) -> std::io::Result<Transcript> {
    let mut file = std::fs::File::open(path)?;
    let length = file.metadata()?.len();
    let start = at.saturating_sub(span);
    let end = at.saturating_add(span).min(length);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::with_capacity((end - start) as usize);
    file.take(end - start).read_to_end(&mut bytes)?;
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    // A window inside one huge line has no newline to trim at; it's kept whole, and its page
    // says the words found even though no whole turn of JSON parses out of it.
    if start > 0
        && let Some((_, rest)) = text.split_once('\n')
    {
        text = rest.to_string();
    }
    if end < length
        && let Some((rest, _)) = text.rsplit_once('\n')
    {
        text = rest.to_string();
    }
    let mut transcript = parse(&text);
    transcript.window = true;
    if !found.trim().is_empty() {
        transcript.found = Some(found.trim().to_string());
    }
    Ok(transcript)
}

/// Writes the bounded page of turns around a found line, unless it's stopped before or after
/// the read. The page holds `AROUND_BYTES` of source either side, never the whole chat.
pub fn write_around(
    root: &Path,
    name: &str,
    source: &Path,
    at: u64,
    found: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<PathBuf, String> {
    use std::sync::atomic::Ordering;
    if cancel.load(Ordering::SeqCst) {
        return Err(STOPPED.to_string());
    }
    let transcript = read_around(source, at, AROUND_BYTES, found)
        .map_err(|e| format!("Could not read the chat around that line: {e}"))?;
    if cancel.load(Ordering::SeqCst) {
        return Err(STOPPED.to_string());
    }
    write_page(root, name, &transcript)
        .map_err(|e| format!("Could not write the page around that line: {e}"))
}

/// Next to a page made from a chat's last bytes, the chat's own file: kept so every turn can
/// be read when the person asks for all of them, even after a restart.
pub fn write_source(page: &Path, source: &Path) -> std::io::Result<()> {
    std::fs::write(
        page.with_extension("source"),
        source.to_string_lossy().as_bytes(),
    )
}

/// The chat a page was made from, when its file is still beside it.
pub fn source_of(page: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(page.with_extension("source")).ok()?;
    let source = PathBuf::from(text.trim());
    source.is_file().then_some(source)
}

/// Where an agent keeps a session's transcript, when its hooks didn't say: Claude Code under
/// its projects folder, Codex in its dated sessions folders, each named by the session's id.
pub fn find(agent: &str, session: &str) -> Option<PathBuf> {
    if session.is_empty() {
        return None;
    }
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let home = var("HOME").or_else(|| var("USERPROFILE"))?;
    match agent {
        "Claude Code" => {
            let base = var("CLAUDE_CONFIG_DIR").unwrap_or_else(|| home.join(".claude"));
            let wanted = format!("{session}.jsonl");
            std::fs::read_dir(base.join("projects"))
                .ok()?
                .flatten()
                .map(|project| project.path().join(&wanted))
                .find(|path| path.is_file())
        }
        "Codex" => {
            let base = var("CODEX_HOME").unwrap_or_else(|| home.join(".codex"));
            let ending = format!("{session}.jsonl");
            // sessions/YYYY/MM/DD/rollout-<time>-<id>.jsonl, newest days first.
            let mut found = None;
            walk(&base.join("sessions"), 4, &mut |path| {
                let named = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if named.starts_with("rollout-") && named.ends_with(&ending) {
                    found = Some(path.to_path_buf());
                    true
                } else {
                    false
                }
            });
            found
        }
        _ => None,
    }
}

/// Codex's own folder: `CODEX_HOME`, or `.codex` in the home folder.
pub fn codex_home() -> Option<PathBuf> {
    let var = |name: &str| {
        let value = std::env::var_os(name).filter(|value| !value.is_empty());
        value.map(PathBuf::from)
    };
    var("CODEX_HOME").or_else(|| Some(var("HOME").or_else(|| var("USERPROFILE"))?.join(".codex")))
}

/// How far a file's times may be from a session's and still count as within it.
const CODEX_SLACK: std::time::Duration = std::time::Duration::from_secs(2);
/// The most of a rollout's first line read: Codex puts its whole instructions in it.
const CODEX_META: u64 = 4 << 20;

/// The conversations Codex keeps under `home` that a Codex tab in `folder`, running from
/// `started` until `ended`, could have held, newest written first, by id and rollout: its own
/// top-level ones in that folder (not the threads its helpers and reviewers run) that existed
/// before the tab stopped and were written to after it started. For a Codex tab whose hooks
/// never said which conversation it held, as when Cellix's Codex plugin isn't installed: a
/// tab lost with its terminal on 13 December 2026 could only be started blank, and its
/// conversation went on unseen in Codex's background server.
pub fn codex_conversations(
    home: &Path,
    folder: &Path,
    started: Option<std::time::SystemTime>,
    ended: Option<std::time::SystemTime>,
) -> Vec<(String, PathBuf)> {
    use std::io::BufRead;
    let canonical = dunce::canonicalize(folder).ok();
    let here = |cwd: &str| {
        let cwd = Path::new(cwd);
        cwd == folder || canonical.as_deref().is_some_and(|c| cwd == c)
    };
    let mut found = Vec::new();
    walk(&home.join("sessions"), 4, &mut |path| {
        let named = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if !named.starts_with("rollout-") || !named.ends_with(".jsonl") {
            return false;
        }
        let Ok(meta) = std::fs::metadata(path) else {
            return false;
        };
        let Ok(written) = meta.modified() else {
            return false;
        };
        if started.is_some_and(|started| written + CODEX_SLACK < started) {
            return false;
        }
        // Begun after the tab stopped, it's another tab's.
        if let (Some(ended), Ok(made)) = (ended, meta.created())
            && made > ended + CODEX_SLACK
        {
            return false;
        }
        let Ok(file) = std::fs::File::open(path) else {
            return false;
        };
        let mut line = String::new();
        if std::io::BufReader::new(file.take(CODEX_META))
            .read_line(&mut line)
            .is_err()
        {
            return false;
        }
        let Ok(first) = serde_json::from_str::<Value>(&line) else {
            return false;
        };
        let payload = &first["payload"];
        let own = match payload["thread_source"].as_str() {
            Some(source) => source == "user",
            // Before Codex said so, a helper's thread named its parent in its source.
            None => !payload["source"].is_object(),
        };
        let id = payload["id"].as_str().or(payload["session_id"].as_str());
        if first["type"] == "session_meta"
            && own
            && payload["cwd"].as_str().is_some_and(here)
            && let Some(id) = id.filter(|id| !id.is_empty())
        {
            found.push((written, id.to_string(), path.to_path_buf()));
        }
        false
    });
    found.sort_by_key(|a| std::cmp::Reverse(a.0));
    found.into_iter().map(|(_, id, path)| (id, path)).collect()
}

/// The conversations Claude Code keeps under `home` that a Claude Code tab in `folder`, running
/// from `started` until `ended`, could have held, newest written first, by id and transcript:
/// those in the project's own folder of transcripts (not a helper's, which are kept apart)
/// written to after the tab started and begun before it stopped. For a tab whose word of its
/// conversation never reached Cellix before its host went, so it can be resumed rather than
/// started blank, as Codex's can (`codex_conversations`).
pub fn claude_conversations(
    home: &Path,
    folder: &Path,
    started: Option<std::time::SystemTime>,
    ended: Option<std::time::SystemTime>,
) -> Vec<(String, PathBuf)> {
    let mut found = Vec::new();
    let mut folders = vec![project_folder(&folder.display().to_string())];
    if let Ok(real) = dunce::canonicalize(folder) {
        folders.push(project_folder(&real.display().to_string()));
    }
    folders.dedup();
    for named in folders {
        let entries = std::fs::read_dir(home.join("projects").join(named));
        for entry in entries.into_iter().flatten().flatten() {
            let path = entry.path();
            let Some(id) = path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(".jsonl"))
            else {
                continue;
            };
            if id.starts_with("agent-") || id.is_empty() {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let Ok(written) = meta.modified() else {
                continue;
            };
            if started.is_some_and(|started| written + CODEX_SLACK < started) {
                continue;
            }
            if let (Some(ended), Ok(made)) = (ended, meta.created())
                && made > ended + CODEX_SLACK
            {
                continue;
            }
            found.push((written, id.to_string(), path));
        }
    }
    found.sort_by_key(|a| std::cmp::Reverse(a.0));
    found.into_iter().map(|(_, id, path)| (id, path)).collect()
}

/// Claude Code's own folder: `CLAUDE_CONFIG_DIR`, or `.claude` in the home folder.
pub fn claude_home() -> Option<PathBuf> {
    let var = |name: &str| {
        let value = std::env::var_os(name).filter(|value| !value.is_empty());
        value.map(PathBuf::from)
    };
    let home = || var("HOME").or_else(|| var("USERPROFILE"));
    var("CLAUDE_CONFIG_DIR").or_else(|| Some(home()?.join(".claude")))
}

/// What Claude Code says of one of its processes, in the file it keeps for each one running
/// (`sessions/<pid>.json` in its own folder) and rewrites as things change: the conversation
/// it holds now, which /clear and /resume change, where that conversation's transcript is
/// once it has one, and a name the person gave it. Read whatever version of Cellix's hooks
/// it runs, or none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Registered {
    pub session: String,
    pub cwd: String,
    pub transcript: Option<PathBuf>,
    /// A name the person gave it (/rename, or one it was started with), not one made from
    /// its folder's.
    pub name: Option<String>,
}

/// What Claude Code calls a project's folder of transcripts: its path with everything but
/// letters and digits as `-`, one for each of JavaScript's letters. A path over 200 has a hash
/// after its first 200, which isn't worked out here: its transcript is looked for by the
/// session instead.
pub(crate) fn project_folder(cwd: &str) -> String {
    let mut folder = String::with_capacity(cwd.len());
    for c in cwd.chars() {
        if c.is_ascii_alphanumeric() {
            folder.push(c);
        } else {
            folder.extend(std::iter::repeat_n('-', c.len_utf16()));
        }
    }
    folder
}

/// Where Claude Code keeps a conversation's transcript: in its project's folder, or another
/// one, as when its folder was named from where it started and it has moved since.
fn claude_transcript(home: &Path, cwd: &str, session: &str) -> Option<PathBuf> {
    let projects = home.join("projects");
    let wanted = format!("{session}.jsonl");
    let first = (!cwd.is_empty()).then(|| projects.join(project_folder(cwd)).join(&wanted));
    if let Some(first) = first.filter(|path| path.is_file()) {
        return Some(first);
    }
    let folders = std::fs::read_dir(&projects).ok()?.flatten();
    (folders.map(|folder| folder.path().join(&wanted))).find(|path| path.is_file())
}

/// Reads the file Claude Code keeps for process `pid`.
fn registered(home: &Path, file: &Path, pid: u32) -> Option<Registered> {
    let entry: Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    // One left by a process that ended without taking it away, its number since another's.
    if entry["pid"].as_u64() != Some(u64::from(pid)) {
        return None;
    }
    let session = entry["sessionId"].as_str().filter(|id| !id.is_empty())?;
    let cwd = entry["cwd"].as_str().unwrap_or("").to_string();
    let given = entry["nameSource"].as_str() != Some("derived");
    let name = entry["name"]
        .as_str()
        .map(str::trim)
        .filter(|n| given && !n.is_empty());
    Some(Registered {
        session: session.to_string(),
        transcript: claude_transcript(home, &cwd, session),
        cwd,
        name: name.map(str::to_string),
    })
}

/// Follows what Claude Code says of the processes asked about, each one's file read again only
/// once it has changed; until its conversation has a transcript, only that is looked for.
#[derive(Debug, Default)]
pub struct Sessions {
    seen: HashMap<u32, (std::time::SystemTime, Option<Registered>)>,
}

impl Sessions {
    /// What Claude Code last said of process `pid`, if it's one of its own.
    pub fn get(&self, pid: u32) -> Option<&Registered> {
        self.seen.get(&pid)?.1.as_ref()
    }

    /// Looks again at what `home` says of `pids`, and forgets the others.
    pub fn refresh(&mut self, home: &Path, pids: &[u32]) {
        self.seen.retain(|pid, _| pids.contains(pid));
        for &pid in pids {
            let file = home.join("sessions").join(format!("{pid}.json"));
            let Ok(changed) = std::fs::metadata(&file).and_then(|m| m.modified()) else {
                self.seen.remove(&pid);
                continue;
            };
            match self.seen.get_mut(&pid) {
                Some((at, found)) if *at == changed => {
                    if let Some(found) = found.as_mut().filter(|f| f.transcript.is_none()) {
                        let wanted = format!("{}.jsonl", found.session);
                        let path = home.join("projects").join(project_folder(&found.cwd));
                        found.transcript = Some(path.join(wanted)).filter(|p| p.is_file());
                    }
                }
                _ => {
                    let found = registered(home, &file, pid);
                    self.seen.insert(pid, (changed, found));
                }
            }
        }
    }
}

/// Looks through a folder `depth` deep, newest names first, until `found` says stop.
fn walk(folder: &Path, depth: usize, found: &mut dyn FnMut(&Path) -> bool) -> bool {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return false;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    paths.reverse();
    for path in paths {
        if path.is_dir() {
            if depth > 0 && walk(&path, depth - 1, found) {
                return true;
            }
        } else if found(&path) {
            return true;
        }
    }
    false
}

/// Longer than any line that titles a conversation: longer ones aren't looked at for one.
const TITLE_LINE: usize = 4096;

/// Follows a transcript as it grows, reading only what's new, for the context on a tab, and
/// its title, which names the tab while the agent's terminal title doesn't.
#[derive(Debug, Default)]
pub struct Meter {
    pub path: PathBuf,
    read: u64,
    /// The end of a line cut off by the last read.
    partial: String,
    codex: Option<bool>,
    counted: String,
    pub usage: Usage,
    /// The conversation's titles as Claude Code keeps them, the latest of each kind: one the
    /// person gave it (/rename), one Claude Code wrote, and an older version's summary.
    custom_title: Option<String>,
    ai_title: Option<String>,
    summary: Option<String>,
    /// The first thing the person asked in it, as its tab can be named by: read from the
    /// transcript itself, so it's known whatever the hooks that reported it could say.
    first_prompt: Option<String>,
}

impl Meter {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            ..Self::default()
        }
    }

    /// Reads what was added since last time. Cheap when nothing was.
    pub fn refresh(&mut self) {
        let Ok(mut file) = std::fs::File::open(&self.path) else {
            return;
        };
        let length = file.metadata().map_or(0, |m| m.len());
        if length < self.read {
            // Rewritten from the start.
            *self = Self::new(std::mem::take(&mut self.path));
        }
        if length == self.read || file.seek(SeekFrom::Start(self.read)).is_err() {
            return;
        }
        let mut bytes = Vec::new();
        if file.read_to_end(&mut bytes).is_err() {
            return;
        }
        self.read += bytes.len() as u64;
        let mut text = std::mem::take(&mut self.partial);
        text.push_str(&String::from_utf8_lossy(&bytes));
        let complete = text.rfind('\n').map_or(0, |end| end + 1);
        self.partial = text[complete..].to_string();
        for line in text[..complete].lines() {
            self.take(line);
        }
        if self.codex != Some(true) {
            self.usage.window = claude_window(&self.usage.model, self.usage.context);
        } else if self.usage.window == 0 {
            self.usage.window = WINDOW;
        }
    }

    /// The conversation's title, as Claude Code's /resume lists it: the one the person gave
    /// it, or the one it wrote, or else its summary.
    pub fn title(&self) -> Option<&str> {
        (self.custom_title.as_deref())
            .or(self.ai_title.as_deref())
            .or(self.summary.as_deref())
    }

    /// The first thing the person asked in the conversation, its first line made one, as a
    /// prompt hook says it (`cellix_agent::hook::asked`).
    pub fn asked(&self) -> Option<&str> {
        self.first_prompt.as_deref()
    }

    /// Notes the first prompt the person typed, while none is known: not what Claude Code or
    /// Codex wrote as the user's for themselves, a tool's result, a helper's prompt, or a
    /// command such as /clear.
    fn take_prompt(&mut self, line: &str, codex: bool) {
        let user = if codex {
            line.contains("\"role\":\"user\"")
        } else {
            line.contains("\"type\":\"user\"")
        };
        if !user || line.contains("\"isSidechain\":true") || line.contains("\"tool_result\"") {
            return;
        }
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            return;
        };
        let said = if codex {
            let payload = &entry["payload"];
            let message = entry["type"] == "response_item" && payload["type"] == "message";
            if !message || payload["role"] != "user" {
                return;
            }
            let blocks = payload["content"].as_array().into_iter().flatten();
            let text: Vec<&str> = blocks.filter_map(|b| b["text"].as_str()).collect();
            let said = typed(&text.join("\n"));
            if codex_setup(&said) {
                return;
            }
            said
        } else {
            if entry["type"] != "user" || written_by_claude_code(&entry) {
                return;
            }
            let content = &entry["message"]["content"];
            let first_text = || {
                let blocks = content.as_array().into_iter().flatten();
                let text = blocks
                    .filter(|b| b["type"] == "text")
                    .find_map(|b| b["text"].as_str());
                typed(text.unwrap_or(""))
            };
            content.as_str().map_or_else(first_text, typed)
        };
        let asked = cellix_agent::hook::asked(&said);
        if !asked.is_empty() {
            self.first_prompt = Some(asked);
        }
    }

    /// Notes a line that titles the conversation: `custom-title`, `ai-title` or `summary`,
    /// each with its words in a field of its own.
    fn take_title(&mut self, line: &str) -> bool {
        let kinds = [
            ("\"custom-title\"", "customTitle"),
            ("\"ai-title\"", "aiTitle"),
            ("\"summary\"", "summary"),
        ];
        let Some(at) = kinds.iter().position(|(kind, _)| line.contains(kind)) else {
            return false;
        };
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            return false;
        };
        let kind = kinds[at].0.trim_matches('"');
        if entry["type"].as_str() != Some(kind) {
            return false;
        }
        let words = entry[kinds[at].1].as_str().map(str::trim).unwrap_or("");
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        if words.is_empty() {
            return true;
        }
        let slot = match at {
            0 => &mut self.custom_title,
            1 => &mut self.ai_title,
            _ => &mut self.summary,
        };
        *slot = Some(words);
        true
    }

    fn take(&mut self, line: &str) {
        // A title is short, and the only line that says one.
        if line.len() < TITLE_LINE && self.take_title(line) {
            return;
        }
        // Most lines say nothing about tokens, and aren't worth reading whole.
        let codex = *self
            .codex
            .get_or_insert_with(|| line.contains("\"payload\""));
        if self.first_prompt.is_none() {
            self.take_prompt(line, codex);
        }
        if codex {
            if !line.contains("token_count") && !line.contains("turn_context") {
                return;
            }
            let Ok(entry) = serde_json::from_str::<Value>(line) else {
                return;
            };
            let payload = &entry["payload"];
            if let Some(model) = payload["model"].as_str() {
                self.usage.model = model.to_string();
            }
            let info = &payload["info"];
            if let Some(context) = info["last_token_usage"]["input_tokens"].as_u64() {
                self.usage.context = context;
            }
            if let Some(input) = info["total_token_usage"]["input_tokens"].as_u64() {
                self.usage.input = input;
            }
            if let Some(output) = info["total_token_usage"]["output_tokens"].as_u64() {
                self.usage.output = output;
            }
            if let Some(window) = info["model_context_window"].as_u64() {
                self.usage.window = window;
            }
            return;
        }
        // Once compacted, the context the last reply had is gone, and how much the summary
        // takes is known only at the next reply.
        if line.contains("\"compact_boundary\"") {
            if serde_json::from_str::<Value>(line)
                .is_ok_and(|entry| entry["subtype"] == "compact_boundary")
            {
                self.usage.context = 0;
            }
            return;
        }
        if !line.contains("\"usage\"") || line.contains("\"isSidechain\":true") {
            return;
        }
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            return;
        };
        let message = &entry["message"];
        let id = message["id"].as_str().unwrap_or("");
        if entry["type"].as_str() != Some("assistant") || id == self.counted {
            return;
        }
        self.counted = id.to_string();
        let model = message["model"].as_str().unwrap_or("");
        if !model.is_empty() && !model.starts_with('<') {
            self.usage.model = model.to_string();
        }
        let usage = &message["usage"];
        let field = |key: &str| usage[key].as_u64().unwrap_or(0);
        let context = field("input_tokens")
            + field("cache_creation_input_tokens")
            + field("cache_read_input_tokens");
        if context > 0 {
            self.usage.context = context;
            self.usage.input += context;
            self.usage.output += field("output_tokens");
        }
    }
}

/// What's known of the transcripts open as pages: each page's source, and how long it was
/// when the page was last written.
pub type Sources = HashMap<PathBuf, (PathBuf, u64)>;

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A short Claude Code session: a prompt, a read, an edit, a failing command and a
    /// reply, with what each reply cost.
    pub const CLAUDE: &str = r#"{"type":"custom-title","customTitle":"Add a refund route","sessionId":"abc-123"}
{"type":"user","cwd":"/work/shop","message":{"role":"user","content":"<system-reminder>\nNot typed by anyone.\n</system-reminder>\nAdd a refund route, and a test."}}
{"type":"assistant","cwd":"/work/shop","message":{"id":"m1","model":"claude-opus-5-5","role":"assistant","content":[{"type":"text","text":"I'll look at how orders are routed first."}],"usage":{"input_tokens":2,"cache_creation_input_tokens":1000,"cache_read_input_tokens":40000,"output_tokens":50}}}
{"type":"assistant","cwd":"/work/shop","message":{"id":"m1","model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"/work/shop/src/routes.rs"}}],"usage":{"input_tokens":2,"cache_creation_input_tokens":1000,"cache_read_input_tokens":40000,"output_tokens":50}}}
{"type":"user","cwd":"/work/shop","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"use axum::Router;\n\npub fn routes() {}\n"}]}}
{"type":"assistant","cwd":"/work/shop","message":{"id":"m2","model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"t2","name":"Edit","input":{"file_path":"/work/shop/src/orders.rs","old_string":"a\nb","new_string":"a\nb\nc\nd"}}],"usage":{"input_tokens":2,"cache_creation_input_tokens":2000,"cache_read_input_tokens":60000,"output_tokens":80}}}
{"type":"user","cwd":"/work/shop","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t2","content":"The file was updated."}]}}
{"type":"assistant","cwd":"/work/shop","message":{"id":"m3","model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"t3","name":"Bash","input":{"command":"cargo test orders"}}],"usage":{"input_tokens":2,"cache_creation_input_tokens":3000,"cache_read_input_tokens":80000,"output_tokens":40}}}
{"type":"user","cwd":"/work/shop","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t3","is_error":true,"content":"running 15 tests\ntest orders::refund_full ... FAILED\nthread 'refund_full' panicked: left: Paid, right: Refunded"}]}}
{"type":"assistant","cwd":"/work/shop","message":{"id":"m4","model":"claude-opus-5-5","role":"assistant","content":[{"type":"text","text":"The refund never changed the state. Fixed, and the test passes."}],"usage":{"input_tokens":2,"cache_creation_input_tokens":4000,"cache_read_input_tokens":84000,"output_tokens":60}}}
{"type":"user","isSidechain":true,"message":{"role":"user","content":"a subagent's own prompt"}}
{"type":"user","cwd":"/work/shop","message":{"role":"user","content":"Also reject unpaid orders."}}
"#;

    /// A chat past the bytes a page reads keeps its last turn and drops the first, with the
    /// whole size kept so the page can say what's missing.
    #[test]
    fn a_big_chat_is_read_from_its_last_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.jsonl");
        let line = |n: usize| {
            format!(
                "{{\"type\":\"user\",\"cwd\":\"/work\",\"message\":{{\"role\":\"user\",\"content\":\"question {n}\"}}}}\n"
            )
        };
        let mut text = String::new();
        // Each line is about 90 bytes, so 40 of them over a cap of 400 bytes: the first
        // lines are dropped, and the one the tail starts in the middle of goes too.
        for n in 0..40 {
            text.push_str(&line(n));
        }
        std::fs::write(&path, &text).unwrap();
        let transcript = read_tail(&path, 400).unwrap();
        assert_eq!(transcript.whole, Some(text.len() as u64));
        assert!(!transcript.turns.is_empty());
        let first = &transcript.turns[0].prompt;
        assert_ne!(first, "question 0", "the start is dropped");
        assert!(
            transcript.turns.iter().any(|t| t.prompt == "question 39"),
            "the last turn is kept: {:#?}",
            transcript.turns
        );
        // Under the cap it's read whole, and nothing is missing.
        let whole = read_tail(&path, 10_000).unwrap();
        assert_eq!(whole.whole, None);
        assert_eq!(whole.turns.len(), 40);
        assert_eq!(whole.turns[0].prompt, "question 0");
    }

    /// The page says what it leaves out: the whole chat's size, and how much of it shows.
    #[test]
    fn a_pages_note_says_what_a_big_chat_leaves_out() {
        let mut transcript = parse(CLAUDE);
        assert!(!page(&transcript).0.contains("Earlier turns"));
        transcript.whole = Some(41_000_000);
        let (text, _) = page(&transcript);
        assert!(
            text.contains("> [!NOTE] Earlier turns aren't shown\n> This chat is 41 MB, and its page holds the last 16 MB."),
            "{text}"
        );
    }

    #[test]
    fn a_claude_transcript_reads_as_turns_of_steps() {
        let t = parse(CLAUDE);
        assert_eq!(t.title, "Add a refund route");
        assert_eq!(t.turns.len(), 2, "{:#?}", t.turns);
        let first = &t.turns[0];
        assert_eq!(first.prompt, "Add a refund route, and a test.");
        let tools: Vec<&Tool> = first
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Tool(tool) => Some(tool),
                _ => None,
            })
            .collect();
        assert_eq!(tools.len(), 3);
        assert_eq!(tools[0].summary, "src/routes.rs");
        assert_eq!(tools[0].note, "3 lines");
        assert_eq!(tools[1].note, "+4 −2");
        assert!(tools[2].failed);
        assert_eq!(first.context, Some((41_002, 88_002)));
        assert_eq!(t.usage.context, 88_002);
        // Opus 5.5 has a million from the start.
        assert_eq!(t.usage.window, 1_000_000);
        assert_eq!(t.usage.percent(), Some(8));
        assert_eq!(t.turns[1].prompt, "Also reject unpaid orders.");
    }

    /// A read stopped before it writes leaves no page; one let finish writes all the turns.
    #[test]
    fn a_stopped_read_of_every_turn_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("chat.jsonl");
        std::fs::write(&log, CLAUDE).unwrap();
        let stopped = std::sync::atomic::AtomicBool::new(true);
        assert_eq!(
            write_all(dir.path(), "chat-all", &log, &stopped),
            Err(STOPPED.to_string())
        );
        assert!(!dir.path().join(PAGES).join("chat-all.md").exists());
        let going = std::sync::atomic::AtomicBool::new(false);
        let page = write_all(dir.path(), "chat-all", &log, &going).unwrap();
        assert!(page.exists());
        let text = std::fs::read_to_string(&page).unwrap();
        assert!(text.contains("Add a refund route"), "every turn: {text}");
    }

    /// Reading every turn is done in bounded takes too, stopped between them before the whole
    /// file is read: what Esc does to Show All Turns' I/O.
    #[test]
    fn reading_every_turn_stops_mid_read() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("big.jsonl");
        let line = format!(
            "{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":\"{}\"}}}}\n",
            "words ".repeat(40)
        );
        let mut text = String::new();
        while (text.len() as u64) < 4_000_000 {
            text.push_str(&line);
        }
        std::fs::write(&log, &text).unwrap();
        let length = std::fs::metadata(&log).unwrap().len();
        let mut stopped_at = None;
        let answer = read_whole(&log, &mut |bytes| {
            if bytes >= 512 * 1024 {
                stopped_at = Some(bytes);
                false
            } else {
                true
            }
        })
        .unwrap();
        assert!(answer.is_none(), "it was stopped");
        let at = stopped_at.expect("it asked");
        assert!(at < length, "stopped at {at} of {length}");
        assert!(at >= 512 * 1024);
    }

    /// A search reads in bounded takes and is stopped between them, before the whole file is
    /// read: what Esc does to the I/O.
    #[test]
    fn a_search_of_every_turn_stops_mid_read() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("big.jsonl");
        let line = format!(
            "{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":\"{}\"}}}}\n",
            "words ".repeat(40)
        );
        let mut text = String::new();
        while (text.len() as u64) < 4_000_000 {
            text.push_str(&line);
        }
        std::fs::write(&log, &text).unwrap();
        let length = std::fs::metadata(&log).unwrap().len();
        let mut stopped_at = None;
        let answer = search_source(&log, "absent words", 50, &mut |bytes| {
            if bytes >= 512 * 1024 {
                stopped_at = Some(bytes);
                false
            } else {
                true
            }
        })
        .unwrap();
        assert_eq!(answer, None, "it was stopped");
        let at = stopped_at.expect("it asked");
        assert!(at < length, "stopped at {at} of {length}");
        assert!(at >= 512 * 1024);
    }

    /// A search keeps the earliest matches with a bounded snippet, and stops at its window's
    /// end with more still there.
    #[test]
    fn a_search_finds_early_lines_in_a_bounded_window() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("chat.jsonl");
        let text = "first line\nrefund path here\nlast line\nrefund path again\n";
        std::fs::write(&log, text).unwrap();
        let all = search_source(&log, "refund path", 10, &mut |_| true)
            .unwrap()
            .unwrap();
        assert_eq!(all.matches.len(), 2);
        assert!(!all.more);
        assert_eq!(all.matches[0].line, 2);
        assert_eq!(all.matches[1].line, 4);
        let at = all.matches[0].at as usize;
        assert_eq!(&text[at..at + "refund path".len()], "refund path");
        let snippet = all.matches[0].snippet();
        assert!(snippet.contains("refund path"), "{snippet}");
        assert!(
            snippet.chars().count() <= 2 * SNIPPET + "refund path".len() + 8,
            "a bounded window: {snippet}"
        );
        let one = search_source(&log, "refund path", 1, &mut |_| true)
            .unwrap()
            .unwrap();
        assert_eq!(one.matches.len(), 1);
        assert!(one.more, "more were there");
    }

    /// A tool's output can make one JSON line megabytes long. The search scans it as it
    /// streams (nothing is held whole), finds words in its middle, keeps a bounded snippet,
    /// and still stops where it's told to between reads.
    #[test]
    fn a_search_in_a_giant_line_is_bounded_and_finds_the_middle() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("giant.jsonl");
        let mut line = String::from(
            "{\"type\":\"user\",\"cwd\":\"/w\",\"message\":{\"role\":\"user\",\"content\":\"",
        );
        line.push_str(&"filler ".repeat(700_000));
        line.push_str("the legend is cut off");
        line.push_str(&" tail".repeat(700_000));
        line.push_str("\"}}\n");
        std::fs::write(&log, &line).unwrap();
        assert!(line.len() > 8_000_000, "a giant line: {}", line.len());
        let length = std::fs::metadata(&log).unwrap().len();

        let found = search_source(&log, "the legend is cut off", 50, &mut |_| true)
            .unwrap()
            .unwrap();
        assert_eq!(found.matches.len(), 1);
        assert_eq!(found.matches[0].line, 1);
        assert!(found.matches[0].snippet().contains("the legend is cut off"));
        assert!(
            found.matches[0].snippet().chars().count()
                <= 2 * SNIPPET + "the legend is cut off".len() + 8,
            "a bounded snippet: {}",
            found.matches[0].snippet().len()
        );

        // Stopped after the first half megabyte, before most of the line is read.
        let mut stopped_at = None;
        let answer = search_source(&log, "absent words", 50, &mut |bytes| {
            if bytes >= 512 * 1024 {
                stopped_at = Some(bytes);
                false
            } else {
                true
            }
        })
        .unwrap();
        assert!(answer.is_none(), "it was stopped");
        let at = stopped_at.expect("it asked");
        assert!(at < length, "stopped at {at} of {length}");
    }

    /// A match in a giant line opens on its actual words: the page names them even though no
    /// whole turn parses out of the stretch, and the page stays bounded.
    #[test]
    fn a_found_page_in_a_giant_line_opens_on_its_words() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("giant.jsonl");
        let mut line = String::from(
            "{\"type\":\"user\",\"cwd\":\"/w\",\"message\":{\"role\":\"user\",\"content\":\"",
        );
        line.push_str(&"filler ".repeat(700_000));
        line.push_str("the legend is cut off");
        line.push_str(&" tail".repeat(700_000));
        line.push_str("\"}}\n");
        std::fs::write(&log, &line).unwrap();
        let found = search_source(&log, "the legend is cut off", 5, &mut |_| true)
            .unwrap()
            .unwrap();
        let matched = found.matches[0].clone();
        let transcript = read_around(&log, matched.at, 40_000, &matched.snippet()).unwrap();
        assert!(transcript.window);
        assert_eq!(
            transcript.found.as_deref(),
            Some(matched.snippet().as_str())
        );
        let (text, _) = page(&transcript);
        assert!(text.contains("Found:"), "{text}");
        assert!(text.contains("the legend is cut off"), "{text}");
        assert!(text.len() < 500_000, "a bounded page: {}", text.len());
    }

    /// A bounded page around a found line holds the turns near it, and says it's a stretch of
    /// a longer chat, not the whole of it.
    #[test]
    fn a_found_page_holds_the_turns_around_its_match() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("chat.jsonl");
        let mut text = String::new();
        for n in 0..40 {
            text.push_str(&format!(
                "{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":\"turn {n} {}\"}}}}\n",
                "filler ".repeat(200)
            ));
            text.push_str(&format!(
                "{{\"type\":\"assistant\",\"message\":{{\"id\":\"m{n}\",\"role\":\"assistant\",\"content\":[{{\"type\":\"text\",\"text\":\"answer {n} {}\"}}]}}}}\n",
                "words ".repeat(200)
            ));
        }
        std::fs::write(&log, &text).unwrap();
        let found = search_source(&log, "turn 20 ", 5, &mut |_| true)
            .unwrap()
            .unwrap();
        let transcript = read_around(
            &log,
            found.matches[0].at,
            2_000,
            &found.matches[0].snippet(),
        )
        .unwrap();
        assert!(transcript.window);
        let (text, _) = page(&transcript);
        assert!(text.contains("A stretch of a longer chat"), "{text}");
        assert!(text.contains("turn 20 "), "{text}");
        assert!(
            !text.contains("turn 0 "),
            "far turns are outside it: {text}"
        );
    }

    #[test]
    fn the_page_names_each_step_and_keeps_output_in_code() {
        let (text, anchors) = page(&parse(CLAUDE));
        assert!(text.starts_with("# Add a refund route"), "{text}");
        assert!(
            text.contains("- Bash `cargo test orders` · ==failed=="),
            "{text}"
        );
        assert!(text.contains("```\nrunning 15 tests"), "{text}");
        assert!(
            text.contains("- Read `src/routes.rs` · 3 lines\n- Edit"),
            "steps in a row are rows: {text}"
        );
        // A read file's contents aren't repeated: the step says what was read.
        assert!(!text.contains("use axum::Router"), "{text}");
        let lines: Vec<&str> = text.lines().collect();
        let bash = lines.iter().position(|l| l.starts_with("- Bash")).unwrap() + 1;
        assert_eq!(
            step_at(&anchors, bash),
            Some("turn 1, step 3 (Bash cargo test orders)")
        );
        // Output under a step belongs to it.
        assert_eq!(
            step_at(&anchors, bash + 2),
            Some("turn 1, step 3 (Bash cargo test orders)")
        );
        let prompt = lines
            .iter()
            .position(|l| l.contains("Also reject"))
            .unwrap()
            + 1;
        assert_eq!(step_at(&anchors, prompt), Some("turn 2, your prompt"));
    }

    #[test]
    fn a_failures_telling_lines_are_kept_however_long_its_output() {
        let mut output: Vec<String> = (0..40).map(|n| format!("test case_{n} ... ok")).collect();
        output.insert(5, "error[E0308]: mismatched types".to_string());
        output.insert(6, "  --> src/orders.rs:12:5".to_string());
        let output = output.join("\n");
        let shown = shown_output(&output, true);
        assert!(shown.contains("error[E0308]"), "{shown}");
        assert!(
            shown.contains("--> src/orders.rs:12:5"),
            "the line after it: {shown}"
        );
        assert!(shown.contains("lines left out"), "{shown}");
        assert!(shown.ends_with("test case_39 ... ok"), "{shown}");
        assert!(shown.lines().count() < 20, "{shown}");
    }

    #[test]
    fn models_read_as_people_say_them() {
        assert_eq!(model_name("claude-opus-5-5"), "Opus 5.5");
        assert_eq!(model_name("claude-sonnet-4-5-20250929"), "Sonnet 4.5");
        assert_eq!(model_name("gpt-5-codex"), "gpt-5-codex");
    }

    #[test]
    fn backticks_in_output_cannot_close_its_block() {
        let output = "```\n# not a heading\n```";
        assert_eq!(fence(output), "````");
        assert_eq!(code("a`b"), "`` a`b ``");
    }

    #[test]
    fn the_meter_reads_only_what_was_added() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        let half = CLAUDE.lines().take(5).collect::<Vec<_>>().join("\n") + "\n";
        std::fs::write(&path, &half).unwrap();
        let mut meter = Meter::new(path.clone());
        meter.refresh();
        assert_eq!(meter.usage.context, 41_002);
        std::fs::write(&path, CLAUDE).unwrap();
        meter.refresh();
        assert_eq!(meter.usage.context, 88_002);
        assert_eq!(meter.usage.input, 41_002 + 62_002 + 83_002 + 88_002);
        assert_eq!(meter.usage, parse(CLAUDE).usage);
    }

    /// Claude Code keeps the conversation's title in its transcript, as lines of their own,
    /// written again as it changes: the latest one it wrote, and over it one the person gave.
    #[test]
    fn the_meter_reads_the_conversations_title() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        let summary = r#"{"type":"summary","summary":"Older  summary","leafUuid":"u0"}"#;
        // The session without the title its first line gives it.
        let untitled: String = CLAUDE
            .lines()
            .skip(1)
            .map(|line| format!("{line}\n"))
            .collect();
        assert!(!untitled.contains("custom-title"));
        std::fs::write(&path, format!("{summary}\n{untitled}")).unwrap();
        let mut meter = Meter::new(path.clone());
        meter.refresh();
        assert_eq!(meter.title(), Some("Older summary"), "spaces made single");
        assert_eq!(
            meter.usage,
            parse(CLAUDE).usage,
            "and the context still counted"
        );
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        use std::io::Write as _;
        writeln!(
            file,
            r#"{{"type":"ai-title","aiTitle":"Refund route","sessionId":"s"}}"#
        )
        .unwrap();
        writeln!(
            file,
            r#"{{"type":"ai-title","aiTitle":"Refund route and its tests","sessionId":"s"}}"#
        )
        .unwrap();
        meter.refresh();
        assert_eq!(
            meter.title(),
            Some("Refund route and its tests"),
            "the latest"
        );
        writeln!(
            file,
            r#"{{"type":"custom-title","customTitle":"refunds","sessionId":"s"}}"#
        )
        .unwrap();
        writeln!(
            file,
            r#"{{"type":"ai-title","aiTitle":"Something else","sessionId":"s"}}"#
        )
        .unwrap();
        meter.refresh();
        assert_eq!(meter.title(), Some("refunds"), "the person's own outranks");
        // Words that only mention a title's kind aren't one.
        let other = dir.path().join("o.jsonl");
        let user = r#"{"type":"user","kind":"ai-title","aiTitle":"not a title"}"#;
        std::fs::write(&other, format!("{user}\n")).unwrap();
        let mut meter = Meter::new(other);
        meter.refresh();
        assert_eq!(meter.title(), None);
    }

    #[test]
    fn a_compacted_session_goes_on_without_a_turn_for_its_summary() {
        let compacted = format!(
            "{CLAUDE}{}\n{}\n",
            r#"{"type":"system","subtype":"compact_boundary","compactMetadata":{"trigger":"auto","preTokens":88002}}"#,
            r#"{"type":"user","isCompactSummary":true,"message":{"role":"user","content":"This session is being continued from a previous conversation."}}"#,
        );
        let t = parse(&compacted);
        assert_eq!(
            t.turns.len(),
            parse(CLAUDE).turns.len(),
            "no turn for the summary"
        );
        assert!(
            t.turns
                .iter()
                .all(|turn| !turn.prompt.contains("being continued"))
        );
        // The meter, like the page, no longer says the old context is still there.
        assert_eq!(t.usage.percent(), None);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        std::fs::write(&path, &compacted).unwrap();
        let mut meter = Meter::new(path);
        meter.refresh();
        assert_eq!(meter.usage.percent(), None);
        assert_eq!(meter.usage, t.usage);
    }

    #[test]
    fn a_codex_rollout_reads_too() {
        let log = r#"{"timestamp":"t","type":"session_meta","payload":{"id":"c-1","cwd":"/work/shop"}}
{"timestamp":"t","type":"turn_context","payload":{"model":"gpt-5-codex"}}
{"timestamp":"t","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>cwd</environment_context>"}]}}
{"timestamp":"t","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Run the tests"}]}}
{"timestamp":"t","type":"response_item","payload":{"type":"function_call","name":"shell","arguments":"{\"command\":[\"bash\",\"-lc\",\"cargo test\"]}","call_id":"c1"}}
{"timestamp":"t","type":"response_item","payload":{"type":"function_call_output","call_id":"c1","output":"{\"output\":\"1 failed\",\"metadata\":{\"exit_code\":101}}"}}
{"timestamp":"t","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":9000,"output_tokens":300},"last_token_usage":{"input_tokens":7000},"model_context_window":272000}}}
{"timestamp":"t","type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"One test fails."}]}}
"#;
        let t = parse(log);
        assert_eq!(t.agent, "Codex");
        assert_eq!(t.turns.len(), 1);
        assert_eq!(t.turns[0].prompt, "Run the tests");
        let Item::Tool(shell) = &t.turns[0].items[0] else {
            panic!("{:?}", t.turns[0].items);
        };
        assert_eq!(shell.summary, "bash -lc cargo test");
        assert!(shell.failed);
        assert_eq!(t.usage.window, 272_000);
        assert_eq!(t.usage.percent(), Some(2));
    }

    /// The meter keeps the first thing the person asked, as a tab is named by it: not what
    /// Claude Code wrote for itself, a command such as /clear, a tool's result or a helper's
    /// prompt, and in Codex's log not its setup. Later prompts don't replace it.
    #[test]
    fn the_meter_reads_the_first_thing_asked() {
        let dir = tempfile::tempdir().unwrap();
        let first = |name: &str, text: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, text).unwrap();
            let mut meter = Meter::new(path);
            meter.refresh();
            meter.asked().map(str::to_string)
        };
        let before = [
            r#"{"type":"user","isMeta":true,"message":{"role":"user","content":"<local-command-caveat>Caveat: not typed.</local-command-caveat>"}}"#,
            r#"{"type":"user","message":{"role":"user","content":"<command-name>/clear</command-name>\n<command-message>clear</command-message>"}}"#,
            r#"{"type":"user","message":{"role":"user","content":"<local-command-stdout></local-command-stdout>"}}"#,
            r#"{"type":"user","isSidechain":true,"message":{"role":"user","content":"a helper's prompt"}}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t0","content":"output"}]}}"#,
        ];
        let claude = format!(
            "{}\n{}",
            before.join("\n"),
            &CLAUDE[CLAUDE.find('\n').unwrap() + 1..]
        );
        assert_eq!(
            first("c.jsonl", &claude).as_deref(),
            Some("Add a refund route, and a test."),
            "its first prompt, the reminder taken off"
        );
        let blocks = r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"Fix the  login\nredirect"},{"type":"image"}]}}"#;
        assert_eq!(
            first("b.jsonl", &format!("{blocks}\n")).as_deref(),
            Some("Fix the login"),
            "its first line, spaces made single"
        );
        let codex = r#"{"timestamp":"t","type":"session_meta","payload":{"id":"c-1","cwd":"/work/shop"}}
{"timestamp":"t","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>cwd</environment_context>"}]}}
{"timestamp":"t","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Run the tests"}]}}
{"timestamp":"t","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"And the docs"}]}}
"#;
        assert_eq!(first("x.jsonl", codex).as_deref(), Some("Run the tests"));
        assert_eq!(first("n.jsonl", &format!("{}\n", before[1])), None);
    }

    /// What Claude Code says of a process leads to the conversation it holds and that
    /// conversation's transcript: in its project's folder, or another where it was started.
    /// A file left by an ended process whose number is another's now says nothing, and a name
    /// made from the folder is no title. A transcript written later is found without the
    /// record changing; a record taken away is forgotten.
    #[test]
    fn claude_codes_word_on_its_process_leads_to_its_transcript() {
        assert_eq!(project_folder("/work/my shop.v2"), "-work-my-shop-v2");
        assert_eq!(
            project_folder("/w/é😀"),
            "-w----",
            "one for each of JavaScript's"
        );
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let sessions = home.join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        let record = |pid: u32, said: Value| {
            std::fs::write(sessions.join(format!("{pid}.json")), said.to_string()).unwrap();
        };
        let projects = home.join("projects");
        let transcript = |folder: &str, id: &str| {
            let folder = projects.join(folder);
            std::fs::create_dir_all(&folder).unwrap();
            let path = folder.join(format!("{id}.jsonl"));
            std::fs::write(&path, "{}\n").unwrap();
            path
        };
        let shop = transcript("-work-shop", "conv-1");
        record(
            41,
            serde_json::json!({"pid": 41, "sessionId": "conv-1", "cwd": "/work/shop",
                "name": "shop", "nameSource": "derived"}),
        );
        // Moved into a folder of its own since it started there.
        let moved = transcript("-work", "conv-2");
        record(
            42,
            serde_json::json!({"pid": 42, "sessionId": "conv-2", "cwd": "/work/shop/api",
                "name": "refunds", "nameSource": "user"}),
        );
        record(
            43,
            serde_json::json!({"pid": 99, "sessionId": "conv-3", "cwd": "/work/shop"}),
        );
        record(
            44,
            serde_json::json!({"pid": 44, "sessionId": "conv-4", "cwd": "/work/shop"}),
        );
        let mut seen = Sessions::default();
        seen.refresh(home, &[41, 42, 43, 44, 45]);
        let found = seen.get(41).expect("its record");
        assert_eq!(found.session, "conv-1");
        assert_eq!(found.transcript.as_deref(), Some(shop.as_path()));
        assert_eq!(found.name, None, "a folder's name isn't a title");
        let found = seen.get(42).expect("its record");
        assert_eq!(found.transcript.as_deref(), Some(moved.as_path()));
        assert_eq!(found.name.as_deref(), Some("refunds"));
        assert_eq!(seen.get(43), None, "another process's record");
        assert_eq!(seen.get(45), None, "none at all");
        assert_eq!(seen.get(44).unwrap().transcript, None, "not written yet");
        let later = transcript("-work-shop", "conv-4");
        seen.refresh(home, &[41, 42, 44]);
        assert_eq!(seen.get(44).unwrap().transcript, Some(later));
        std::fs::remove_file(sessions.join("41.json")).unwrap();
        seen.refresh(home, &[41, 42, 44]);
        assert_eq!(seen.get(41), None, "it ended");
        assert!(seen.get(42).is_some());
    }

    #[test]
    fn counts_read_as_people_say_them() {
        assert_eq!(tokens(940), "940");
        assert_eq!(tokens(41_002), "41k");
        assert_eq!(tokens(3_120_000), "3.1M");
        assert_eq!(tokens(1_000_000), "1M");
    }

    /// A Codex conversation begun after a stopped tab stopped is another tab's, however
    /// recently it was written; one begun before is the tab's to resume. The folder is
    /// matched as Codex wrote it or as the system names it.
    #[test]
    fn a_codex_conversation_begun_after_the_tab_stopped_is_not_its() {
        let home = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let day = home.path().join("sessions/2026/12/13");
        std::fs::create_dir_all(&day).unwrap();
        let cwd = dunce::canonicalize(project.path()).unwrap();
        let meta = json_meta("conv-1", &cwd);
        let rollout = day.join("rollout-2026-12-13T08-59-36-conv-1.jsonl");
        std::fs::write(&rollout, meta).unwrap();
        let now = std::time::SystemTime::now();
        let hour = std::time::Duration::from_secs(3600);
        let found = codex_conversations(home.path(), project.path(), Some(now - hour), Some(now));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "conv-1");
        let earlier = Some(now - hour / 2);
        let later = codex_conversations(home.path(), project.path(), Some(now - hour), earlier);
        // Where the system keeps when a file was made.
        if std::fs::metadata(&rollout)
            .and_then(|m| m.created())
            .is_ok()
        {
            assert!(later.is_empty(), "{later:?}");
        }
        let elsewhere = tempfile::tempdir().unwrap();
        assert!(codex_conversations(home.path(), elsewhere.path(), None, None).is_empty());
    }

    /// A Claude Code conversation in the project's own folder of transcripts, written while
    /// the tab ran, is the tab's to resume; a helper's transcript and another project's aren't.
    #[test]
    fn a_claude_conversation_is_found_in_its_projects_folder() {
        let home = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let cwd = dunce::canonicalize(project.path()).unwrap();
        let folder = home
            .path()
            .join("projects")
            .join(project_folder(&cwd.display().to_string()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("conv-1.jsonl"), "{}\n").unwrap();
        std::fs::write(folder.join("agent-a1.jsonl"), "{}\n").unwrap();
        let now = std::time::SystemTime::now();
        let hour = std::time::Duration::from_secs(3600);
        let found = claude_conversations(home.path(), project.path(), Some(now - hour), Some(now));
        let ids: Vec<&str> = found.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["conv-1"]);
        let later = claude_conversations(home.path(), project.path(), Some(now + hour), None);
        assert!(
            later.is_empty(),
            "written before the tab started: {later:?}"
        );
        let elsewhere = tempfile::tempdir().unwrap();
        assert!(claude_conversations(home.path(), elsewhere.path(), None, None).is_empty());
    }

    fn json_meta(id: &str, cwd: &Path) -> String {
        let payload = serde_json::json!({"id": id, "cwd": cwd, "thread_source": "user"});
        format!(
            "{}\n",
            serde_json::json!({"type": "session_meta", "payload": payload})
        )
    }
}
