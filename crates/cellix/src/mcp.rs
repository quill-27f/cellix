//! Workspace-scoped stdio. The launcher grants access to specific resources or
//! reviewable work requests; an MCP client cannot change its own grant.
#[cfg(unix)]
mod documents;
#[cfg(unix)]
mod reviews;
#[cfg(unix)]
mod worker;
use std::io::{self, BufRead, Read, Write};
use std::path::Path;
use std::process::ExitCode;

use serde_json::{Value, json};

const WORKSPACE: &str = "cellix://workspace/identity";
const PREVIEW: &str = "cellix://workspace/harness-preview";
#[cfg(unix)]
const ACTIVE: &str = "cellix://workspace/harness";
#[cfg(unix)]
const PROGRESS: &str = "cellix://workspace/progress";
const FRAME_LIMIT: usize = 64 * 1024;
use cellix::integrations::mcp_config::{self, Action};

const USAGE: &str = "cellix mcp serve --workspace DIR [--share-preview] [--share-harness] [--share-progress] [--share-document NAME=path.md] [--allow-work-requests PARTICIPANT] [--allow-reviews PARTICIPANT] [--worker-grant-file PATH]\ncellix mcp config NAME --workspace DIR [--share-preview] [--share-harness] [--share-progress] [--share-document NAME=path.md] [--allow-work-requests PARTICIPANT] [--allow-reviews PARTICIPANT] [--worker-grant-file PATH]\ncellix mcp install|disconnect|check NAME --client-config FILE --workspace DIR [--share-preview] [--share-harness] [--share-progress] [--share-document NAME=path.md] [--allow-work-requests PARTICIPANT] [--allow-reviews PARTICIPANT] [--worker-grant-file PATH]";

#[cfg(unix)]
fn workspace_id(path: &Path) -> io::Result<String> {
    use std::os::unix::fs::MetadataExt;
    let metadata = std::fs::metadata(path)?;
    Ok(format!("{:x}.{:x}", metadata.dev(), metadata.ino()))
}

struct Resources {
    identity: String,
    #[cfg(unix)]
    documents: std::collections::BTreeMap<String, String>,
    share_preview: bool,
    #[cfg(unix)]
    share_harness: bool,
    #[cfg(unix)]
    share_progress: bool,
    #[cfg(unix)]
    reviewer: Option<String>,
    #[cfg(unix)]
    worker: Option<cellix::harness_revisions::external::Credential>,
    #[cfg(unix)]
    participant: Option<cellix_review::todos::external::Participant>,
}

struct ReadGrants {
    preview: bool,
    harness: bool,
    progress: bool,
    documents: std::collections::BTreeMap<String, String>,
}

impl Resources {
    fn open(
        root: &Path,
        participant: Option<&str>,
        reviewer: Option<&str>,
        grant_file: Option<&str>,
        expected: Option<&str>,
        read: ReadGrants,
    ) -> io::Result<Self> {
        let ReadGrants {
            preview: share,
            harness: share_harness,
            progress: share_progress,
            documents,
        } = read;
        #[cfg(not(unix))]
        if !documents.is_empty() {
            return Err(io::Error::other(
                "Document grants require Unix workspace identity.",
            ));
        }
        // A stdio server has its own process. Relative opens stay anchored to this
        // directory even if it is renamed while a client connects.
        std::env::set_current_dir(root)?;
        #[cfg(unix)]
        if let Some(expected) = expected
            && workspace_id(Path::new("."))? != expected
        {
            return Err(io::Error::other(
                "The configured directory is a different workspace. Review its grant again.",
            ));
        }
        #[cfg(not(unix))]
        if expected.is_some() {
            return Err(io::Error::other("Unsupported workspace identity"));
        }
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
        if let Some(name) = reviewer {
            if participant.is_some_and(|p| p != name) {
                return Err(io::Error::other(
                    "Choose one participant identity for this connection.",
                ));
            }
            identity["access"] = json!(if participant.is_some() {
                "work-requests-and-reviews"
            } else {
                "assigned-reviews"
            });
            identity["participant"] = json!(name);
        }
        #[cfg(unix)]
        let worker = grant_file
            .map(|file| cellix::harness_revisions::external::load(Path::new("."), Path::new(file)))
            .transpose()?;
        #[cfg(unix)]
        if let Some(credential) = &worker {
            let name = credential.participant(Path::new("."))?;
            if [participant, reviewer]
                .into_iter()
                .flatten()
                .any(|existing| existing != name)
            {
                return Err(io::Error::other(
                    "Choose one participant identity for all grants on this connection.",
                ));
            }
            identity["participant"] = json!(name);
            identity["assigned_work"] = json!(true);
            identity["access"] = json!("scoped-participant");
        }
        #[cfg(not(unix))]
        if participant.is_some()
            || reviewer.is_some()
            || grant_file.is_some()
            || share_harness
            || share_progress
        {
            return Err(io::Error::other(
                "Work request grants require a supported Unix workspace.",
            ));
        }
        Ok(Self {
            identity: identity.to_string(),
            #[cfg(unix)]
            documents,
            #[cfg(unix)]
            share_harness,
            #[cfg(unix)]
            share_progress,
            #[cfg(unix)]
            reviewer: reviewer.map(str::to_owned),
            #[cfg(unix)]
            worker,
            #[cfg(unix)]
            participant: participant
                .map(|name| cellix_review::todos::external::Participant::new(Path::new("."), name))
                .transpose()?,
            share_preview: share,
        })
    }

