//! Putting Cellix into the tools around it. Everything here changes a file the user owns,
//! so it only runs when they ask, keeps whatever else is in that file, and refuses a file
//! it can't read rather than replace it.

pub mod mcp_config;

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use cellix_term::Bleed;
use serde_json::{Map, Value, json};

/// Loads a folder as a plugin in every session, which `--plugin-dir` does for one.
const PLUGIN_DIRS: &str = "CLAUDE_CODE_PLUGIN_DIRS";
/// What separates the folders in it, as in PATH: Windows paths have a `:` of their own.
const LIST: &str = if cfg!(windows) { ";" } else { ":" };
/// Connects to a running Cellix on its own, which `--ide` does for one session.
const AUTO_CONNECT: &str = "CLAUDE_CODE_AUTO_CONNECT_IDE";
/// Where Cellix is, for the plugin to start it by when Claude Code's PATH doesn't have it, as
/// when Claude Code is started from an IDE, a service or by its full path.
const CELLIX_BIN: &str = "CELLIX_BIN";
/// What Claude Code asks of tmux before it shows pictures inside it, read as it starts. In the
/// user's tmux config, so every tmux server has them.
const TMUX_LINES: [&str; 2] = ["set -g allow-passthrough on", "set -g focus-events on"];
const TMUX_NOTE: &str = "# Added by Cellix: Claude Code shows pictures inside tmux with these.";
/// Ghostty keeps Cmd+A (select the terminal's text) and Cmd+D (split) for itself, so an editor
/// inside never sees Select All or Select Next Match.
const GHOSTTY_FREE: [&str; 2] = ["keybind = super+d=unbind", "keybind = super+a=unbind"];
const CODEX_PLUGIN: &str = "cellix@cellix";

fn config_dir(var: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let chosen = var("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty());
    chosen
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(var("HOME")?).join(".claude")))
}

pub(crate) fn read_settings(path: &Path) -> io::Result<Map<String, Value>> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(e),
    };
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str(&text) {
        Ok(Value::Object(settings)) => Ok(settings),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} isn't valid JSON", path.display()),
        )),
    }
}

/// Written beside the file and moved over it, so a failure can't leave half a file.
/// Runs `write` with the settings file locked against the other Cellixes: the lock is
/// a persistent file beside it, held with the operating system's own file lock across
/// the whole transaction and never removed, so a paused writer's lock is never stolen,
/// and a writer that exits releases it as its process ends.
pub(crate) fn with_settings_lock<T>(
    path: &Path,
    write: impl FnOnce() -> io::Result<T>,
) -> io::Result<T> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let lock_path = path.with_extension("lock");
    let mut options = fs::OpenOptions::new();
    options.create(true).truncate(false).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }
    let lock = options.open(&lock_path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = lock.metadata()?;
        // SAFETY: geteuid has no preconditions or side effects.
        if !meta.is_file() || meta.uid() != unsafe { libc::geteuid() } || meta.nlink() != 1 {
            return Err(io::Error::other(
                "expected an account-owned regular settings lock",
            ));
        }
    }
    lock.lock()?;
    let result = write();
    let _ = lock.unlock();
    result
}

/// The write itself, for a caller already inside the lock.
pub(crate) fn write_settings_raw(path: &Path, settings: &Map<String, Value>) -> io::Result<()> {
    let text = serde_json::to_string_pretty(settings).map_err(io::Error::other)?;
    // Workspace settings can live in a checkout with an existing draft or symlink.
    use std::io::Write;
    let mut draft = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    writeln!(draft, "{text}")?;
    draft.persist(path).map_err(|e| e.error)?;
    Ok(())
}

/// Reads the settings file, lets `edit` change it, and writes it back, all under the
/// lock, so an edit never rests on a read another writer has since changed.
pub(crate) fn edit_settings<T>(
    path: &Path,
    edit: impl FnOnce(&mut Map<String, Value>) -> io::Result<T>,
) -> io::Result<T> {
    // Claude Code's, Codex's or Gemini's own settings.
    crate::kept_apart_in_tests(path);
    with_settings_lock(path, || {
        let mut settings = read_settings(path)?;
        let kept = edit(&mut settings)?;
        write_settings_raw(path, &settings)?;
        Ok(kept)
    })
}

fn folders(env: &Map<String, Value>) -> Vec<String> {
    let listed = env.get(PLUGIN_DIRS).and_then(Value::as_str).unwrap_or("");
    let listed = listed.split(LIST).filter(|d| !d.is_empty());
    listed.map(str::to_string).collect()
}

/// Whether Claude Code loads Cellix without being told to.
pub fn claude_installed(var: impl Fn(&str) -> Option<String>) -> bool {
    let Some(file) = config_dir(&var).map(|d| d.join("settings.json")) else {
        return false;
    };
    let Some(folder) = crate::plugin::folder(&var) else {
        return false;
    };
    let settings = read_settings(&file).unwrap_or_default();
    let env = settings.get("env").and_then(Value::as_object);
    env.is_some_and(|env| folders(env).contains(&folder.display().to_string()))
}

/// What a Terminal tab's shell starts with, so an agent typed at its prompt says what it's
/// doing as one Cellix starts does: Claude Code loads the plugin in `plugin` as it starts,
/// after any folders `CLAUDE_CODE_PLUGIN_DIRS` names already, and its hooks find this Cellix
/// by `CELLIX_BIN` where the shell's PATH doesn't. Without them a `claude` typed there ran no
/// hook of Cellix's unless the person had installed the plugin for every session, so its tab
/// only turned and the Agents list never had it (the user, 10 December: seven conversations
/// resumed in Terminal tabs). `plugin` is None where Claude Code loads it already: loaded
/// twice, every hook would run twice.
pub fn terminal_env(var: impl Fn(&str) -> Option<String>, plugin: Option<&Path>) -> Vec<String> {
    let mut env = Vec::new();
    if let Some(plugin) = plugin {
        let ours = plugin.display().to_string();
        let now = var(PLUGIN_DIRS).unwrap_or_default();
        let mut listed: Vec<&str> = now.split(LIST).filter(|d| !d.is_empty()).collect();
        if !listed.contains(&ours.as_str()) {
            listed.push(&ours);
            env.push(format!("{PLUGIN_DIRS}={}", listed.join(LIST)));
        }
    }
    if let Some(bin) = cellix_bin(&var) {
        env.push(format!("{CELLIX_BIN}={}", bin.display()));
    }
    env
}

