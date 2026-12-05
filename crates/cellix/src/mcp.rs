//! Workspace-scoped stdio. The launcher grants access to specific resources or
//! reviewable work requests; an MCP client cannot change its own grant.
use std::io::{self, BufRead, Read, Write};
use std::path::Path;
use std::process::ExitCode;

use serde_json::{Value, json};

const WORKSPACE: &str = "cellix://workspace/identity";
const PREVIEW: &str = "cellix://workspace/harness-preview";
const FRAME_LIMIT: usize = 64 * 1024;
const USAGE: &str = "cellix mcp serve --workspace DIR [--share-preview] [--allow-work-requests PARTICIPANT]\ncellix mcp config NAME --workspace DIR [--share-preview] [--allow-work-requests PARTICIPANT]";

struct Resources {
    identity: String,
    share_preview: bool,
    #[cfg(unix)]
    participant: Option<cellix_review::todos::external::Participant>,
}

impl Resources {
    fn open(root: &Path, share: bool, participant: Option<&str>) -> io::Result<Self> {
        // A stdio server has its own process. Relative opens stay anchored to this
        // directory even if it is renamed while a client connects.
        std::env::set_current_dir(root)?;
        let root = std::env::current_dir()?;
        let root = root
            .to_str()
            .ok_or_else(|| io::Error::other("workspace path must be UTF-8"))?;
        if share {
            Self::read_preview()?;
        }
        let mut identity = json!({"workspace": root, "access": "read-only"});
        if let Some(name) = participant {
            identity["access"] = json!("reviewable-work-requests");
            identity["participant"] = json!(name);
        }
        #[cfg(not(unix))]
        if participant.is_some() {
            return Err(io::Error::other(
                "Work request grants require a supported Unix workspace.",
            ));
        }
        Ok(Self {
            identity: identity.to_string(),
            #[cfg(unix)]
            participant: participant
                .map(|name| cellix_review::todos::external::Participant::new(Path::new("."), name))
                .transpose()?,
            share_preview: share,
        })
    }

    fn capabilities(&self) -> Value {
        #[cfg(unix)]
        if self.participant.is_some() {
            return json!({"resources":{},"tools":{}});
        }
        json!({"resources":{}})
    }

    fn read_preview() -> io::Result<String> {
        let config = cellix::harness::read_shared_file(Path::new(cellix::harness::FILE_NAME))?;
        Ok(serde_json::to_string(&config)?)
    }

    fn list(&self) -> Value {
        let entry = |uri, name| json!({"uri":uri,"name":name,"mimeType":"application/json"});
        let mut rows = vec![entry(WORKSPACE, "Workspace identity")];
        if self.share_preview {
            rows.push(entry(PREVIEW, "Current harness proposal"));
        }
        json!({"resources":rows})
    }
}

#[cfg(unix)]
fn work_tools() -> Value {
    let key = json!({"type":"string","pattern":"^[a-zA-Z0-9_-]{1,64}$"});
    json!({"tools":[
        {"name":"request_work","description":"Create or recover one reviewable Cellix To-do. Reuse its key on retry. This does not start an agent or approve spending.",
            "inputSchema":{"type":"object","properties":{"key":key,"outcome":{"type":"string","maxLength":240},"acceptance":{"type":"array","minItems":1,"maxItems":8,"items":{"type":"string","maxLength":240}}},"required":["key","outcome","acceptance"],"additionalProperties":false}},
        {"name":"work_status","description":"Read the current state of work requested by this participant.",
            "inputSchema":{"type":"object","properties":{"key":key},"required":["key"],"additionalProperties":false}}
    ]})
}

#[cfg(unix)]
fn work_call(
    client: &cellix_review::todos::external::Participant,
    params: &Value,
) -> Result<Value, String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Request {
        key: String,
        outcome: String,
        acceptance: Vec<String>,
    }
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Status {
        key: String,
    }
    let args = &params["arguments"];
    let receipt = match params["name"].as_str() {
        Some("request_work") => {
            let request: Request =
                serde_json::from_value(args.clone()).map_err(|_| "Invalid work request.")?;
            client.task(&request.key, Some((&request.outcome, &request.acceptance)))
        }
        Some("work_status") => {
            let status: Status =
                serde_json::from_value(args.clone()).map_err(|_| "Invalid status request.")?;
            client.task(&status.key, None)
        }
        _ => return Err("Unknown work tool.".into()),
    }
    .map_err(|e| e.to_string())?;
    serde_json::to_value(receipt).map_err(|e| e.to_string())
}