    fn capabilities(&self) -> Value {
        #[cfg(unix)]
        if self.participant.is_some() || self.reviewer.is_some() || self.worker.is_some() {
            return json!({"resources":{},"tools":{}});
        }
        json!({"resources":{}})
    }

    fn read_preview() -> io::Result<String> {
        // The shared proposal is read only from inside the workspace: a `.cellix` that's a
        // link elsewhere shares nothing, as a link in the file's own place doesn't.
        let here = Path::new(".");
        if !cellix::harness::dir_is_own(here) {
            return Err(io::Error::other(".cellix isn't a folder of this workspace"));
        }
        let config = cellix::harness::read_shared_file(&cellix::harness::path(here))?;
        Ok(serde_json::to_string(&config)?)
    }

    fn list(&self) -> Value {
        let entry =
            |uri: &str, name: &str| json!({"uri":uri,"name":name,"mimeType":"application/json"});
        let mut rows = vec![entry(WORKSPACE, "Workspace identity")];
        if self.share_preview {
            rows.push(entry(PREVIEW, "Current harness proposal"));
        }
        #[cfg(unix)]
        if self.share_harness {
            rows.push(entry(ACTIVE, "Approved project harness"));
        }
        #[cfg(unix)]
        if self.share_progress {
            rows.push(entry(PROGRESS, "Recorded acceptance and review findings"));
        }
        #[cfg(unix)]
        for (alias, path) in &self.documents {
            rows.push(entry(&format!("{}{alias}", documents::PREFIX), path));
        }
        json!({"resources":rows})
    }
}