/// Writes the plugin and adds it to the `env` block of Claude Code's user settings.
pub fn install_claude(var: impl Fn(&str) -> Option<String>) -> io::Result<()> {
    let missing = || io::Error::new(io::ErrorKind::NotFound, "no home folder");
    let file = config_dir(&var).ok_or_else(missing)?.join("settings.json");
    let folder = crate::plugin::folder(&var).ok_or_else(missing)?;
    // Before the plugin is written, so a settings file that can't be read stops it all.
    read_settings(&file)?;
    crate::plugin::write_to(&folder)?;
    edit_settings(&file, |settings| {
        let env = settings.entry("env").or_insert_with(|| json!({}));
        let Value::Object(env) = env else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the env block of Claude Code's settings isn't an object",
            ));
        };
        let mut listed = folders(env);
        let ours = folder.display().to_string();
        if !listed.contains(&ours) {
            listed.push(ours);
        }
        env.insert(PLUGIN_DIRS.to_string(), json!(listed.join(LIST)));
        env.insert(AUTO_CONNECT.to_string(), json!("1"));
        if let Some(bin) = cellix_bin(&var) {
            env.insert(CELLIX_BIN.to_string(), json!(bin.display().to_string()));
        }
        Ok(())
    })?;
    if on_path("tmux", &var) {
        add_tmux_lines(&var)?;
    }
    Ok(())
}

/// The tmux config tmux reads: the one that exists, or the first place it looks.
fn tmux_config(var: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let home = PathBuf::from(var("HOME")?);
    let classic = home.join(".tmux.conf");
    let xdg = var("XDG_CONFIG_HOME")
        .filter(|d| !d.is_empty())
        .map_or_else(|| home.join(".config"), PathBuf::from)
        .join("tmux/tmux.conf");
    Some(if !classic.exists() && xdg.exists() {
        xdg
    } else {
        classic
    })
}

/// Adds what Claude Code needs to show pictures in tmux, keeping the rest of the config, and
/// only the lines it lacks.
fn add_tmux_lines(var: &impl Fn(&str) -> Option<String>) -> io::Result<()> {
    let Some(path) = tmux_config(var) else {
        return Ok(());
    };
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let has = |line: &str| text.lines().any(|l| l.trim() == line);
    let missing: Vec<&str> = TMUX_LINES.into_iter().filter(|line| !has(line)).collect();
    if missing.is_empty() {
        return Ok(());
    }
    let mut added = text.clone();
    if !added.is_empty() && !added.ends_with('\n') {
        added.push('\n');
    }
    added.push_str(TMUX_NOTE);
    added.push('\n');
    for line in missing {
        added.push_str(line);
        added.push('\n');
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, added)
}

/// Takes back exactly the lines `add_tmux_lines` wrote, under its note.
fn remove_tmux_lines(var: &impl Fn(&str) -> Option<String>) -> io::Result<()> {
    let Some(path) = tmux_config(var) else {
        return Ok(());
    };
    let Ok(text) = fs::read_to_string(&path) else {
        return Ok(());
    };
    let mut kept = Vec::new();
    let mut ours = false;
    for line in text.lines() {
        if line == TMUX_NOTE {
            ours = true;
            continue;
        }
        if ours && TMUX_LINES.contains(&line) {
            continue;
        }
        ours = false;
        kept.push(line);
    }
    if kept.len() == text.lines().count() {
        return Ok(());
    }
    let mut left = kept.join("\n");
    if !left.is_empty() {
        left.push('\n');
    }
    fs::write(path, left)
}

/// This Cellix, by the path the PATH finds it at when that's the same file, since that path
/// stays put when Homebrew moves the real one on an upgrade.
fn cellix_bin(var: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let running = std::env::current_exe().ok()?;
    let same = |path: &Path| fs::canonicalize(path).ok() == fs::canonicalize(&running).ok();
    let name = if cfg!(windows) {
        "cellix.exe"
    } else {
        "cellix"
    };
    let path = var("PATH").unwrap_or_default();
    let found = std::env::split_paths(&path)
        .filter(|d| !d.as_os_str().is_empty())
        .map(|d| d.join(name))
        .find(|candidate| candidate.is_file());
    Some(found.filter(|f| same(f)).unwrap_or(running))
}

/// Takes back exactly what `install_claude` added, and leaves the plugin's files.
pub fn remove_claude(var: impl Fn(&str) -> Option<String>) -> io::Result<()> {
    let missing = || io::Error::new(io::ErrorKind::NotFound, "no home folder");
    let file = config_dir(&var).ok_or_else(missing)?.join("settings.json");
    let folder = crate::plugin::folder(&var).ok_or_else(missing)?;
    edit_settings(&file, |settings| {
        let Some(Value::Object(env)) = settings.get_mut("env") else {
            return Ok(());
        };
        let ours = folder.display().to_string();
        let left: Vec<String> = folders(env).into_iter().filter(|d| *d != ours).collect();
        if left.is_empty() {
            env.remove(PLUGIN_DIRS);
        } else {
            env.insert(PLUGIN_DIRS.to_string(), json!(left.join(LIST)));
        }
        env.remove(AUTO_CONNECT);
        env.remove(CELLIX_BIN);
        if env.is_empty() {
            settings.remove("env");
        }
        Ok(())
    })?;
    remove_tmux_lines(&var)
}

/// Runs an agent's own command, so its config stays its business, and returns what went
/// wrong in its words.
fn run(program: &str, args: &[&str]) -> io::Result<()> {
    let done = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()?;
    if done.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&done.stderr);
    let first = said
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("it refused");
    Err(io::Error::other(first.trim().to_string()))
}

