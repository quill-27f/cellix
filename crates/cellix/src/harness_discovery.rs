//! Read-only observations from the installed native client interfaces. Raw provider
//! output (including account and organization identifiers) never leaves the probe.
use crate::ask::{self, Cli};
use cellix_review::harness::providers::check_id;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant, SystemTime};

const FRAME: usize = 512 * 1024;
const TOTAL: usize = 2 * 1024 * 1024;
const TIMEOUT: Duration = cellix_agent::NATIVE_PROBE_TIME;

type ProbeResult<T> = Result<T, &'static str>;

struct Process {
    child: Child,
    input: Option<mpsc::SyncSender<String>>,
    reaped: bool,
    frames: Receiver<ProbeResult<Vec<u8>>>,
    deadline: Instant,
}

impl Drop for Process {
    fn drop(&mut self) {
        self.input.take();
        if self.reaped {
            return;
        }
        // This process created the dedicated process group before exec. A helper
        // retaining an output descriptor must also be stopped when the probe ends.
        #[cfg(unix)]
        unsafe {
            libc::kill(-(self.child.id() as i32), libc::SIGKILL);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Process {
    fn start(
        program: &Path,
        args: &[&str],
        path: &OsString,
        cwd: &Path,
        lines: bool,
    ) -> ProbeResult<Self> {
        let mut cmd = Command::new(program);
        cmd.args(args)
            .current_dir(cwd)
            .env("PATH", path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        let mut child = cmd.spawn().map_err(|_| "launch_unavailable")?;
        let input = child.stdin.take().and_then(|mut pipe| {
            if !lines {
                return None;
            }
            let (send, messages) = mpsc::sync_channel::<String>(4);
            std::thread::spawn(move || {
                for message in messages {
                    if writeln!(pipe, "{message}")
                        .and_then(|_| pipe.flush())
                        .is_err()
                    {
                        break;
                    }
                }
            });
            Some(send)
        });
        let stdout = child.stdout.take().expect("piped provider output");
        let (send, frames) = mpsc::sync_channel(2);
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut total = 0;
            for _ in 0..128 {
                let mut bytes = Vec::new();
                let mut limited = (&mut reader).take(FRAME as u64 + 1);
                let read = if lines {
                    limited.read_until(b'\n', &mut bytes)
                } else {
                    limited.read_to_end(&mut bytes)
                };
                let Ok(count) = read else {
                    return;
                };
                if count == 0 {
                    return;
                }
                total += count;
                if count > FRAME || total > TOTAL {
                    let _ = send.send(Err("response_limit"));
                    return;
                }
                if send.send(Ok(bytes)).is_err() || !lines {
                    return;
                }
            }
            let _ = send.send(Err("response_limit"));
        });
        Ok(Self {
            child,
            input,
            reaped: false,
            frames,
            deadline: Instant::now() + TIMEOUT,
        })
    }

    fn receive(&self) -> ProbeResult<Vec<u8>> {
        self.frames
            .recv_timeout(self.deadline.saturating_duration_since(Instant::now()))
            .map_err(|e| match e {
                mpsc::RecvTimeoutError::Timeout => "timeout",
                mpsc::RecvTimeoutError::Disconnected => "native_output_unavailable",
            })?
    }

    fn write(&mut self, message: &Value) -> ProbeResult<()> {
        let input = self.input.as_ref().ok_or("native_input_unavailable")?;
        input
            .try_send(message.to_string())
            .map_err(|_| "native_input_unavailable")
    }

    fn request(&mut self, id: u64, method: &str, params: Value) -> ProbeResult<Value> {
        self.write(&json!({"id":id,"method":method,"params":params}))?;
        loop {
            let frame = self.receive()?;
            let mut reply: Value =
                serde_json::from_slice(&frame).map_err(|_| "invalid_native_response")?;
            if reply.get("method").is_some() && reply.get("id").is_none() {
                continue;
            }
            if reply.get("method").is_some() || reply.get("id").and_then(Value::as_u64) != Some(id)
            {
                return Err("unsupported_native_exchange");
            }
            if !reply["error"].is_null() {
                return Err("method_unavailable");
            }
            return reply
                .get_mut("result")
                .map(Value::take)
                .ok_or("method_unavailable");
        }
    }

    fn exit_code(&mut self) -> ProbeResult<i32> {
        loop {
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            {
                // Peek before reaping. While the leader is a zombie its PID is
                // reserved, so signalling its group cannot hit a recycled PGID.
                // SAFETY: waitid writes a valid siginfo to the provided storage.
                let mut info = unsafe { std::mem::zeroed::<libc::siginfo_t>() };
                let result = unsafe {
                    libc::waitid(
                        libc::P_PID,
                        self.child.id() as _,
                        &mut info,
                        libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                    )
                };
                if result < 0 {
                    let err = io::Error::last_os_error();
                    if err.kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    self.reaped = err.raw_os_error() == Some(libc::ECHILD);
                    return Err("native_exit_unavailable");
                }
                if info.si_signo != 0 {
                    // SAFETY: this child owns the private group and is still unreaped.
                    unsafe {
                        libc::kill(-(self.child.id() as i32), libc::SIGKILL);
                    }
                    let exit = self.child.wait().map_err(|_| "native_exit_unavailable")?;
                    self.reaped = true;
                    return exit.code().ok_or("native_exit_unavailable");
                }
            }
            #[cfg(not(any(target_os = "linux", target_os = "macos")))]
            if let Some(exit) = self
                .child
                .try_wait()
                .map_err(|_| "native_exit_unavailable")?
            {
                self.reaped = true;
                return exit.code().ok_or("native_exit_unavailable");
            }
            if Instant::now() >= self.deadline {
                return Err("timeout");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn field(source: &str, status: &str, value: Value) -> Value {
    json!({"source":source,"status":status,"value":value})
}

fn whitelisted(value: &Value, allowed: &[&str]) -> Option<String> {
    let v = value.as_str()?;
    allowed.contains(&v).then(|| v.to_owned())
}

fn identifier(value: &Value) -> Option<&str> {
    value.as_str().filter(|v| check_id(v).is_ok())
}

fn codex_account(response: &Value) -> ProbeResult<Value> {
    let account = response.get("account").ok_or("invalid_native_response")?;
    let mode = if account.is_null() {
        "none_reported".into()
    } else {
        whitelisted(
            &account["type"],
            &[
                "chatgpt",
                "apiKey",
                "amazonBedrock",
                "agentIdentity",
                "personalAccessToken",
            ],
        )
        .ok_or("unsupported_account_mode")?
    };
    Ok(json!({"mode":mode, "requires_openai_auth":response["requiresOpenaiAuth"].as_bool()}))
}

fn models(process: &mut Process) -> Value {
    let source = CODEX_MODELS;
    let mut output = Vec::new();
    let mut seen = BTreeSet::new();
    let mut cursors = BTreeSet::new();
    let mut cursor: Option<String> = None;
    for page in 0..8 {
        let result = process.request(
            10 + page,
            "model/list",
            json!({"limit":50,"includeHidden":false,"cursor":cursor}),
        );
        let rows = match &result {
            Ok(v) => v["data"].as_array(),
            Err(_) => None,
        };
        let Some(rows) = rows else {
            return field(
                source,
                if output.is_empty() {
                    result.err().unwrap_or("invalid_native_response")
                } else {
                    "partial"
                },
                json!(output),
            );
        };
        for row in rows {
            let Some(id) = identifier(&row["id"]) else {
                return field(source, "partial", json!(output));
            };
            if row["hidden"].as_bool() == Some(true) || !seen.insert(id.to_owned()) {
                continue;
            }
            if output.len() >= 400 {
                return field(source, "partial", json!(output));
            }
            let efforts: Option<Vec<_>> =
                row["supportedReasoningEfforts"].as_array().and_then(|es| {
                    es.iter()
                        .map(|e| identifier(&e["reasoningEffort"]))
                        .collect()
                });
            output.push(json!({"id":id,"model":identifier(&row["model"]),
                "reasoning_efforts":efforts,"default_reasoning_effort":identifier(&row["defaultReasoningEffort"])}));
        }
        let response = result.unwrap();
        match response.get("nextCursor") {
            Some(Value::Null) => return field(source, "declared", json!(output)),
            Some(Value::String(next))
                if !next.is_empty() && next.len() <= 512 && cursors.insert(next.to_owned()) =>
            {
                cursor = Some(next.to_owned())
            }
            _ => break,
        }
    }
    field(source, "partial", json!(output))
}

fn window(value: &Value) -> Option<Value> {
    let percent = value["usedPercent"]
        .as_f64()
        .filter(|v| (0.0..=100.0).contains(v))?;
    Some(
        json!({"used_percent":percent,"window_minutes":value["windowDurationMins"].as_u64(),"resets_at_unix_s":value["resetsAt"].as_u64()}),
    )
}

fn result_field(source: &str, result: ProbeResult<Value>) -> Value {
    match result {
        Ok(v) => field(source, "reported", v),
        Err(reason) => field(source, reason, Value::Null),
    }
}

fn account_session(
    program: &Path,
    path: &OsString,
    cwd: &Path,
) -> ProbeResult<(Process, ProbeResult<Value>)> {
    let mut process = Process::start(
        program,
        &["app-server", "--listen", "stdio://"],
        path,
        cwd,
        true,
    )?;
    let client = json!({"clientInfo": {"name": "cellix", "title": "Cellix", "version": env!("CARGO_PKG_VERSION")}});
    let initialized = process.request(0, "initialize", client)?;
    if initialized["userAgent"].as_str().is_none_or(str::is_empty) {
        return Err("invalid_initialization");
    }

    process.write(&json!({"method":"initialized","params":{}}))?;
    let account = process
        .request(1, "account/read", json!({"refreshToken":false}))
        .and_then(|v| codex_account(&v));
    Ok((process, account))
}

fn codex(
    report: &mut Value,
    program: &Path,
    path: &OsString,
    cwd: &Path,
    limits: bool,
) -> ProbeResult<()> {
    let (mut process, account) = account_session(program, path, cwd)?;
    let chatgpt = account.as_ref().is_ok_and(|v| v["mode"] == "chatgpt");
    report["account"] = result_field(CODEX_ACCOUNT, account);
    report["models"] = models(&mut process);
    if limits {
        let result = if chatgpt {
            process
                .request(2, "account/rateLimits/read", json!({}))
                .and_then(|v| {
                    let bucket = &v["rateLimits"];
                    let primary = window(&bucket["primary"]);
                    let secondary = window(&bucket["secondary"]);
                    if primary.is_none() && secondary.is_none() {
                        return Err("capacity_unavailable");
                    }
                    Ok(json!({
                        "bucket": identifier(&bucket["limitId"]),
                        "primary": primary,
                        "secondary": secondary
                    }))
                })
        } else {
            Err("account_ineligible_or_unknown")
        };
        report["capacity"] = result_field(CODEX_CAPACITY, result);
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeAuth {
    logged_in: bool,
    auth_method: Value,
}

fn claude(report: &mut Value, program: &Path, path: &OsString, cwd: &Path) -> ProbeResult<()> {
    let mut process = Process::start(program, &["auth", "status"], path, cwd, false)?;
    process.input.take();
    let result: ClaudeAuth =
        serde_json::from_slice(&process.receive()?).map_err(|_| "invalid_native_response")?;
    let code = process.exit_code()?;
    if code != if result.logged_in { 0 } else { 1 } {
        return Err("inconsistent_native_response");
    }
    let mode = whitelisted(
        &result.auth_method,
        &[
            "none",
            "claude.ai",
            "oauth_token",
            "api_key",
            "api_key_helper",
            "third_party",
        ],
    );
    if mode.as_deref() == Some("none") && result.logged_in {
        return Err("inconsistent_native_response");
    }
    let state = if mode.is_some() {
        "reported"
    } else {
        "unsupported_account_mode"
    };
    report["account"] = field(
        CLAUDE_ACCOUNT,
        state,
        json!({"logged_in":result.logged_in,"mode":mode}),
    );
    Ok(())
}

fn project_ancestor(path: &Path) -> Option<&Path> {
    path.ancestors()
        .filter(|dir| {
            [".git", ".cellix", "cellix-harness.json"]
                .iter()
                .any(|marker| dir.join(marker).exists())
        })
        .last()
}

fn search_path(cwd: &Path) -> io::Result<(OsString, Option<PathBuf>)> {
    let checkout = project_ancestor(cwd);
    let excluded = checkout.map(Path::to_owned).or_else(|| {
        (cwd.parent().is_some()
            && std::env::var_os("HOME").map(PathBuf::from).as_deref() != Some(cwd))
        .then(|| cwd.to_owned())
    });
    let value = std::env::var_os("PATH").unwrap_or_default();
    let dirs = std::env::split_paths(&value)
        .filter(|p| p.is_absolute())
        .filter_map(|p| dunce::canonicalize(p).ok())
        .filter(|p| p != cwd && !excluded.as_ref().is_some_and(|root| p.starts_with(root)));
    Ok((
        std::env::join_paths(dirs).map_err(io::Error::other)?,
        excluded,
    ))
}

/// A system-installed native executable and the search path its helpers may use.
pub struct NativeProgram {
    pub executable: PathBuf,
    pub search_path: OsString,
}

fn outside_workspace(path: &Path, excluded: Option<&Path>) -> bool {
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return false;
    }
    // An override need not exist yet. Resolve the nearest existing ancestor,
    // including symlinks, before allowing its provider to create missing files.
    for parent in path.ancestors() {
        match std::fs::symlink_metadata(parent) {
            Ok(_) => {
                return dunce::canonicalize(parent).is_ok_and(|actual| {
                    excluded.is_none_or(|project| !actual.starts_with(project))
                });
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => return false,
        }
    }
    false
}

fn native_program(cli: Cli, path: &OsString, excluded: Option<&Path>) -> ProbeResult<PathBuf> {
    let (variable, default) = match cli {
        Cli::Codex => ("CODEX_HOME", ".codex"),
        Cli::Claude => ("CLAUDE_CONFIG_DIR", ".claude"),
        Cli::Gemini => return Err("unsupported_native_provider"),
    };
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    let config = std::env::var_os(variable)
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|dir| dir.join(default)));
    let config_root = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let claude_settings = (cli == Cli::Claude)
        .then(|| home.as_ref().map(|dir| dir.join(".claude.json")))
        .flatten();
    for dir in [home, config, config_root, claude_settings]
        .iter()
        .flatten()
    {
        if !outside_workspace(dir, excluded) {
            return Err("native_config_location_untrusted");
        }
    }
    std::env::split_paths(path)
        .find_map(|dir| {
            let entry = ask::find(cli.program(), &dir.into_os_string())?;
            let target = dunce::canonicalize(entry).ok()?;
            excluded
                .is_none_or(|root| !target.starts_with(root))
                .then_some(target)
        })
        .ok_or("native_cli_unavailable")
}

/// Resolve in the environment that will actually invoke the client. This checks
/// its executable and configuration location; native user configuration itself
/// remains an operator trust boundary.
pub fn resolve(cli: Cli, workspace: &Path) -> io::Result<NativeProgram> {
    let root = dunce::canonicalize(workspace)?;
    let (search_path, excluded) = search_path(&root)?;
    let executable =
        native_program(cli, &search_path, excluded.as_deref()).map_err(io::Error::other)?;
    Ok(NativeProgram {
        executable,
        search_path,
    })
}

const CODEX_ACCOUNT: &str = "codex app-server account/read";
const CODEX_MODELS: &str = "codex app-server model/list";
const CODEX_CAPACITY: &str = "codex app-server account/rateLimits/read";
const CLAUDE_ACCOUNT: &str = "claude auth status";

fn initial_report(cli: Cli, limits: bool) -> io::Result<Value> {
    let (account, models, capacity) = match cli {
        Cli::Codex => (
            field(CODEX_ACCOUNT, "unavailable", Value::Null),
            field(CODEX_MODELS, "unavailable", Value::Null),
            field(
                CODEX_CAPACITY,
                if limits {
                    "unavailable"
                } else {
                    "not_requested"
                },
                Value::Null,
            ),
        ),
        Cli::Claude => (
            field(CLAUDE_ACCOUNT, "unavailable", Value::Null),
            field(CLAUDE_ACCOUNT, "not_exposed", Value::Null),
            field(CLAUDE_ACCOUNT, "not_exposed", Value::Null),
        ),
        Cli::Gemini => {
            return Err(io::Error::other(
                "native metadata discovery is unavailable for this runner",
            ));
        }
    };
    Ok(
        json!({"provider":cli.program(),"native_probe":"unavailable","billing":"unverified",
        "account":account, "models":models, "capacity":capacity}),
    )
}

fn probe_directory(excluded: Option<&Path>) -> io::Result<tempfile::TempDir> {
    let isolated = crate::private::scratch()?;
    let probe_dir = dunce::canonicalize(isolated.path())?;
    if excluded.is_some_and(|p| probe_dir.starts_with(p)) || project_ancestor(&probe_dir).is_some()
    {
        return Err(io::Error::other(
            "native discovery needs a temporary directory outside a project",
        ));
    }
    Ok(isolated)
}

/// Resolve the executable once and require a positive supported subscription login
/// observation from that executable. Keep API keys and provider account IDs out of the broker protocol.
#[cfg(unix)]
pub(crate) fn subscription_program(root: &Path, cli: Cli) -> io::Result<NativeProgram> {
    // Metadata can describe a subscription alongside environment overrides that
    // select an API, cloud credential or gateway. Refuse the ambiguous launch,
    // without reading any credential values or modifying native user settings.
    let overrides: &[&str] = match cli {
        Cli::Claude => &[
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "ANTHROPIC_BASE_URL",
            "ANTHROPIC_CUSTOM_HEADERS",
            "CLAUDE_CODE_OAUTH_TOKEN",
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_CODE_USE_VERTEX",
            "CLAUDE_CODE_USE_FOUNDRY",
            "CLAUDE_CODE_USE_GATEWAY",
            "CLAUDE_CODE_USE_MANTLE",
            "ANTHROPIC_BEDROCK_BASE_URL",
            "ANTHROPIC_VERTEX_BASE_URL",
            "ANTHROPIC_FOUNDRY_BASE_URL",
        ],
        Cli::Codex => &[
            "OPENAI_API_KEY",
            "CODEX_API_KEY",
            "OPENAI_BASE_URL",
            "OPENAI_API_BASE",
            "AZURE_OPENAI_ENDPOINT",
            "CHATGPT_BASE_URL",
        ],
        Cli::Gemini => return Err(io::Error::other("unsupported native lead")),
    };
    // Named, never its value, so the person knows which to unset.
    let conflict = overrides
        .iter()
        .find(|key| std::env::var_os(key).is_some_and(|value| !value.is_empty()));
    if let Some(key) = conflict {
        return Err(io::Error::other(format!(
            "{key} is set: provider credential or endpoint override conflicts with subscription-only launch",
        )));
    }
    let native = resolve(cli, root)?;
    let excluded = project_ancestor(root).unwrap_or(root);
    let isolated = probe_directory(Some(excluded))?;
    let cwd = isolated.path();
    let account = match cli {
        Cli::Codex => account_session(&native.executable, &native.search_path, cwd)
            .and_then(|(_, account)| account)
            .map(|v| v["mode"] == "chatgpt"),
        Cli::Claude => {
            let mut report = initial_report(cli, false)?;
            claude(&mut report, &native.executable, &native.search_path, cwd).map(|()| {
                let a = &report["account"];
                a["status"] == "reported"
                    && a["value"]["logged_in"] == true
                    && a["value"]["mode"] == "claude.ai"
            })
        }
        Cli::Gemini => Err("unsupported_native_lead"),
    };
    if !account.map_err(io::Error::other)? {
        return Err(io::Error::other(
            "a native subscription login was not confirmed; sign in using the provider CLI",
        ));
    }
    Ok(native)
}

pub fn discover(clis: &[Cli], limits: bool) -> io::Result<Value> {
    let cwd = dunce::canonicalize(std::env::current_dir()?)?;
    let (path, excluded) = search_path(&cwd)?;
    let isolated = probe_directory(excluded.as_deref())?;
    let probe_dir = isolated.path();
    let mut providers = Vec::new();
    for &cli in clis {
        let mut report = initial_report(cli, limits)?;
        let result =
            native_program(cli, &path, excluded.as_deref()).and_then(|program| match cli {
                Cli::Codex => codex(&mut report, &program, &path, probe_dir, limits),
                Cli::Claude => claude(&mut report, &program, &path, probe_dir),
                Cli::Gemini => Err("unsupported_native_provider"),
            });
        report["native_probe"] = result.err().unwrap_or("responded").into();
        providers.push(report);
    }
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs();
    Ok(json!({"schema_version":1,"observed_at_unix_s":now,"providers":providers}))
}
