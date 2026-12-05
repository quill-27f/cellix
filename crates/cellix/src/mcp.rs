//! Read-only MCP resources. The launcher selects the workspace and what to share.
//! No request can select a file path or dispatch a broker operation.
#[cfg(unix)]
mod reviews;
use std::io::{self, BufRead, Read, Write};
use std::path::Path;
use std::process::ExitCode;

use serde_json::{Value, json};

const WORKSPACE: &str = "cellix://workspace/identity";
const PREVIEW: &str = "cellix://workspace/harness-preview";
const FRAME_LIMIT: usize = 64 * 1024;
const USAGE: &str = "cellix mcp serve --workspace DIR [--share-preview] [--allow-reviews NAME]\ncellix mcp config NAME --workspace DIR [--share-preview] [--allow-reviews NAME]";

struct Resources {
    identity: String,
    share_preview: bool,
    reviewer: Option<String>,
}

impl Resources {
    fn open(root: &Path, share: bool, reviewer: Option<&str>) -> io::Result<Self> {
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
        Ok(Self {
            identity: match reviewer {
                Some(name) => json!({"workspace":root,"access":"assigned-reviews","reviewer":name}),
                None => json!({"workspace":root,"access":"read-only"}),
            }
            .to_string(),
            share_preview: share,
            reviewer: reviewer.map(str::to_string),
        })
    }

    fn read_preview() -> io::Result<String> {
        let config = cellix::harness::read_file(Path::new(cellix::harness::FILE_NAME))?;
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
            json!({"protocolVersion":"2025-11-25","capabilities":if resources.reviewer.is_some(){json!({"resources":{},"tools":{}})}else{json!({"resources":{}})},
                "serverInfo":{"name":"cellix","version":env!("CARGO_PKG_VERSION")}})
        }
        "ping" => json!({}),
        _ if *phase != Phase::Ready => return Some(error(id, -32002, "Initialization required")),
        #[cfg(unix)]
        "tools/list" if resources.reviewer.is_some() => json!({"tools":[reviews::tool()]}),
        #[cfg(unix)]
        "tools/call" if resources.reviewer.is_some() => {
            if params["name"] != "review_assignment" {
                return Some(error(id, -32602, "Unknown review tool"));
            }
            match reviews::call(resources.reviewer.as_deref()?, &params["arguments"]) {
                Ok(value) => {
                    json!({"content":[{"type":"text","text":value.to_string()}],"structuredContent":value})
                }
                Err(e) => json!({"isError":true,"content":[{"type":"text","text":e.to_string()}]}),
            }
        }
        "resources/list" => resources.list(),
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
fn client_config(name: &str, root: &str, flags: &[&str]) -> io::Result<Value> {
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
    args.extend_from_slice(flags);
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
    let (root, flags, config) = match args {
        ["config", name, "--workspace", root, flags @ ..] => (*root, flags, Some(*name)),
        ["serve", "--workspace", root, flags @ ..] => (*root, flags, None),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let mut share = false;
    let mut reviewer = None;
    let mut options = flags.iter().copied();
    while let Some(flag) = options.next() {
        match flag {
            "--share-preview" if !share => share = true,
            #[cfg(unix)]
            "--allow-reviews" if reviewer.is_none() => {
                let Some(name) = options
                    .next()
                    .filter(|n| cellix::harness_revisions::reviews::name(n))
                else {
                    eprintln!("Select a named reviewer.");
                    return ExitCode::FAILURE;
                };
                reviewer = Some(name);
            }
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::FAILURE;
            }
        }
    }
    if let Some(name) = config {
        return match client_config(name, root, flags) {
            Ok(value) => {
                println!("{value:#}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("cellix mcp: {e}");
                ExitCode::FAILURE
            }
        };
    }
    match Resources::open(Path::new(root), share, reviewer)
        .and_then(|resources| serve(resources, io::stdin().lock(), io::stdout().lock()))
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("cellix mcp: {e}");
            ExitCode::FAILURE
        }
    }
}