fn codex_home(var: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let chosen = var("CODEX_HOME").filter(|d| !d.is_empty());
    chosen
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(var("HOME")?).join(".codex")))
}

/// Whether Codex has Cellix's plugin, which it records in its own config.
pub fn codex_installed(var: impl Fn(&str) -> Option<String>) -> bool {
    let config = codex_home(&var).map(|home| home.join("config.toml"));
    let text = config.and_then(|c| fs::read_to_string(c).ok());
    text.is_some_and(|t| t.contains(CODEX_PLUGIN))
}

/// Adds Cellix as a local marketplace and installs its plugin, with Codex's own commands.
pub fn install_codex(var: impl Fn(&str) -> Option<String>) -> io::Result<()> {
    let folder = crate::plugin::write_codex(var)?;
    let source = folder.display().to_string();
    run("codex", &["plugin", "marketplace", "add", &source])?;
    run("codex", &["plugin", "add", CODEX_PLUGIN])
}

pub fn remove_codex() -> io::Result<()> {
    run("codex", &["plugin", "remove", CODEX_PLUGIN])?;
    run("codex", &["plugin", "marketplace", "remove", "cellix"])
}

/// Whether Gemini CLI has Cellix's extension, which it keeps in a folder of its own.
pub fn gemini_installed(var: impl Fn(&str) -> Option<String>) -> bool {
    let home = var("HOME").map(PathBuf::from);
    home.is_some_and(|h| h.join(".gemini/extensions/cellix").exists())
}

pub fn install_gemini(var: impl Fn(&str) -> Option<String>) -> io::Result<()> {
    let folder = crate::plugin::write_gemini(var)?;
    let source = folder.display().to_string();
    // `--consent` doesn't cover its folder trust question. The user's click answered that.
    let mut child = Command::new("gemini")
        .args(["extensions", "install", &source, "--consent"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(b"y\n")?;
    }
    let done = child.wait_with_output()?;
    if done.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&done.stderr);
    let last = said.lines().rfind(|l| !l.trim().is_empty());
    Err(io::Error::other(
        last.unwrap_or("it refused").trim().to_string(),
    ))
}

pub fn remove_gemini() -> io::Result<()> {
    run("gemini", &["extensions", "uninstall", "cellix"])
}

/// A folder under the user's config: `XDG_CONFIG_HOME`, or `~/.config`.
fn config_home(var: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let chosen = var("XDG_CONFIG_HOME").filter(|d| !d.is_empty());
    chosen
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(var("HOME")?).join(".config")))
}

/// Where OpenCode loads Cellix's plugin from in every project: its global plugins folder,
/// where a file of its own is all it takes.
fn opencode_plugin(var: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    Some(config_home(var)?.join("opencode/plugins/cellix.js"))
}

pub fn opencode_installed(var: impl Fn(&str) -> Option<String>) -> bool {
    opencode_plugin(&var).is_some_and(|file| file.exists())
}

/// Writes the plugin OpenCode loads as it starts.
pub fn install_opencode(var: impl Fn(&str) -> Option<String>) -> io::Result<()> {
    let missing = || io::Error::new(io::ErrorKind::NotFound, "no home folder");
    let file = opencode_plugin(&var).ok_or_else(missing)?;
    crate::plugin::write_file(&file, crate::plugin::OPENCODE_PLUGIN)
}

/// Takes the plugin away, and nothing else.
pub fn remove_opencode(var: impl Fn(&str) -> Option<String>) -> io::Result<()> {
    match opencode_plugin(&var).map(fs::remove_file) {
        Some(Err(e)) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Where Copilot CLI reads the user's own hooks: a file of Cellix's in its hooks folder,
/// under `COPILOT_HOME` when that's set.
fn copilot_hooks(var: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let chosen = var("COPILOT_HOME")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from);
    let home = chosen.or_else(|| Some(PathBuf::from(var("HOME")?).join(".copilot")))?;
    Some(home.join("hooks/cellix.json"))
}

pub fn copilot_installed(var: impl Fn(&str) -> Option<String>) -> bool {
    copilot_hooks(&var).is_some_and(|file| file.exists())
}

pub fn install_copilot(var: impl Fn(&str) -> Option<String>) -> io::Result<()> {
    let missing = || io::Error::new(io::ErrorKind::NotFound, "no home folder");
    let file = copilot_hooks(&var).ok_or_else(missing)?;
    crate::plugin::write_file(&file, crate::plugin::COPILOT_HOOKS)
}

pub fn remove_copilot(var: impl Fn(&str) -> Option<String>) -> io::Result<()> {
    match copilot_hooks(&var).map(fs::remove_file) {
        Some(Err(e)) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Cursor's user hooks are one file, which may hold the user's own, so Cellix's go in beside
/// them and come out again by what they run.
fn cursor_hooks(var: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    Some(PathBuf::from(var("HOME")?).join(".cursor/hooks.json"))
}

/// What marks a hook as Cellix's in Cursor's file.
const CURSOR_MARK: &str = "cellix hook --agent Cursor";

fn ours(entry: &Value) -> bool {
    entry["command"]
        .as_str()
        .is_some_and(|command| command.contains(CURSOR_MARK))
}

pub fn cursor_installed(var: impl Fn(&str) -> Option<String>) -> bool {
    let file = cursor_hooks(&var).map(|file| read_settings(&file).unwrap_or_default());
    let hooks = file
        .as_ref()
        .and_then(|f| f.get("hooks"))
        .and_then(Value::as_object);
    hooks.is_some_and(|hooks| {
        let mut entries = hooks.values().filter_map(Value::as_array).flatten();
        entries.any(ours)
    })
}

/// Adds Cellix's hooks to Cursor's file, keeping everything else in it, and only once.
pub fn install_cursor(var: impl Fn(&str) -> Option<String>) -> io::Result<()> {
    let missing = || io::Error::new(io::ErrorKind::NotFound, "no home folder");
    let file = cursor_hooks(&var).ok_or_else(missing)?;
    edit_settings(&file, |settings| {
        let wanted: Value =
            serde_json::from_str(&crate::plugin::cursor_hooks()).map_err(io::Error::other)?;
        settings.entry("version").or_insert(json!(1));
        let hooks = settings.entry("hooks").or_insert_with(|| json!({}));
        let Value::Object(hooks) = hooks else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the hooks in Cursor's hooks.json aren't an object",
            ));
        };
        for (event, entries) in wanted["hooks"].as_object().into_iter().flatten() {
            let list = hooks.entry(event.clone()).or_insert_with(|| json!([]));
            let Value::Array(list) = list else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{event} in Cursor's hooks.json isn't a list"),
                ));
            };
            list.retain(|entry| !ours(entry));
            list.extend(entries.as_array().into_iter().flatten().cloned());
        }
        Ok(())
    })
}