#[derive(PartialEq)]
enum Phase {
    New,
    Initializing,
    Ready,
}

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn answer(msg: &Value, phase: &mut Phase, resources: &Resources) -> Option<Value> {
    let id = &msg["id"];
    if msg["jsonrpc"] != "2.0"
        || !msg["method"].is_string()
        || msg.get("id").is_some() && !(id.is_string() || id.is_i64() || id.is_u64())
    {
        return Some(error(&Value::Null, -32600, "Invalid Request"));
    }
    let method = msg["method"].as_str()?;
    if msg.get("id").is_none() {
        if method == "notifications/initialized" && *phase == Phase::Initializing {
            *phase = Phase::Ready;
        }
        return None;
    }
    let params = &msg["params"];
    let result = match method {
        "initialize" if *phase == Phase::New => {
            if !params["protocolVersion"].is_string()
                || !params["capabilities"].is_object()
                || !params["clientInfo"]["name"].is_string()
                || !params["clientInfo"]["version"].is_string()
            {
                return Some(error(id, -32602, "Invalid initialization parameters"));
            }
            *phase = Phase::Initializing;
            let capabilities = resources.capabilities();
            json!({"protocolVersion":"2025-11-25","capabilities":capabilities,
                "serverInfo":{"name":"cellix","version":env!("CARGO_PKG_VERSION")}})
        }
        "ping" => json!({}),
        _ if *phase != Phase::Ready => return Some(error(id, -32002, "Initialization required")),
        "resources/list" => resources.list(),
        #[cfg(unix)]
        "tools/list" if resources.participant.is_some() => work_tools(),
        #[cfg(unix)]
        "tools/call" if resources.participant.is_some() => {
            if !matches!(
                params["name"].as_str(),
                Some("request_work" | "work_status")
            ) {
                return Some(error(id, -32602, "Unknown work tool"));
            }
            let client = resources.participant.as_ref()?;
            match work_call(client, params) {
                Ok(value) => {
                    json!({"content":[{"type":"text","text":value.to_string()}],"structuredContent":value})
                }
                Err(message) => json!({"isError":true,"content":[{"type":"text","text":message}]}),
            }
        }
        "resources/read" => {
            let Some(uri) = params["uri"].as_str() else {
                return Some(error(id, -32602, "Missing resource URI"));
            };
            let text = match uri {
                WORKSPACE => Some(resources.identity.clone()),
                PREVIEW if resources.share_preview => Resources::read_preview().ok(),
                _ => None,
            };
            let Some(text) = text else {
                return Some(error(id, -32002, "Resource unavailable"));
            };
            json!({"contents":[{"uri":uri,"mimeType":"application/json","text":text}]})
        }
        _ => return Some(error(id, -32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}

fn serve(resources: Resources, mut input: impl BufRead, mut out: impl Write) -> io::Result<()> {
    let mut phase = Phase::New;
    let mut line = Vec::new();
    loop {
        line.clear();
        let size = (&mut input)
            .take(FRAME_LIMIT as u64 + 1)
            .read_until(b'\n', &mut line)?;
        if size == 0 {
            return Ok(());
        }
        if size > FRAME_LIMIT {
            return Err(io::Error::other("MCP message too large"));
        }
        let reply = match serde_json::from_slice(&line) {
            Ok(msg) => answer(&msg, &mut phase, &resources),
            Err(_) => Some(error(&Value::Null, -32700, "Parse error")),
        };
        if let Some(reply) = reply {
            serde_json::to_writer(&mut out, &reply)?;
            out.write_all(b"\n")?;
            out.flush()?;
        }
    }
}

/// A configuration fragment is printable even when the Desktop application is closed.
/// The user chooses the entry name, so several projects can coexist in one client.
fn client_config(name: &str, root: &str, options: &[&str]) -> io::Result<Value> {
    if name.is_empty()
        || name.len() > 80
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(io::Error::other(
            "server name needs 1 to 80 letters, digits, hyphens or underscores",
        ));
    }
    let root = dunce::canonicalize(root)?;
    if !root.is_dir() {
        return Err(io::Error::other("select a workspace directory"));
    }
    let mut args = vec![
        "mcp",
        "serve",
        "--workspace",
        root.to_str()
            .ok_or_else(|| io::Error::other("workspace path must be UTF-8"))?,
    ];
    args.extend_from_slice(options);
    let program = cellix::hold::own_program()?;
    let program = program
        .to_str()
        .ok_or_else(|| io::Error::other("executable path must be UTF-8"))?;
    Ok(json!({"mcpServers":{(name):{"command":program,"args":args}}}))
}

pub(super) fn command(args: &[&str]) -> ExitCode {
    if matches!(args, [] | ["--help" | "-h" | "help"]) {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let (root, options, config) = match args {
        ["config", name, "--workspace", root, options @ ..] => (*root, options, Some(*name)),
        ["serve", "--workspace", root, options @ ..] => (*root, options, None),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let mut share = false;
    #[cfg(unix)]
    let mut participant = None;
    #[cfg(not(unix))]
    let participant = None;
    let mut flags = options.iter().copied();
    while let Some(flag) = flags.next() {
        match flag {
            "--share-preview" if !share => share = true,
            #[cfg(unix)]
            "--allow-work-requests" if participant.is_none() => {
                participant = flags
                    .next()
                    .filter(|name| cellix_review::todos::external::valid_name(name));
                if participant.is_none() {
                    eprintln!(
                        "Select a participant name of 1–64 letters, digits, hyphens or underscores."
                    );
                    return ExitCode::FAILURE;
                }
            }
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::FAILURE;
            }
        }
    }
    if let Some(name) = config {
        return match client_config(name, root, options) {
            Ok(config) => {
                println!("{config:#}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("cellix mcp: {e}");
                ExitCode::FAILURE
            }
        };
    }
    match Resources::open(Path::new(root), share, participant)
        .and_then(|resources| serve(resources, io::stdin().lock(), io::stdout().lock()))
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("cellix mcp: {e}");
            ExitCode::FAILURE
        }
    }
}