/// Project facts for the approved head. Only paths and digests recorded at acceptance
/// are shared. Reading this resource never opens evidence files or invokes an agent.
#[cfg(unix)]
fn read_progress() -> io::Result<String> {
    use cellix::harness_revisions::{History, evaluation};
    let history = History::read(Path::new("."))?;
    let head = history
        .head()
        .ok_or_else(|| io::Error::other("no approved harness"))?;
    let report = evaluation::evaluate(&history, head)?;
    let outcomes: Vec<_> = report
        .outcomes
        .iter()
        .take(8)
        .map(|row| {
            let decision = history.outcomes[row.task]
                .last()
                .expect("evaluated receipt");
            let files = &decision.evidence.artifacts;
            let artifacts: std::collections::BTreeMap<_, _> = files.iter().take(4).collect();
            json!({
                "task": row.task,
                "accepted_at": decision.accepted_at,
                "artifacts": artifacts,
                "total_artifacts": files.len(),
            })
        })
        .collect();
    let recommendations: Vec<_> = report
        .recommendations
        .iter()
        .map(|r| {
            json!({
                "action": r.action,
                "gate": r.gate,
                "affected_tasks": r.affected_tasks,
                "review_keys": r.reviews.iter().take(8).collect::<Vec<_>>(),
                "total_reviews":r.reviews.len(),
            })
        })
        .collect();
    Ok(serde_json::to_string(&json!({
        "revision":head,"scope":report.evidence_scope,"pinned_tasks":report.pinned_tasks,"reviews":report.reviews,
        "tasks_with_recorded_acceptance":report.workloads_with_recorded_acceptance,"recent_decisions":outcomes,
        "recommendations":recommendations
    }))?)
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
        "tools/list"
            if resources.participant.is_some()
                || resources.reviewer.is_some()
                || resources.worker.is_some() =>
        {
            let mut tools = if resources.participant.is_some() {
                work_tools()
            } else {
                json!({"tools":[]})
            };
            if resources.reviewer.is_some() {
                tools["tools"]
                    .as_array_mut()
                    .expect("tool list")
                    .push(reviews::tool());
            }
            if resources.worker.is_some() {
                tools["tools"]
                    .as_array_mut()
                    .expect("tool list")
                    .push(worker::tool());
            }
            tools
        }
        #[cfg(unix)]
        "tools/call"
            if resources.participant.is_some()
                || resources.reviewer.is_some()
                || resources.worker.is_some() =>
        {
            let result = match (
                params["name"].as_str(),
                resources.participant.as_ref(),
                resources.reviewer.as_deref(),
                resources.worker.as_ref(),
            ) {
                (Some("request_work" | "work_status"), Some(client), _, _) => {
                    work_call(client, params)
                }
                (Some("review_assignment"), _, Some(actor), _) => {
                    reviews::call(actor, &params["arguments"]).map_err(|e| e.to_string())
                }
                (Some("assigned_work"), _, _, Some(credential)) => {
                    worker::call(credential, &params["arguments"]).map_err(|e| e.to_string())
                }
                _ => return Some(error(id, -32602, "Unknown or unauthorized tool")),
            };
            match result {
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
                #[cfg(unix)]
                PROGRESS if resources.share_progress => read_progress().ok(),
                WORKSPACE => Some(resources.identity.clone()),
                PREVIEW if resources.share_preview => Resources::read_preview().ok(),
                #[cfg(unix)]
                ACTIVE if resources.share_harness => cellix::harness_revisions::History::read(Path::new(".")).ok().and_then(|history| {
                    let head=history.revisions.last()?;
                    serde_json::to_string(&json!({"revision":head.id,"contract":head.proposal.contract,"strategy":head.proposal.strategy})).ok()
                }),
                #[cfg(unix)]
                _ if uri.starts_with(documents::PREFIX) => documents::read(&resources.documents,uri),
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

// Homebrew keeps bin/cellix across upgrades while the versioned Cellar path
// disappears. Trust the stable launcher only when it resolves to this executable.
fn client_program(running: std::path::PathBuf) -> std::path::PathBuf {
    let stable = || {
        let version = running.parent()?.parent()?;
        let formula = version.parent()?;
        let cellar = formula.parent()?;
        if formula.file_name()? != "cellix" || cellar.file_name()? != "Cellar" {
            return None;
        }
        let link = cellar.parent()?.join("bin").join(running.file_name()?);
        (link.is_symlink()
            && dunce::canonicalize(&link).ok()? == dunce::canonicalize(&running).ok()?)
        .then_some(link)
    };
    stable().unwrap_or(running)
}

/// A configuration fragment is printable even when the Desktop application is closed.
/// The user chooses the entry name, so several projects can coexist in one client.
fn client_config(name: &str, root: &str, options: &[&str], disconnect: bool) -> io::Result<Value> {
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
    let root = match dunce::canonicalize(root) {
        Ok(path) if path.is_dir() => path,
        Ok(_) => return Err(io::Error::other("select a workspace directory")),
        Err(e)
            if disconnect
                && e.kind() == io::ErrorKind::NotFound
                && Path::new(root).is_absolute()
                && !Path::new(root)
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir)) =>
        {
            Path::new(root).to_owned()
        }
        Err(e) => return Err(e),
    };
    let mut args = vec![
        "mcp",
        "serve",
        "--workspace",
        root.to_str()
            .ok_or_else(|| io::Error::other("workspace path must be UTF-8"))?,
    ];
    args.extend_from_slice(options);
    #[cfg(unix)]
    let pin;
    #[cfg(unix)]
    if !disconnect {
        pin = workspace_id(&root)?;
        args.extend(["--workspace-id", pin.as_str()]);
    }
    let program = client_program(cellix::hold::own_program()?);
    let program = program
        .to_str()
        .ok_or_else(|| io::Error::other("executable path must be UTF-8"))?;
    Ok(json!({"mcpServers":{(name):{"command":program,"args":args}}}))
}

/// Exercise the installed entry through the real stdio server. Launch only the
/// current Cellix executable with the locally selected workspace and flags.
fn check_connection(root: &str, server: &Value) -> io::Result<String> {
    use std::process::{Command, Stdio};
    let mut child = Command::new(std::env::current_exe()?)
        .args(
            server["args"]
                .as_array()
                .ok_or_else(|| io::Error::other("Missing server arguments."))?
                .iter()
                .map(|arg| {
                    arg.as_str()
                        .ok_or_else(|| io::Error::other("Invalid server arguments."))
                })
                .collect::<io::Result<Vec<_>>>()?,
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let send = |mut stdin: std::process::ChildStdin| -> io::Result<()> {
        for request in [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"cellix-check","version":env!("CARGO_PKG_VERSION")}}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":2,"method":"resources/read","params":{"uri":WORKSPACE}}),
        ] {
            writeln!(stdin, "{request}")?;
        }
        Ok(())
    };
    let written = send(child.stdin.take().unwrap());
    let output = child.wait_with_output()?;
    written?;
    let replies = serde_json::Deserializer::from_slice(&output.stdout)
        .into_iter::<Value>()
        .collect::<Result<Vec<_>, _>>()?;
    let [hello, identity] = replies.as_slice() else {
        return Err(io::Error::other(
            "The stdio server did not complete its handshake.",
        ));
    };
    let received = identity["result"]["contents"][0]["text"]
        .as_str()
        .and_then(|s| serde_json::from_str::<Value>(s).ok());
    let expected = dunce::canonicalize(root)?;
    if !output.status.success()
        || hello["result"]["serverInfo"]["name"] != "cellix"
        || received
            .as_ref()
            .and_then(|i| i["workspace"].as_str())
            .map(Path::new)
            != Some(expected.as_path())
    {
        return Err(io::Error::other(
            "The stdio server did not return this workspace's identity.",
        ));
    }
    Ok(format!(
        "Cellix completed the stdio handshake for {}.",
        expected.display()
    ))
}