/// Takes back exactly the hooks `install_cursor` added. A file left with nothing else in it
/// goes too.
pub fn remove_cursor(var: impl Fn(&str) -> Option<String>) -> io::Result<()> {
    let missing = || io::Error::new(io::ErrorKind::NotFound, "no home folder");
    let file = cursor_hooks(&var).ok_or_else(missing)?;
    with_settings_lock(&file, || {
        // The check lives inside the lock: two removers can't both pass it.
        if !file.exists() {
            return Ok(());
        }
        let mut settings = read_settings(&file)?;
        if let Some(Value::Object(hooks)) = settings.get_mut("hooks") {
            for list in hooks.values_mut() {
                if let Value::Array(list) = list {
                    list.retain(|entry| !ours(entry));
                }
            }
            hooks.retain(|_, list| list.as_array().is_none_or(|l| !l.is_empty()));
        }
        let empty = settings
            .get("hooks")
            .is_none_or(|h| h.as_object().is_some_and(Map::is_empty));
        if empty
            && settings
                .keys()
                .all(|key| key == "hooks" || key == "version")
        {
            fs::remove_file(&file).or_else(|e| {
                if e.kind() == io::ErrorKind::NotFound {
                    Ok(())
                } else {
                    Err(e)
                }
            })
        } else {
            write_settings_raw(&file, &settings)
        }
    })
}

/// How long `kiro-cli --version` may take before setup goes on without knowing.
const KIRO_WAIT: std::time::Duration = std::time::Duration::from_secs(5);
/// Kiro CLI's version, as its major and minor numbers.
pub type KiroVersion = (u32, u32);

/// Where Kiro CLI's V3 chat reads hooks in every workspace, beside the workspace's own and
/// the person's: a file of Cellix's own in its global hooks folder. No agent's file is
/// touched, which is where Kiro CLI 2.x kept hooks.
fn kiro_hooks(var: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    Some(PathBuf::from(var("HOME")?).join(".kiro/hooks/cellix.json"))
}

pub fn kiro_installed(var: impl Fn(&str) -> Option<String>) -> bool {
    kiro_hooks(&var).is_some_and(|file| file.exists())
}

/// The version of the Kiro CLI on the PATH, as `kiro-cli --version` says it, as its major and
/// minor numbers. None where there's none, it takes longer than `KIRO_WAIT`, or it says nothing
/// like a version.
pub fn kiro_version(var: impl Fn(&str) -> Option<String>) -> Option<KiroVersion> {
    let path = std::ffi::OsString::from(var("PATH")?);
    let program = crate::ask::find("kiro-cli", &path)?;
    let mut child = Command::new(program)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = std::time::Instant::now() + KIRO_WAIT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let output = child.wait_with_output().ok()?;
    read_version(&String::from_utf8_lossy(&output.stdout))
}

/// The first word of `said` that reads as a version, `3.4.1` or `v3.4`, as its major and minor
/// numbers.
pub fn read_version(said: &str) -> Option<KiroVersion> {
    said.split(|c: char| c.is_whitespace() || c == ',')
        .find_map(|word| {
            let mut parts = word.trim_start_matches('v').split('.');
            let major = parts.next()?.parse().ok()?;
            let minor = parts.next()?.parse().ok()?;
            Some((major, minor))
        })
}

/// Whether the Kiro CLI found has the trigger that runs as a call is about to ask the person,
/// which came in 3.4. Where that can't be told, it's taken to; 2.x reads none of the file, and
/// is taken to be updated to one that does.
fn kiro_asks(version: Option<KiroVersion>) -> bool {
    version.is_none_or(|v| !((3, 0)..(3, 4)).contains(&v))
}

/// Writes Cellix's hooks for Kiro CLI, as `version` runs them.
pub fn install_kiro(
    var: impl Fn(&str) -> Option<String>,
    version: Option<KiroVersion>,
) -> io::Result<()> {
    let missing = || io::Error::new(io::ErrorKind::NotFound, "no home folder");
    let file = kiro_hooks(&var).ok_or_else(missing)?;
    crate::plugin::write_file(&file, &crate::plugin::kiro_hooks(kiro_asks(version)))
}