pub(super) fn command(args: &[&str]) -> ExitCode {
    if matches!(args, [] | ["--help" | "-h" | "help"]) {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let (root, options, config, edit) = match args {
        ["config", name, "--workspace", root, options @ ..] => (*root, options, Some(*name), None),
        [
            verb @ ("install" | "disconnect" | "check"),
            name,
            "--client-config",
            path,
            "--workspace",
            root,
            options @ ..,
        ] => {
            let action = match *verb {
                "install" => Action::Install,
                "disconnect" => Action::Disconnect,
                _ => Action::Check,
            };
            (*root, options, Some(*name), Some((action, *path)))
        }
        ["serve", "--workspace", root, options @ ..] => (*root, options, None, None),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let mut share = false;
    #[cfg(unix)]
    let mut share_harness = false;
    #[cfg(not(unix))]
    let share_harness = false;
    #[cfg(unix)]
    let mut reviewer = None;
    #[cfg(not(unix))]
    let reviewer = None;
    #[cfg(unix)]
    let mut participant = None;
    #[cfg(not(unix))]
    let participant = None;
    #[cfg(unix)]
    let mut expected = None;
    #[cfg(not(unix))]
    let expected = None;
    #[cfg(unix)]
    let mut share_progress = false;
    #[cfg(not(unix))]
    let share_progress = false;
    #[cfg(unix)]
    let mut documents = std::collections::BTreeMap::new();
    #[cfg(not(unix))]
    let documents = std::collections::BTreeMap::new();
    #[cfg(unix)]
    let mut grant_file = None;
    #[cfg(not(unix))]
    let grant_file = None;
    let mut flags = options.iter().copied();
    while let Some(flag) = flags.next() {
        match flag {
            "--share-preview" if !share => share = true,
            #[cfg(unix)]
            "--share-progress" if !share_progress => share_progress = true,
            #[cfg(unix)]
            "--share-document" => {
                if let Err(e) = documents::grant(&mut documents, flags.next()) {
                    eprintln!("cellix mcp: {e}");
                    return ExitCode::FAILURE;
                }
            }
            #[cfg(unix)]
            "--share-harness" if !share_harness => share_harness = true,
            #[cfg(unix)]
            "--worker-grant-file" if grant_file.is_none() => {
                grant_file = flags.next().filter(|file| Path::new(file).is_absolute());
                if grant_file.is_none() {
                    eprintln!(
                        "Select the absolute private credential file created by harness external authorize."
                    );
                    return ExitCode::FAILURE;
                }
            }
            #[cfg(unix)]
            "--allow-reviews" if reviewer.is_none() => {
                reviewer = flags
                    .next()
                    .filter(|name| cellix::harness_revisions::reviews::name(name));
                if reviewer.is_none() {
                    eprintln!("Select a valid reviewer identity.");
                    return ExitCode::FAILURE;
                }
            }
            #[cfg(unix)]
            "--workspace-id" if expected.is_none() && config.is_none() => {
                let Some(id) = flags.next().filter(|id| mcp_config::valid_workspace_id(id)) else {
                    eprintln!("Invalid workspace identity.");
                    return ExitCode::FAILURE;
                };
                expected = Some(id);
            }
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
    if participant
        .zip(reviewer)
        .is_some_and(|(work, reviews)| work != reviews)
    {
        eprintln!("Select the same participant for all grants on this connection.");
        return ExitCode::FAILURE;
    }
    #[cfg(unix)]
    if config.is_some()
        && !matches!(edit, Some((Action::Disconnect, _)))
        && let Some(file) = grant_file
    {
        let checked = cellix::harness_revisions::external::load(Path::new(root), Path::new(file))
            .and_then(|credential| credential.participant(Path::new(root)));
        match checked {
            Ok(name)
                if [participant, reviewer]
                    .into_iter()
                    .flatten()
                    .all(|actor| actor == name) => {}
            _ => {
                eprintln!("Worker grant unavailable or configured for another participant.");
                return ExitCode::FAILURE;
            }
        }
    }
    if let Some(name) = config {
        return match client_config(
            name,
            root,
            options,
            matches!(edit, Some((Action::Disconnect, _))),
        )
        .and_then(|config| match edit {
            Some((action, path)) => {
                let message =
                    mcp_config::manage(Path::new(path), name, &config["mcpServers"][name], action)?;
                if action == Action::Check {
                    check_connection(root, &config["mcpServers"][name])
                } else {
                    Ok(message.into())
                }
            }
            None => Ok(format!("{config:#}")),
        }) {
            Ok(message) => {
                println!("{message}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("cellix mcp: {e}");
                ExitCode::FAILURE
            }
        };
    }
    match Resources::open(
        Path::new(root),
        participant,
        reviewer,
        grant_file,
        expected,
        ReadGrants {
            preview: share,
            harness: share_harness,
            progress: share_progress,
            documents,
        },
    )
    .and_then(|resources| serve(resources, io::stdin().lock(), io::stdout().lock()))
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("cellix mcp: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    #[test]
    fn client_keeps_a_verified_homebrew_launcher_across_versions() {
        let homebrew = tempfile::tempdir().unwrap();
        let executable = homebrew.path().join("Cellar/cellix/0.1.0/bin/cellix");
        std::fs::create_dir_all(executable.parent().unwrap()).unwrap();
        std::fs::write(&executable, "example").unwrap();
        let link = homebrew.path().join("bin/cellix");
        std::fs::create_dir(link.parent().unwrap()).unwrap();
        assert_eq!(super::client_program(executable.clone()), executable);
        std::os::unix::fs::symlink(&executable, &link).unwrap();
        assert_eq!(super::client_program(executable), link);
    }
}