/// Takes the file away, and nothing else in Kiro's hooks folder.
pub fn remove_kiro(var: impl Fn(&str) -> Option<String>) -> io::Result<()> {
    match kiro_hooks(&var).map(fs::remove_file) {
        Some(Err(e)) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// What setting Kiro CLI up says of the one found: whether it runs the hooks as they're
/// written, and what to do where it doesn't. Only V3 reads `~/.kiro/hooks`, its chat's
/// default from 3.0.
pub fn kiro_note(version: Option<KiroVersion>) -> String {
    match version {
        Some((major, minor)) if major < 3 => format!(
            "Kiro CLI {major}.{minor} reads hooks only from its agents' own files: from 3.0 its \
             V3 chat runs this one. Update it with kiro-cli update."
        ),
        Some((major, minor)) if !kiro_asks(version) => format!(
            "Kiro CLI {major}.{minor} runs it, but says when it asks you only from 3.4: update \
             it, then set it up again."
        ),
        _ => "Kiro CLI's V3 chat runs it as it starts.".to_string(),
    }
}

/// Whether a program can be run by name.
pub fn on_path(program: &str, var: impl Fn(&str) -> Option<String>) -> bool {
    let path = var("PATH").unwrap_or_default();
    // Windows runs `codex` as `codex.exe`, or `codex.cmd` where npm installed it.
    let names: Vec<String> = if cfg!(windows) {
        ["", ".exe", ".cmd", ".bat"]
            .iter()
            .map(|ending| format!("{program}{ending}"))
            .collect()
    } else {
        vec![program.to_string()]
    };
    std::env::split_paths(&path)
        .filter(|d| !d.as_os_str().is_empty())
        .any(|d| names.iter().any(|name| d.join(name).is_file()))
}

/// Ghostty's config file: the one that exists, or the first place it looks.
fn ghostty_config(var: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let home = PathBuf::from(var("HOME")?);
    let xdg = var("XDG_CONFIG_HOME")
        .filter(|d| !d.is_empty())
        .map_or_else(|| home.join(".config"), PathBuf::from)
        .join("ghostty/config");
    let mac = home.join("Library/Application Support/com.mitchellh.ghostty/config");
    Some(if !xdg.exists() && mac.exists() {
        mac
    } else {
        xdg
    })
}

/// Whether this is Ghostty, and it still keeps Cmd+D for itself.
pub fn ghostty_keeps_cmd_d(var: impl Fn(&str) -> Option<String>) -> Option<bool> {
    let ghostty = var("TERM").is_some_and(|t| t.contains("ghostty"));
    let config = ghostty_config(&var).filter(|_| ghostty)?;
    let text = fs::read_to_string(config).unwrap_or_default();
    let has = |wanted: &str| {
        text.lines()
            .any(|line| line.replace(' ', "") == wanted.replace(' ', ""))
    };
    Some(!GHOSTTY_FREE.iter().all(|line| has(line)))
}

/// How far tiles should reach past the text area. Only Ghostty is known to draw images over
/// its padding. The bottom padding isn't reported, so it's taken as the configured padding
/// and half a line of what the window has left over, which is the average.
pub fn window_bleed(var: impl Fn(&str) -> Option<String>, cell_height: usize) -> Bleed {
    if !var("TERM").is_some_and(|t| t.contains("ghostty")) {
        return Bleed::default();
    }
    let text = ghostty_config(&var)
        .and_then(|path| fs::read_to_string(path).ok())
        .unwrap_or_default();
    let padding = text
        .lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(key, _)| key.trim() == "window-padding-y")
        .filter_map(|(_, value)| value.rsplit(',').next()?.trim().parse::<usize>().ok())
        .next_back()
        .unwrap_or(2);
    // Points in the config, and pixels here. Retina screens have tall cells.
    let scale = if cell_height >= 24 { 2 } else { 1 };
    Bleed {
        cols: 8,
        rows: 3,
        padding: padding * scale + cell_height / 2,
    }
}

fn append_to_ghostty(lines: &[&str], var: &impl Fn(&str) -> Option<String>) -> io::Result<()> {
    let missing = || io::Error::new(io::ErrorKind::NotFound, "no home folder");
    let config = ghostty_config(var).ok_or_else(missing)?;
    if let Some(parent) = config.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut text = match fs::read_to_string(&config) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    fs::write(config, text)
}

/// Adds the line that lets Cmd+D through. Ghostty picks it up when its config reloads.
pub fn free_cmd_d(var: impl Fn(&str) -> Option<String>) -> io::Result<()> {
    let config = ghostty_config(&var).and_then(|path| fs::read_to_string(path).ok());
    let text = config.unwrap_or_default();
    let has = |wanted: &str| {
        text.lines()
            .any(|line| line.replace(' ', "") == wanted.replace(' ', ""))
    };
    let missing: Vec<&str> = GHOSTTY_FREE.iter().copied().filter(|l| !has(l)).collect();
    append_to_ghostty(&missing, &var)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn home() -> (TempDir, impl Fn(&str) -> Option<String>) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().display().to_string();
        let var = move |name: &str| match name {
            "HOME" => Some(root.clone()),
            "TERM" => Some("xterm-ghostty".to_string()),
            _ => None,
        };
        (dir, var)
    }

    fn claude_file(dir: &TempDir) -> PathBuf {
        dir.path().join(".claude/settings.json")
    }

    /// A Terminal tab's Claude Code loads the plugin after the person's own plugin folders,
    /// once, and nothing more where it's loaded already; either way the hooks can find Cellix.
    #[test]
    fn a_terminal_gives_claude_code_the_plugin_after_the_persons_own() {
        let plugin = Path::new("/data/cellix/claude-code");
        let theirs = |name: &str| (name == PLUGIN_DIRS).then(|| format!("/mine{LIST}"));
        let env = terminal_env(theirs, Some(plugin));
        let dirs = format!("{PLUGIN_DIRS}=/mine{LIST}/data/cellix/claude-code");
        assert_eq!(env[0], dirs);
        assert!(env[1].starts_with("CELLIX_BIN="), "{env:?}");
        let again = |name: &str| (name == PLUGIN_DIRS).then(|| plugin.display().to_string());
        let env = terminal_env(again, Some(plugin));
        assert!(
            env.iter().all(|pair| !pair.starts_with(PLUGIN_DIRS)),
            "{env:?}"
        );
        let env = terminal_env(|_| None, None);
        assert_eq!(env.len(), 1, "{env:?}");
        assert!(env[0].starts_with("CELLIX_BIN="), "{env:?}");
    }

    #[test]
    fn installing_leaves_the_rest_of_claudes_settings_alone() {
        let (dir, var) = home();
        fs::create_dir_all(dir.path().join(".claude")).unwrap();
        let before = r#"{"model":"opus","env":{"FOO":"1","CLAUDE_CODE_PLUGIN_DIRS":"/other"}}"#;
        fs::write(claude_file(&dir), before).unwrap();
        assert!(!claude_installed(&var));
        install_claude(&var).unwrap();
        assert!(claude_installed(&var));

        let after: Value =
            serde_json::from_str(&fs::read_to_string(claude_file(&dir)).unwrap()).unwrap();
        assert_eq!(after["model"], "opus");
        assert_eq!(after["env"]["FOO"], "1");
        assert_eq!(after["env"][AUTO_CONNECT], "1");
        let bin = after["env"][CELLIX_BIN].as_str().unwrap();
        assert!(
            Path::new(bin).is_file(),
            "where the plugin finds Cellix off the PATH: {bin}"
        );
        let dirs = after["env"][PLUGIN_DIRS].as_str().unwrap();
        assert!(dirs.starts_with(&format!("/other{LIST}")), "{dirs}");
        let plugin = crate::plugin::folder(&var).unwrap();
        assert!(plugin.join(".claude-plugin/plugin.json").exists());

        install_claude(&var).unwrap();
        let again = fs::read_to_string(claude_file(&dir)).unwrap();
        assert_eq!(again.matches("cellix/claude-code").count(), 1, "only once");

        remove_claude(&var).unwrap();
        assert!(!claude_installed(&var));
        let removed: Value =
            serde_json::from_str(&fs::read_to_string(claude_file(&dir)).unwrap()).unwrap();
        assert_eq!(
            removed,
            json!({"model": "opus", "env": {"FOO": "1", PLUGIN_DIRS: "/other"}})
        );
    }

    #[test]
    fn a_settings_file_it_cant_read_is_never_replaced() {
        let (dir, var) = home();
        fs::create_dir_all(dir.path().join(".claude")).unwrap();
        fs::write(claude_file(&dir), "{ not json").unwrap();
        assert!(install_claude(&var).is_err());
        assert!(remove_claude(&var).is_err());
        assert_eq!(fs::read_to_string(claude_file(&dir)).unwrap(), "{ not json");
        assert!(
            !crate::plugin::folder(&var).unwrap().exists(),
            "nothing half done"
        );
    }

    /// Claude Code shows pictures inside tmux only with these on as it starts, so they go in
    /// the user's tmux config, under a note, keeping what was there; removing takes back
    /// just those.
    #[test]
    fn tmux_gets_what_claude_code_needs_for_pictures() {
        let (dir, home_var) = home();
        let bin = dir.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("tmux"), "").unwrap();
        let path = bin.display().to_string();
        let var = |name: &str| {
            if name == "PATH" {
                Some(path.clone())
            } else {
                home_var(name)
            }
        };
        let conf = dir.path().join(".tmux.conf");
        fs::write(&conf, "set -g mouse on\nset -g focus-events on\n").unwrap();
        install_claude(var).unwrap();
        let text = fs::read_to_string(&conf).unwrap();
        assert_eq!(
            text,
            format!(
                "set -g mouse on\nset -g focus-events on\n{TMUX_NOTE}\nset -g allow-passthrough on\n"
            ),
            "only what was missing"
        );
        install_claude(var).unwrap();
        assert_eq!(fs::read_to_string(&conf).unwrap(), text, "once");
        remove_claude(var).unwrap();
        assert_eq!(
            fs::read_to_string(&conf).unwrap(),
            "set -g mouse on\nset -g focus-events on\n",
            "and the user's own lines stay"
        );
        // Without tmux, its config isn't touched.
        let (dir, var) = home();
        install_claude(var).unwrap();
        assert!(!dir.path().join(".tmux.conf").exists());
    }

    #[test]
    fn installing_works_with_no_settings_yet() {
        let (_dir, var) = home();
        install_claude(&var).unwrap();
        assert!(claude_installed(&var));
        remove_claude(&var).unwrap();
        assert!(!claude_installed(&var));
    }

    #[test]
    fn cmd_d_is_freed_once_and_keeps_the_config() {
        let (dir, var) = home();
        let config = dir.path().join(".config/ghostty/config");
        fs::create_dir_all(config.parent().unwrap()).unwrap();
        fs::write(&config, "font-size = 14").unwrap();
        assert_eq!(ghostty_keeps_cmd_d(&var), Some(true));
        free_cmd_d(&var).unwrap();
        assert_eq!(ghostty_keeps_cmd_d(&var), Some(false));
        assert_eq!(
            fs::read_to_string(&config).unwrap(),
            format!("font-size = 14\n{}\n{}\n", GHOSTTY_FREE[0], GHOSTTY_FREE[1]),
            "Cmd+D and Cmd+A, each once"
        );
        free_cmd_d(&var).unwrap();
        assert_eq!(
            fs::read_to_string(&config)
                .unwrap()
                .matches("unbind")
                .count(),
            2
        );
    }

    #[test]
    fn tiles_only_leave_the_text_area_on_ghostty() {
        let (dir, var) = home();
        fs::create_dir_all(dir.path().join(".config/ghostty")).unwrap();
        fs::write(
            dir.path().join(".config/ghostty/config"),
            "font-size = 14\nwindow-padding-y = 8\n",
        )
        .unwrap();
        let bleed = window_bleed(&var, 36);
        assert!(bleed.cols > 0 && bleed.rows > 0);
        // The padding it's set to, in pixels, and half a line of what a window leaves over.
        assert_eq!(bleed.padding, 16 + 18);
        let other = |name: &str| (name == "TERM").then(|| "xterm-kitty".to_string());
        assert_eq!(window_bleed(other, 36), Bleed::default());
    }

    #[test]
    fn a_codex_install_is_read_from_its_config() {
        let (dir, var) = home();
        assert!(!codex_installed(&var));
        fs::create_dir_all(dir.path().join(".codex")).unwrap();
        let config = "[plugins.\"cellix@cellix\"]\nenabled = true\n";
        fs::write(dir.path().join(".codex/config.toml"), config).unwrap();
        assert!(codex_installed(&var));
    }

    /// OpenCode and Copilot CLI read every file in a folder of theirs, so each gets one of
    /// Cellix's own; Cursor has one file, so its hooks go in beside the user's and come out
    /// again by what they run.
    #[test]
    fn opencode_copilot_and_cursor_get_their_hooks_and_lose_only_them() {
        let (dir, var) = home();
        assert!(!opencode_installed(&var) && !copilot_installed(&var) && !cursor_installed(&var));
        install_opencode(&var).unwrap();
        let plugin = dir.path().join(".config/opencode/plugins/cellix.js");
        assert!(
            fs::read_to_string(&plugin)
                .unwrap()
                .contains("export const Cellix")
        );
        install_copilot(&var).unwrap();
        let hooks: Value = serde_json::from_str(
            &fs::read_to_string(dir.path().join(".copilot/hooks/cellix.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(hooks["version"], 1);
        let notify = hooks["hooks"]["Notification"][0]["bash"].as_str().unwrap();
        assert!(
            notify.starts_with("cellix hook --agent Copilot notify"),
            "{notify}"
        );
        assert!(opencode_installed(&var) && copilot_installed(&var));

        let file = dir.path().join(".cursor/hooks.json");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let theirs =
            r#"{"version": 1, "hooks": {"stop": [{"command": "./audit.sh"}]}, "note": "mine"}"#;
        fs::write(&file, theirs).unwrap();
        install_cursor(&var).unwrap();
        install_cursor(&var).unwrap();
        let both: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        let stops = both["hooks"]["stop"].as_array().unwrap();
        assert_eq!(stops.len(), 2, "theirs and Cellix's, once: {stops:?}");
        assert_eq!(stops[0]["command"], "./audit.sh");
        assert_eq!(both["note"], "mine");
        let prompt = both["hooks"]["beforeSubmitPrompt"][0]["command"]
            .as_str()
            .unwrap();
        assert!(
            prompt.contains("cellix hook --agent Cursor prompt"),
            "{prompt}"
        );
        assert!(cursor_installed(&var));
        remove_cursor(&var).unwrap();
        let left: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(
            left,
            json!({"version": 1, "hooks": {"stop": [{"command": "./audit.sh"}]}, "note": "mine"})
        );
        // Where Cellix's were all there was, the file goes with them.
        fs::remove_file(&file).unwrap();
        install_cursor(&var).unwrap();
        remove_cursor(&var).unwrap();
        assert!(!file.exists());
        // One it can't read is never replaced.
        fs::write(&file, "{ not json").unwrap();
        assert!(install_cursor(&var).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "{ not json");

        remove_opencode(&var).unwrap();
        remove_copilot(&var).unwrap();
        assert!(!opencode_installed(&var) && !copilot_installed(&var));
        remove_opencode(&var).unwrap();
    }

    /// Kiro CLI's V3 chat reads every file in its global hooks folder, so Cellix's are a file
    /// of their own there, in the shape its docs give: each of its triggers calling `cellix
    /// hook --agent Kiro`, falling back to `CELLIX_BIN`, never failing the agent. Remove takes
    /// that file and leaves the person's own beside it. Where Kiro CLI is known to be older than
    /// 3.4, the trigger it doesn't have is left out.
    #[test]
    fn kiro_gets_a_hooks_file_of_its_own_and_loses_only_it() {
        let (dir, var) = home();
        let folder = dir.path().join(".kiro/hooks");
        fs::create_dir_all(&folder).unwrap();
        let theirs = r#"{"version":"v1","hooks":[{"name":"lint","trigger":"Stop","action":{"type":"command","command":"npm run lint"}}]}"#;
        fs::write(folder.join("lint.json"), theirs).unwrap();
        assert!(!kiro_installed(&var));
        install_kiro(&var, None).unwrap();
        assert!(kiro_installed(&var));
        let file = folder.join("cellix.json");
        let hooks: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(hooks["version"], "v1");
        let said: Vec<(&str, &str)> = hooks["hooks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|hook| {
                assert_eq!(hook["action"]["type"], "command");
                let command = hook["action"]["command"].as_str().unwrap();
                (hook["trigger"].as_str().unwrap(), command)
            })
            .collect();
        let kinds = [
            ("SessionStart", "session-start"),
            ("UserPromptSubmit", "prompt"),
            ("PreToolUse", "working"),
            ("PermissionRequest", "notify"),
            ("PostToolUse", "tool-done"),
            ("Stop", "stop"),
            ("SessionEnd", "session-end"),
        ];
        assert_eq!(said.len(), kinds.len(), "{said:?}");
        for ((trigger, command), (wanted, kind)) in said.iter().zip(kinds) {
            assert_eq!(*trigger, wanted);
            let call = format!("hook --agent Kiro {kind} 2>/dev/null");
            let wanted = if cfg!(windows) {
                format!("cellix hook --agent Kiro {kind}")
            } else {
                format!("cellix {call} || \"$CELLIX_BIN\" {call} || true")
            };
            assert_eq!(*command, wanted);
        }
        // Known to be older than 3.4, it's written without what that Kiro can't load.
        install_kiro(&var, Some((3, 2))).unwrap();
        let older = fs::read_to_string(&file).unwrap();
        assert!(!older.contains("PermissionRequest"), "{older}");
        assert!(older.contains("UserPromptSubmit"), "{older}");
        install_kiro(&var, Some((3, 5))).unwrap();
        assert!(
            fs::read_to_string(&file)
                .unwrap()
                .contains("PermissionRequest")
        );

        remove_kiro(&var).unwrap();
        assert!(!file.exists() && !kiro_installed(&var));
        assert_eq!(
            fs::read_to_string(folder.join("lint.json")).unwrap(),
            theirs
        );
        remove_kiro(&var).unwrap();
    }

    /// What `kiro-cli --version` says is read for its numbers, and setup says what a Kiro too
    /// old for the hooks needs.
    #[test]
    fn setup_says_what_an_older_kiro_needs() {
        assert_eq!(read_version("kiro-cli 3.4.1\n"), Some((3, 4)));
        assert_eq!(read_version("Kiro CLI v2.6.0"), Some((2, 6)));
        assert_eq!(read_version("kiro-cli"), None);
        let older = kiro_note(Some((2, 6)));
        assert!(older.contains("from 3.0"), "{older}");
        assert!(older.contains("kiro-cli update"), "{older}");
        let asks = kiro_note(Some((3, 2)));
        assert!(asks.contains("3.4"), "{asks}");
        assert_eq!(kiro_note(Some((3, 5))), kiro_note(None));
    }

    #[test]
    fn other_terminals_have_nothing_to_free() {
        let (_dir, var) = home();
        let elsewhere = |name: &str| (name != "TERM").then(|| var(name)).flatten();
        assert_eq!(ghostty_keeps_cmd_d(elsewhere), None);
    }

    #[test]
    fn programs_are_found_on_the_path() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("codex"), "").unwrap();
        let root = dir.path().display().to_string();
        let path = std::env::join_paths(["/nowhere", &root]).unwrap();
        let var = move |_: &str| Some(path.to_string_lossy().into_owned());
        assert!(on_path("codex", &var));
        assert!(!on_path("claude", &var));
    }

    /// A login shell of the test's own, set as the person's: its startup files say something,
    /// then put a folder holding a stand-in Claude Code on PATH, as nvm does; it leaves word
    /// of where it was asked from and how; and it runs what `-c` gives it.
    #[cfg(unix)]
    fn login_shell(dir: &Path, startup: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let agents = dir.join("nvm/versions/node/v22.3.0/bin");
        fs::create_dir_all(&agents).unwrap();
        let claude = agents.join("claude");
        fs::write(&claude, "#!/bin/sh\necho stand-in claude\n").unwrap();
        fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
        let shell = dir.join("login-shell");
        let script = format!(
            "#!/bin/sh\necho 'Welcome back!'\npwd > '{d}/asked-from'\necho \"$1 $2 $3\" > '{d}/flags'\n\
             if [ -t 0 ]; then echo tty > '{d}/stdin'; fi\n{startup}\n\
             PATH='{agents}':\"$PATH\"; export PATH\nfor last; do :; done\nexec /bin/sh -c \"$last\"\n",
            d = dir.display(),
            agents = agents.display(),
        );
        fs::write(&shell, script).unwrap();
        fs::set_permissions(&shell, fs::Permissions::from_mode(0o755)).unwrap();
        shell
    }

    /// Started as Finder, launchd or a command over SSH starts it, with the system's PATH
    /// alone, Cellix finds what the person's login shell has: an agent nvm installed, which
    /// that PATH misses (0.36.0 found no agents on a Mac whose terminal ran both).
    #[cfg(unix)]
    #[test]
    fn a_thin_path_takes_the_login_shells_and_finds_the_agent_it_has() {
        use crate::shell_path;
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().canonicalize().unwrap();
        let home = dir.join("home");
        fs::create_dir_all(&home).unwrap();
        let shell = login_shell(&dir, "");
        let thin = "/usr/bin:/bin:/usr/sbin:/sbin";
        let on = |path: &std::ffi::OsStr| {
            let path = path.to_string_lossy().into_owned();
            on_path("claude", move |name| (name == "PATH").then(|| path.clone()))
        };
        assert!(!on(thin.as_ref()), "the system's PATH has no agent");
        let (path, said) = shell_path::wanted(
            (Some(thin.as_ref()), None),
            Some(&home),
            None,
            &shell,
            shell_path::WAIT,
        )
        .expect("a thin PATH asks the shell");
        assert_eq!(said, shell_path::READ);
        assert!(on(&path), "{path:?}");
        let dirs: Vec<_> = std::env::split_paths(&path).collect();
        assert!(
            dirs[0].ends_with("nvm/versions/node/v22.3.0/bin"),
            "{dirs:?}"
        );
        assert!(dirs.contains(&home.join(".local/bin")), "the guesses stay");
        let read = |name: &str| fs::read_to_string(dir.join(name)).unwrap_or_default();
        assert_eq!(read("asked-from").trim(), home.display().to_string());
        assert_eq!(read("flags").trim(), "-l -i -c");
        assert_eq!(read("stdin"), "", "nothing to read");

        // Asked already, or started from a terminal, it isn't asked again.
        let asked = shell_path::wanted(
            (Some(thin.as_ref()), Some("failed: no answer".as_ref())),
            Some(&home),
            None,
            &shell,
            shell_path::WAIT,
        );
        assert!(asked.is_none());
        let terminal = format!("{}:{thin}", dir.join("go/bin").display());
        let asked = shell_path::wanted(
            (Some(terminal.as_ref()), None),
            Some(&home),
            None,
            &shell,
            shell_path::WAIT,
        );
        assert!(asked.is_none());
    }

    /// A login shell that never answers is given up on in its time, what it started with it,
    /// and Cellix runs with the PATH it had and the guesses, saying the shell's wasn't read.
    #[cfg(unix)]
    #[test]
    fn a_login_shell_that_never_answers_falls_back_and_says_so() {
        use crate::shell_path;
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().canonicalize().unwrap();
        let home = dir.join("home");
        fs::create_dir_all(&home).unwrap();
        // Its startup files hang, with something in the background holding its output.
        let shell = login_shell(&dir, "sleep 60 &\nsleep 60");
        let thin = "/usr/bin:/bin:/usr/sbin:/sbin";
        let began = std::time::Instant::now();
        let (path, said) = shell_path::wanted(
            (Some(thin.as_ref()), None),
            Some(&home),
            None,
            &shell,
            std::time::Duration::from_millis(600),
        )
        .unwrap();
        assert!(
            began.elapsed() < std::time::Duration::from_secs(4),
            "{:?}",
            began.elapsed()
        );
        assert!(shell_path::failed(Some(&said)), "{said}");
        assert!(said.contains("didn't answer"), "{said}");
        let dirs: Vec<_> = std::env::split_paths(&path).collect();
        assert_eq!(&dirs[..2], [Path::new("/usr/bin"), Path::new("/bin")]);
        assert!(dirs.contains(&home.join(".local/bin")));
        assert!(!dirs.iter().any(|d| d.starts_with(dir.join("nvm"))));
        // A shell that ends without printing a PATH is no better.
        let quiet = dir.join("quiet-shell");
        fs::write(&quiet, "#!/bin/sh\necho 'only noise'\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&quiet, fs::Permissions::from_mode(0o755)).unwrap();
        let (_, said) =
            shell_path::resolve(Some(thin.as_ref()), Some(&home), &quiet, shell_path::WAIT);
        assert!(said.contains("printed no PATH"), "{said}");
    }
}
