//! One connection per workspace PTY. The UI applies every returned action,
//! tagging output and exits with its generation. No input is stored here.
use crate::bootstrap;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone)]
pub enum Profile {
    Local {
        executable: PathBuf,
        directory: PathBuf,
        theme: String,
    },
    Ssh {
        alias: String,
        keepalive: u8,
        directory: String,
        theme: String,
    },
    Vitrine {
        picker: bool,
        machine: String,
        keepalive: u8,
        directory: String,
        theme: String,
    },
    RemoteShell {
        alias: String,
        guest: bool,
        keepalive: Option<u8>,
        remote: String,
        directory: String,
    },
    RemoteCommand {
        executable: PathBuf,
        directory: String,
        theme: String,
    },
    Custom {
        executable: PathBuf,
        args: Vec<String>,
    },
    Shell {
        executable: PathBuf,
        directory: PathBuf,
    },
}

pub enum Action {
    /// Use a fresh terminal and PTY. Drop any pending keyboard and paste events.
    Launch { generation: u64, command: Command },
    /// Open a new child in this machine's signed-in guest.
    Share { generation: u64, args: Vec<String> },
    /// Close and reap only this generation's PTY child.
    Cancel { generation: u64 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    Network,
    Authentication,
    ConsoleBusy,
    HostKey,
    Missing,
    Mismatch,
    InvalidProfile,
    Unsupported,
    Install,
    Download,
    Architecture,
    Bootstrap,
    Folder,
    Startup,
    Permission,
    OlderBroker,
    Socket,
    Disconnected,
    LegacyLaunch,
    CommandUnavailable,
    Unpublished,
    Integrity,
    Unverified,
    Ended,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Disconnected,
    Connecting,
    Reattaching,
    Manual,
    Console,
    Picking,
    Connected,
    Restored,
    WaitingForNetwork,
    Retrying,
    Blocked(Failure),
}

impl Failure {
    /// The connection itself couldn't be made: not a session that ended or
    /// changed, and not a console someone else holds, which say so themselves.
    fn connecting(self) -> bool {
        !matches!(
            self,
            Self::Missing | Self::Mismatch | Self::Ended | Self::ConsoleBusy
        )
    }
}

impl State {
    /// A connection being made or remade, in the words a workspace's row and
    /// its pane show beside a spinner. None once it's settled either way.
    pub fn progress(self) -> Option<&'static str> {
        match self {
            Self::Connecting => Some("Connecting…"),
            Self::Reattaching | Self::Retrying => Some("Reconnecting…"),
            Self::WaitingForNetwork => Some("Waiting for network…"),
            _ => None,
        }
    }

    /// Why the connection couldn't be made, when that's what stopped it.
    pub fn couldnt_connect(self) -> Option<&'static str> {
        match self {
            Self::Blocked(reason) if reason.connecting() => Some(self.label()),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Disconnected => "Disconnected",
            Self::Connecting => "Connecting",
            Self::Reattaching => "Reattaching workspace",
            Self::Manual => "Manual connection · confirm when ready",
            Self::Console => "Waiting for shell",
            Self::Picking => "Choose a folder",
            Self::Connected => "Connected",
            Self::Restored => "Session restored",
            Self::WaitingForNetwork => "Waiting for network",
            Self::Retrying => "Connection interrupted · retrying",
            Self::Blocked(reason) => match reason {
                Failure::Network => "Transport interrupted",
                Failure::ConsoleBusy => "Console in use",
                Failure::Authentication => "Sign in to reconnect",
                Failure::HostKey => "Check host key before reconnecting",
                Failure::Missing => "Original session ended",
                Failure::Mismatch => "Workspace identity changed",
                Failure::Unsupported => "Install the matching Cellix CLI on this host",
                Failure::Unpublished => concat!(
                    "Cellix ",
                    env!("CARGO_PKG_VERSION"),
                    " isn't available to download yet. Retry after publication."
                ),
                Failure::Install => {
                    "Remote install failed · check GitHub access, curl, tar and sha256sum"
                }
                Failure::Integrity => {
                    "Cellix checksum or package verification failed · installation stopped"
                }
                Failure::Download => "Download failed · check GitHub access and curl on the guest",
                Failure::Architecture => {
                    "Unsupported guest · Cellix requires Linux on x86_64 or arm64"
                }
                Failure::Bootstrap => {
                    "No setup reply · retry at an empty shell with sh, base64 and gzip"
                }
                Failure::Folder => "Folder unavailable · check the path and access on the guest",
                Failure::Startup => "Couldn’t open the workspace · check the guest’s Cellix server",
                Failure::Permission => {
                    "Permission denied · run `cellix server ls` there to see why"
                }
                Failure::OlderBroker => {
                    "An older Cellix holds this folder · check its running sessions"
                }
                Failure::Socket => {
                    "Couldn’t reach the workspace server socket · check the guest and retry"
                }
                Failure::Disconnected => {
                    "Connection closed during startup · check the guest and retry"
                }
                Failure::LegacyLaunch => {
                    "Guest launch failed · check the folder and server, then reopen"
                }
                Failure::CommandUnavailable => {
                    "Rejoining needs SSH · reopen the folder through the console"
                }
                Failure::InvalidProfile => "Check connection settings",
                Failure::Unverified => "Check connection and authentication",
                Failure::Ended => "Session ended",
            },
        }
    }
}

// Finder starts Desktop with launchd's PATH, which has none of what the person's shell adds:
// nvm, fnm, asdf, pnpm, ~/.local/bin. Their login shell is asked once for its PATH, from
// their home folder, as Desktop starts (`shell_path`); the local client, its broker, the
// hosts and the programs they start run with it, before the folders agents are often
// installed in. Where it couldn't be read, the guesses alone, and the client is told so, to
// say it where agents are listed.
#[cfg(target_os = "macos")]
fn local_path(
    inherited: Option<&std::ffi::OsStr>,
    shell: Option<&std::ffi::OsStr>,
    home: Option<&std::path::Path>,
) -> std::ffi::OsString {
    crate::shell_path::merge(inherited, shell, home)
}

/// What the login shell said of its PATH, and `shell_path::VAR` for it.
#[cfg(target_os = "macos")]
#[derive(Clone, Debug, PartialEq)]
pub struct ShellPath {
    pub path: Option<std::ffi::OsString>,
    pub said: String,
}

#[cfg(target_os = "macos")]
impl ShellPath {
    /// Asks `shell` from `home`, giving it `wait`.
    pub fn ask(shell: &std::path::Path, home: Option<&std::path::Path>, wait: Duration) -> Self {
        use crate::shell_path::{FAILED, READ, ask};
        let asked = match home {
            Some(home) if home.is_dir() => ask(shell, home, wait),
            _ => Err("no home folder to ask from".into()),
        };
        match asked {
            Ok(path) => Self {
                path: Some(path),
                said: READ.into(),
            },
            Err(why) => Self {
                path: None,
                said: format!("{FAILED}{why}"),
            },
        }
    }
}

#[cfg(all(target_os = "macos", not(test)))]
static SHELL_PATH: std::sync::OnceLock<ShellPath> = std::sync::OnceLock::new();

#[cfg(all(target_os = "macos", test))]
thread_local! {
    /// What a test says the login shell said: a test never asks the person's own.
    pub static TEST_SHELL_PATH: std::cell::RefCell<Option<ShellPath>> =
        const { std::cell::RefCell::new(None) };
    /// The PATH a test says Desktop started with, in place of the one its runner gave it,
    /// which may hold anything (#186).
    pub static TEST_INHERITED_PATH: std::cell::RefCell<Option<std::ffi::OsString>> =
        const { std::cell::RefCell::new(None) };
}

/// Ask once without making the first window wait on a slow startup file.
pub fn warm_shell_path() {
    #[cfg(all(target_os = "macos", not(test)))]
    std::thread::spawn(|| {
        SHELL_PATH.get_or_init(|| {
            let home = std::env::var_os("HOME").map(PathBuf::from);
            let shell = crate::shell_path::login_shell();
            ShellPath::ask(&shell, home.as_deref(), crate::shell_path::WAIT)
        });
    });
}

/// A test's workspace servers keep their sessions in a cache of the test's own, beside its
/// project, gone when the test's thread ends: in the run's shared cache, a host a test left
/// outlived the test's folder, holding a shell, until the guard ended it (18 December 2026).
/// Before it goes, what it still holds is stopped through each host's own connection, since
/// Cellix ends no session by itself and a host outlives its socket's folder.
/// Only where the test hasn't chosen a cache: the run's is the one harness/x gives, the same
/// folder as TMPDIR, and a test that sets its own (the finder's) keeps it.
/// The test's name is kept beside the folder, as `<folder>.test` in the run's cache, which
/// outlives it: a host that ran on all the same is still named in the guard's log
/// (`harness/reap.py`), where a name inside the folder went with it.
#[cfg(test)]
pub(crate) mod test_cache {
    use std::cell::RefCell;
    use std::path::PathBuf;

    use std::time::{Duration, Instant};

    thread_local! {
        static OWN: RefCell<Option<Own>> = const { RefCell::new(None) };
    }

    pub(crate) fn own() -> Option<PathBuf> {
        if std::env::var_os("XDG_CACHE_HOME") != std::env::var_os("TMPDIR") {
            return None;
        }
        OWN.with(|own| {
            let mut own = own.borrow_mut();
            if own.is_none() {
                *own = Own::new();
                if let (Some(dir), Some(test)) = (own.as_ref(), std::thread::current().name()) {
                    let mut beside = dir.path().as_os_str().to_owned();
                    beside.push(".test");
                    let _ = std::fs::write(beside, test);
                }
            }
            own.as_ref().map(|dir| dir.path().to_owned())
        })
    }

    /// A test's cache: what it still holds is stopped through its hosts as the test ends,
    /// then it's removed until it's gone. What the test started may still be writing in it as
    /// it goes (the server's state, mise in the shell), and one removal stops at the first
    /// folder written to meanwhile, leaving the rest: `TempDir` drops that error, so the folder
    /// outlived its test.
    pub(crate) struct Own(
        tempfile::TempDir,
        /// What it held as the test began (`crate::tests::Began`).
        #[cfg(unix)]
        Option<crate::tests::Began>,
    );

    impl Own {
        pub(crate) fn new() -> Option<Own> {
            let dir = tempfile::Builder::new().prefix(".cache").tempdir().ok()?;
            #[cfg(unix)]
            let began = crate::tests::Began::now(dir.path());
            Some(Own(
                dir,
                #[cfg(unix)]
                began,
            ))
        }

        pub(crate) fn path(&self) -> &std::path::Path {
            self.0.path()
        }
    }

    impl Drop for Own {
        fn drop(&mut self) {
            #[cfg(unix)]
            crate::tests::stop_held(self.0.path(), self.1.as_ref());
            let deadline = Instant::now() + Duration::from_secs(5);
            while let Err(e) = std::fs::remove_dir_all(self.0.path()) {
                if e.kind() == std::io::ErrorKind::NotFound || Instant::now() > deadline {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

fn local_command(executable: &std::path::Path) -> Command {
    #[cfg(target_os = "macos")]
    {
        #[cfg(test)]
        let shell = TEST_SHELL_PATH
            .with(|said| said.borrow().clone())
            .unwrap_or(ShellPath {
                path: None,
                said: "failed: a test asks no login shell".into(),
            });
        // While Desktop's probe is still running, the CLI can resolve a
        // thin PATH in its own process just as it does over SSH.
        #[cfg(not(test))]
        let Some(shell) = SHELL_PATH.get() else {
            return Command::new(executable);
        };
        #[cfg(test)]
        let inherited = TEST_INHERITED_PATH
            .with(|said| said.borrow().clone())
            .or_else(|| std::env::var_os("PATH"));
        #[cfg(not(test))]
        let inherited = std::env::var_os("PATH");
        let mut command = Command::new(executable);
        command.env(
            "PATH",
            local_path(
                inherited.as_deref(),
                shell.path.as_deref(),
                std::env::var_os("HOME").map(PathBuf::from).as_deref(),
            ),
        );
        command.env(crate::shell_path::VAR, &shell.said);
        command
    }
    #[cfg(not(target_os = "macos"))]
    Command::new(executable)
}

impl Profile {
    fn legacy(&self, identity: Option<&str>, automatic: bool) -> Option<Command> {
        if let Self::Ssh {
            alias,
            keepalive,
            theme,
            directory,
        } = self
        {
            let mode = self.mode(identity, automatic, false)?;
            let remote = bootstrap::legacy_command(&mode, theme, directory)?;
            return bootstrap::transport(
                alias,
                false,
                bootstrap::Purpose::Workspace {
                    keepalive: *keepalive,
                    automatic,
                    attach: identity.is_some(),
                },
                &remote,
            );
        }
        self.command_for(identity, automatic, false)
    }

    fn ssh(&self) -> bool {
        matches!(self, Self::Ssh { .. } | Self::Vitrine { .. })
    }

    /// Whether a workspace on this profile can be drawn by Desktop itself, over the protocol
    /// (`cellix attach --stdio`): here, and over SSH. Vitrine's console is a terminal, and a
    /// custom command may be anything, so those keep the terminal widget.
    pub(crate) fn speaks_wire(&self) -> bool {
        matches!(self, Self::Local { .. } | Self::Ssh { .. })
    }

    /// The CLI's mode and its flags, before the theme and the folder. Over the protocol it's
    /// `attach --stdio [--runtime TOKEN] --theme`, the theme and folder following.
    fn mode<'a>(
        &self,
        identity: Option<&'a str>,
        automatic: bool,
        wire: bool,
    ) -> Option<Vec<&'a str>> {
        let wire = wire && self.speaks_wire();
        Some(match identity {
            Some(token) if valid(token) && token != NO_BROKER && wire => {
                vec!["attach", "--stdio", "--runtime", token, "--theme"]
            }
            Some(token) if valid(token) && token != NO_BROKER => vec!["--desktop-attach", token],
            Some(_) => return None,
            None if automatic => return None,
            None if matches!(self, Self::Vitrine { picker: true, .. }) => vec!["--desktop-pick"],
            None if wire => vec!["attach", "--stdio", "--theme"],
            None => vec!["--desktop"],
        })
    }

    fn shared_args(&self, identity: Option<&str>, automatic: bool) -> Option<Vec<String>> {
        let args = match self {
            Self::Vitrine {
                theme, directory, ..
            } if matches!(theme.as_str(), "dark" | "light" | "auto") => {
                let mut args: Vec<String> = self
                    .mode(identity, automatic, false)?
                    .into_iter()
                    .map(str::to_owned)
                    .collect();
                args.push(theme.clone());
                args.push(directory.clone());
                args
            }
            Self::RemoteShell {
                guest: true,
                directory,
                ..
            } if identity.is_none() => vec!["shell".into(), directory.clone()],
            _ => return None,
        };
        let path = args.last()?;
        if path.trim().is_empty() || path.len() > 4096 || path.chars().any(char::is_control) {
            return None;
        }
        Some(args)
    }

    #[cfg(test)]
    fn command(&self, identity: Option<&str>, automatic: bool) -> Option<Command> {
        self.command_for(identity, automatic, false)
    }

    /// The command for a connection, speaking the protocol where `wire` and the profile can.
    fn command_for(&self, identity: Option<&str>, automatic: bool, wire: bool) -> Option<Command> {
        let mode = self.mode(identity, automatic, wire)?;
        let wire = mode.first() == Some(&"attach");
        let theme_ok = |theme: &str| matches!(theme, "dark" | "light" | "auto");
        match self {
            Self::Shell {
                executable,
                directory,
            } if identity.is_none() => {
                let mut cmd = local_command(executable);
                cmd.current_dir(directory);
                Some(cmd)
            }
            Self::Custom { executable, args } if identity.is_none() => {
                let mut cmd = Command::new(executable);
                cmd.args(args);
                Some(cmd)
            }
            Self::Local {
                executable,
                directory,
                theme,
            } if theme_ok(theme) => {
                // Probe off the UI thread, with stdin reserved for Hello. Paths are
                // arguments, including those with spaces or shell metacharacters.
                let mut cmd = if wire {
                    let mut probe = local_command(std::path::Path::new("/bin/sh"));
                    probe
                        .args(["-c", bootstrap::LOCAL_PROBE, "cellix-desktop"])
                        .arg(executable);
                    probe
                } else {
                    local_command(executable)
                };
                cmd.args(mode).arg(theme).arg(directory);
                #[cfg(test)]
                if let Some(cache) = test_cache::own() {
                    cmd.env("XDG_CACHE_HOME", cache);
                }
                Some(cmd)
            }
            Self::RemoteCommand {
                executable,
                directory,
                theme,
            } if !automatic && executable.is_absolute() && theme_ok(theme) => {
                let mut cmd = Command::new(executable);
                cmd.arg(bootstrap::command(&mode, theme, directory)?);
                Some(cmd)
            }
            Self::RemoteShell {
                alias,
                guest,
                keepalive,
                remote,
                ..
            } if identity.is_none() => bootstrap::transport(
                alias,
                *guest,
                bootstrap::Purpose::Shell {
                    keepalive: *keepalive,
                },
                remote,
            ),
            Self::Ssh {
                keepalive,
                alias,
                directory,
                theme,
            }
            | Self::Vitrine {
                keepalive,
                machine: alias,
                directory,
                theme,
                ..
            } if theme_ok(theme) => {
                let remote = bootstrap::command(&mode, theme, directory)?;
                let purpose = if wire {
                    bootstrap::Purpose::Stream {
                        keepalive: *keepalive,
                        automatic,
                    }
                } else {
                    bootstrap::Purpose::Workspace {
                        keepalive: *keepalive,
                        automatic,
                        attach: identity.is_some(),
                    }
                };
                bootstrap::transport(
                    alias,
                    matches!(self, Self::Vitrine { .. }),
                    purpose,
                    &remote,
                )
            }
            _ => None,
        }
    }
}

const STARTING: &str = "Starting Cellix in the guest shell…";
const BUSY: &[u8] = b"console is already open in another vitrine console";
const NO_BROKER: &str = "00000000000000000000000000000000";
const PREFIX: &[u8] = b"\x1b]777;cellix;1;";

fn valid(token: &str) -> bool {
    token.len() == 32
        && token
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// Only parse the first complete well-formed handshake of a fresh generation.
/// A banner, arbitrary prompt, or process name cannot establish readiness.
#[derive(Debug, PartialEq)]
enum Greeting {
    Ready(String),
    Progress(&'static str),
    Share(String, bool, bool),
    Console,
    Picker,
    Folder(String),
    Cancelled,
}

fn chosen_folder(hex: &[u8]) -> Option<String> {
    if !hex.len().is_multiple_of(2) || hex.len() > 8192 || !hex.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let bytes = hex
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect::<Option<Vec<_>>>()?;
    let path = String::from_utf8(bytes).ok()?;
    if !path.starts_with('/')
        || path.chars().any(char::is_control)
        || (path != "/" && path[1..].split('/').any(|p| matches!(p, "" | "." | "..")))
    {
        return None;
    }
    Some(path)
}

#[derive(Default)]
struct Handshake {
    matched: usize,
    payload: Vec<u8>,
}

impl Handshake {
    fn receive(&mut self, data: &[u8]) -> Option<Result<Greeting, Failure>> {
        for &byte in data {
            if self.matched < PREFIX.len() {
                if byte == PREFIX[self.matched] {
                    self.matched += 1;
                } else {
                    self.matched = usize::from(byte == PREFIX[0]);
                }
            } else if self.payload.last() == Some(&27) {
                self.payload.pop();
                self.matched = match byte {
                    b']' => 2,
                    27 => 1,
                    _ => 0,
                };
                if byte == b'\\' {
                    let payload = std::mem::take(&mut self.payload);
                    match payload.as_slice() {
                        b"picker" => return Some(Ok(Greeting::Picker)),
                        b"cancelled" => return Some(Ok(Greeting::Cancelled)),
                        b"unpublished" => return Some(Err(Failure::Unpublished)),
                        path if path.starts_with(b"folder;") => {
                            return Some(
                                chosen_folder(&path[7..])
                                    .map(Greeting::Folder)
                                    .ok_or(Failure::Unverified),
                            );
                        }
                        b"console" => return Some(Ok(Greeting::Console)),
                        b"checking" => {
                            return Some(Ok(Greeting::Progress("Checking Cellix on the guest…")));
                        }
                        b"downloading" => {
                            return Some(Ok(Greeting::Progress("Downloading Cellix for Linux…")));
                        }
                        b"verifying" => {
                            return Some(Ok(Greeting::Progress("Verifying the Cellix checksum…")));
                        }
                        b"opening" => {
                            return Some(Ok(Greeting::Progress("Opening the workspace…")));
                        }
                        b"architecture" => return Some(Err(Failure::Architecture)),
                        b"download" => return Some(Err(Failure::Download)),
                        b"bootstrap" => return Some(Err(Failure::Bootstrap)),
                        b"server-socket" => return Some(Err(Failure::Socket)),
                        b"disconnected" => return Some(Err(Failure::Disconnected)),
                        b"folder-missing" | b"folder-unavailable" => {
                            return Some(Err(Failure::Folder));
                        }
                        b"startup" => return Some(Err(Failure::Startup)),
                        b"permission" => return Some(Err(Failure::Permission)),
                        b"older-broker" => return Some(Err(Failure::OlderBroker)),
                        b"unsupported" => return Some(Err(Failure::Unsupported)),
                        b"install" => return Some(Err(Failure::Install)),
                        b"integrity" => return Some(Err(Failure::Integrity)),
                        b"missing" => return Some(Err(Failure::Missing)),
                        b"mismatch" => return Some(Err(Failure::Mismatch)),
                        text => {
                            if let Some(bytes) = text
                                .strip_prefix(b"share;")
                                .or_else(|| text.strip_prefix(b"grid;"))
                                .or_else(|| text.strip_prefix(b"grid2;"))
                                && let Ok(token) = std::str::from_utf8(bytes)
                                && valid(token)
                            {
                                // `grid2;` is a helper that also carries ports to the guest's
                                // own loopback (#179); an older one still draws the workspace.
                                return Some(Ok(Greeting::Share(
                                    token.to_owned(),
                                    text.starts_with(b"grid"),
                                    text.starts_with(b"grid2;"),
                                )));
                            }
                            if let Some(bytes) = text.strip_prefix(b"ready;")
                                && let Ok(token) = std::str::from_utf8(bytes)
                                && valid(token)
                            {
                                return Some(Ok(Greeting::Ready(token.to_owned())));
                            }
                        }
                    }
                }
                self.payload.clear();
            } else if self.payload.len() < 8200 {
                self.payload.push(byte);
            } else {
                self.payload.clear();
                self.matched = usize::from(byte == 27);
            }
        }
        None
    }
}

// Prevent a returning VPN from triggering dozens of simultaneous SSH logins.
// A discarded workspace releases its slot even without an explicit disconnect.
static RECOVERING: AtomicUsize = AtomicUsize::new(0);
struct Slot;
impl Slot {
    fn acquire() -> Option<Self> {
        RECOVERING
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < 3).then_some(n + 1)
            })
            .ok()
            .map(|_| Self)
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        RECOVERING.fetch_sub(1, Ordering::Relaxed);
    }
}

/// How long a connection being made goes without a word before it says what it waits for.
pub const LONG_WAIT: Duration = Duration::from_secs(20);

pub struct Recovery {
    pub(super) profile: Profile,
    state: State,
    generation: u64,
    identity: Option<String>,
    handshake: Handshake,
    pub(super) sharing: bool,
    /// Another workspace was on this console before this one came: it did not launch the
    /// console, so what its helper said is not known here (`sharing` is also true for the one
    /// that launched it, once it runs over the helper).
    pub(super) sibling: bool,
    pub(super) occupied: bool,
    pub(super) share_ready: bool,
    pub(super) share_direct: bool,
    /// The helper said it carries ports (`grid2;`): the browser may forward through the console.
    pub(super) share_ports: bool,
    /// This connection typed the console's launch line, and a helper greeted (`Some`) or didn't.
    console_launched: bool,
    helper_greeted: bool,
    pub(super) challenge: Option<String>,
    busy_match: usize,
    pub(super) selected_folder: Option<String>,
    pub(super) cancelled_picker: bool,
    batch_error: Option<Vec<u8>>,
    brokerless: bool,
    retried_identity: bool,
    pub(super) setup: Option<&'static str>,
    /// When the state last changed, for a wait that lasts (`long_wait`).
    since: Instant,
    long_after: Duration,
    /// Connections speak the protocol (`cellix attach --stdio`), for Desktop to draw the
    /// grid itself, where the profile can.
    pub(super) wire: bool,
    legacy: bool,
    online: bool,
    slot: Option<Slot>,
    deadline: Option<Instant>,
    attempt: usize,
    retries: u64,
    disconnects: u64,
    last_healthy: Option<u64>,
    events: VecDeque<String>,
}

fn batch_failure(bytes: &[u8]) -> Failure {
    let line = std::str::from_utf8(bytes).unwrap_or_default().trim_end();
    if line.contains("Host key verification failed")
        || line.contains("REMOTE HOST IDENTIFICATION HAS CHANGED")
    {
        Failure::HostKey
    } else if line.contains("Permission denied") {
        Failure::Authentication
    } else if !line.chars().any(char::is_control)
        && (line.starts_with("ssh: connect to host ")
            || line.starts_with("ssh: Could not resolve hostname "))
        && [
            ": Operation timed out",
            ": Connection timed out",
            ": No route to host",
            ": Network is unreachable",
            ": Connection refused",
            ": Temporary failure in name resolution",
            ": nodename nor servname provided, or not known",
            ": Network is down",
            ": Connection reset by peer",
            ": Host is down",
        ]
        .iter()
        .any(|message| line.ends_with(message))
    {
        Failure::Network
    } else {
        Failure::Unverified
    }
}

fn timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Recovery {
    pub fn new(profile: Profile, identity: Option<String>) -> Self {
        Self {
            profile,
            state: State::Disconnected,
            generation: 0,
            identity,
            handshake: Handshake::default(),
            sharing: false,
            sibling: false,
            occupied: false,
            share_ready: false,
            console_launched: false,
            helper_greeted: false,
            share_direct: false,
            share_ports: false,
            challenge: None,
            busy_match: 0,
            selected_folder: None,
            cancelled_picker: false,
            batch_error: None,
            brokerless: false,
            retried_identity: false,
            setup: None,
            since: Instant::now(),
            long_after: LONG_WAIT,
            wire: false,
            legacy: false,
            online: true,
            slot: None,
            deadline: None,
            attempt: 0,
            retries: 0,
            disconnects: 0,
            last_healthy: None,
            events: VecDeque::new(),
        }
    }

    pub fn state(&self) -> State {
        self.state
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn saved_identity(&self) -> Option<&str> {
        self.identity().or(self.brokerless.then_some(NO_BROKER))
    }

    pub fn identity(&self) -> Option<&str> {
        self.identity.as_deref()
    }

    /// The folder this connects to, as its server named it once it was welcomed: the physical
    /// folder, which a link in the bookmark's spelling may no longer lead to.
    pub fn connected_folder(&self) -> Option<String> {
        match &self.profile {
            Profile::Local { directory, .. } => Some(directory.display().to_string()),
            Profile::Ssh { directory, .. } => Some(directory.clone()),
            _ => None,
        }
    }

    /// How long the state has lasted.
    pub fn waited(&self) -> Duration {
        self.since.elapsed()
    }

    /// Where a connection being made has gone past `LONG_WAIT`, a line saying whom it waits
    /// for, with the seconds counted in tens so it doesn't change every frame. Beside it the
    /// pane offers Cancel; the connection goes on trying and opens when the answer comes.
    pub fn long_wait(&self, waited: Duration) -> Option<String> {
        if waited < self.long_after || !matches!(self.state, State::Connecting | State::Reattaching)
        {
            return None;
        }
        let whom = match &self.profile {
            Profile::Vitrine { machine, .. } => format!("Cellix on {machine}"),
            _ => "The other end".to_owned(),
        };
        Some(format!(
            "{whom} hasn't answered for {} s. It may still be starting.",
            waited.as_secs() / 10 * 10
        ))
    }

    /// A connection that has been waiting for `waited` already (scenes).
    #[cfg(all(feature = "visual", unix))]
    pub(super) fn pretend_waited(&mut self, waited: Duration) {
        self.since = Instant::now() - waited;
    }

    /// A shorter wait than `LONG_WAIT` for a test to see it (tests).
    #[cfg(all(test, feature = "cli-smoke"))]
    pub(super) fn long_after(&mut self, after: Duration) {
        self.long_after = after;
    }

    pub fn label(&self) -> String {
        if self.state == State::Retrying
            && let Some(deadline) = self.deadline
        {
            let seconds = deadline.saturating_duration_since(Instant::now()).as_secs() + 1;
            return format!("Connection lost · retry in {seconds}s");
        }
        if self.ssh_server_stopped() {
            return "Workspace server stopped".into();
        }
        self.state.label().to_owned()
    }

    /// Seconds until the next automatic attempt, while one is waiting.
    pub fn retry_in(&self) -> Option<u64> {
        (self.state == State::Retrying).then(|| {
            self.deadline.map_or(0, |deadline| {
                deadline.saturating_duration_since(Instant::now()).as_secs() + 1
            })
        })
    }

    /// The connection goes to another machine, so it can take a while to
    /// make, or remake, before anything comes back.
    pub fn remote(&self) -> bool {
        matches!(
            self.profile,
            Profile::Ssh { .. }
                | Profile::Vitrine { .. }
                | Profile::RemoteCommand { .. }
                | Profile::RemoteShell { .. }
        )
    }

    pub(super) fn console_target(&self) -> Option<&str> {
        match &self.profile {
            Profile::Vitrine { machine, .. } if self.identity.is_none() => Some(machine),
            Profile::RemoteShell {
                alias, guest: true, ..
            } => Some(alias),
            _ => None,
        }
    }

    pub(super) fn picker(&self) -> bool {
        matches!(self.profile, Profile::Vitrine { picker: true, .. })
    }

    pub fn input_enabled(&self) -> bool {
        matches!(
            self.state,
            State::Connected | State::Restored | State::Picking
        )
    }

    /// The new login surface may accept interactive input. The prior
    /// workspace stays frozen and receives no paste or queued keystrokes.
    pub fn allows_authentication(&self) -> bool {
        matches!(self.state, State::Manual | State::Console)
            || (!self.sharing
                && self.slot.is_none()
                && (self.profile.ssh() || matches!(self.profile, Profile::RemoteCommand { .. }))
                && matches!(self.state, State::Connecting | State::Reattaching))
    }

    pub fn diagnostics(&self) -> String {
        let healthy = self
            .last_healthy
            .map_or_else(|| "unknown".to_owned(), |t| t.to_string());
        format!(
            "disconnects={} retries={} last_healthy_unix={healthy}\n{}",
            self.disconnects,
            self.retries,
            self.events.iter().cloned().collect::<Vec<_>>().join("\n")
        )
    }

    fn record(&mut self, category: &'static str) {
        if self.events.len() >= 64 {
            self.events.pop_front();
        }
        self.events.push_back(format!(
            "{} generation={} {category}",
            timestamp(),
            self.generation
        ));
    }

    fn transition(&mut self, state: State) {
        if self.state != state {
            self.since = Instant::now();
        }
        self.state = state;
        self.record(state.label());
    }

    fn running(&self) -> bool {
        matches!(
            self.state,
            State::Connecting
                | State::Reattaching
                | State::Manual
                | State::Console
                | State::Picking
                | State::Connected
                | State::Restored
        )
    }

    pub fn connect(&mut self) -> Option<Action> {
        if self.state != State::Disconnected {
            return None;
        }
        self.start(false)
    }

    pub(super) fn ssh_server_stopped(&self) -> bool {
        matches!(self.profile, Profile::Ssh { .. })
            && self.identity.is_some()
            && matches!(
                self.state,
                State::Blocked(Failure::Missing | Failure::Mismatch)
            )
            && self.can_reopen_folder()
    }

    pub(super) fn offer_identity_retry(&self) -> bool {
        self.ssh_server_stopped() && !self.retried_identity
    }

    // A retry keeps a real identity. Only an explicit Reopen folder may
    // set it aside after a remote server refused it.
    pub fn can_reopen_folder(&self) -> bool {
        matches!(
            self.state,
            State::Blocked(
                Failure::Missing
                    | Failure::Mismatch
                    | Failure::LegacyLaunch
                    | Failure::CommandUnavailable
            )
        ) && match &self.profile {
            Profile::Local { directory, .. } => directory.is_dir(),
            Profile::Ssh { directory, .. }
            | Profile::Vitrine {
                directory,
                picker: false,
                ..
            } => !directory.trim().is_empty(),
            _ => false,
        }
    }

    /// The server stepped down for another, as `cellix server restart` or an update asks: its
    /// successor is a new server, joined at once without the old identity, which it hasn't.
    pub(super) fn follow_restart(&mut self, generation: u64) -> Option<Action> {
        if generation != self.generation || !self.running() {
            return None;
        }
        self.record("its server restarted");
        self.identity = None;
        self.brokerless = false;
        self.transition(State::Retrying);
        // As Reopen opens the folder: an automatic start reattaches only to an identity.
        self.start(false)
    }

    /// The view couldn't read its server's state, twice: it connects to the same server
    /// again, and offers frames only.
    pub(super) fn reattach(&mut self, generation: u64) -> Option<Action> {
        if generation != self.generation || !self.running() {
            return None;
        }
        self.record("its state couldn't be read, so it's drawn from frames");
        self.transition(State::Retrying);
        self.start(false)
    }

    /// Its server was ended by force, at the person's word, after it stopped answering: no
    /// goodbye came, so the workspace asked again for the server it had and was refused, or
    /// found its session ended. It joins the folder's new server instead, without the old
    /// identity, as after a restart (#116).
    pub(super) fn join_new_server(&mut self) -> Option<Action> {
        if !matches!(self.state, State::Blocked(_)) {
            return None;
        }
        self.record("its server was ended by force");
        self.identity = None;
        self.brokerless = false;
        self.transition(State::Retrying);
        self.start(false)
    }

    pub fn reopen_folder(&mut self) -> Option<Action> {
        if !self.can_reopen_folder() {
            return None;
        }
        self.identity = None;
        self.brokerless = false;
        self.start(false)
    }

    /// On launch only, the stdio bridge can reach a kept folder whose
    /// idle server has already gone. A live server refusing the identity
    /// has already blocked this generation. Never bypass that refusal.
    pub(super) fn restore_expired_ssh(
        &mut self,
        generation: u64,
        status: i32,
        stderr: &str,
    ) -> Option<Action> {
        if self.generation != generation
            || self.state != State::Reattaching
            || !self.wire
            || status != 78
            || !stderr.contains("\x1b]777;cellix;1;mismatch\x1b\\")
            || !matches!(&self.profile, Profile::Ssh {directory, ..}
                if !directory.trim().is_empty() && !directory.chars().any(char::is_control))
        {
            return None;
        }
        self.exited(generation, Failure::Mismatch);
        self.identity = None;
        self.start(false)
    }

    /// Only the pre-handshake probe can switch transports. Preserve the folder,
    /// requested runtime and noninteractive policy when retrying in the PTY.
    pub(super) fn terminal_fallback(&mut self, generation: u64) -> Option<Action> {
        if self.generation != generation || !self.wire || !self.running() || self.input_enabled() {
            return None;
        }
        let automatic = self.batch_error.is_some();
        let command = self.profile.legacy(self.identity(), automatic)?;
        self.legacy = true;
        self.wire = false;
        self.generation += 1;
        Some(Action::Launch {
            generation: self.generation,
            command,
        })
    }

    pub fn retry(&mut self) -> Option<Action> {
        // One explicit check of the pin. After another refusal leave the
        // folder action in view instead of offering the same loop again.
        self.retried_identity = self.ssh_server_stopped();
        if self.came_over_a_console() {
            self.record("it goes back through the console");
            self.identity = None;
            self.brokerless = false;
        }
        self.start(false)
    }

    /// This workspace was opened by a line typed on its guest's console, and nothing else of
    /// the guest's is up. A console can't be asked for a server by its identity, which needs a
    /// way to run commands: Retry said so, and a workspace that had dropped couldn't be brought
    /// back with it (0.42.1). The folder's own running server is joined, as at launch.
    fn came_over_a_console(&self) -> bool {
        !self.sharing
            && matches!(&self.profile, Profile::Vitrine { picker: false, directory, .. }
                if !directory.trim().is_empty())
            && (self.console_launched || self.state == State::Blocked(Failure::CommandUnavailable))
    }

    pub fn disconnect(&mut self) -> Option<Action> {
        let cancel = self.running().then_some(Action::Cancel {
            generation: self.generation,
        });
        self.batch_error = None;
        self.slot = None;
        self.deadline = None;
        self.attempt = 0;
        self.transition(State::Disconnected);
        cancel
    }

    fn start(&mut self, automatic: bool) -> Option<Action> {
        if self.running() {
            return None;
        }
        self.deadline = None;
        // A brokerless greeting was a successful open with no runtime
        // to pin. An explicit retry opens that very folder again.
        if self.profile.ssh() && !self.online {
            self.transition(State::WaitingForNetwork);
            return None;
        }
        let generation = self.generation + 1;
        let action = if self.sharing {
            self.profile
                .shared_args(self.identity(), automatic)
                .map(|args| Action::Share { generation, args })
        } else {
            let command = if self.legacy {
                self.profile.legacy(self.identity(), automatic)
            } else {
                self.profile
                    .command_for(self.identity(), automatic, self.wire)
            };
            command.map(|command| Action::Launch {
                generation,
                command,
            })
        };
        let Some(action) = action else {
            self.transition(State::Blocked(Failure::InvalidProfile));
            return None;
        };
        if automatic {
            self.slot = Slot::acquire();
            if self.slot.is_none() {
                self.schedule(Duration::from_secs(1));
                return None;
            }
            self.retries += 1;
        }
        self.generation = generation;
        self.busy_match = 0;
        self.occupied = false;
        self.share_ready = false;
        self.console_launched = false;
        self.helper_greeted = false;
        self.setup = None;
        self.challenge = None;
        if !self.sharing
            && matches!(self.profile, Profile::Vitrine { .. })
            && self.identity.is_none()
        {
            let mut random = [0; 16];
            if getrandom::fill(&mut random).is_ok() {
                self.challenge = Some(format!("{:032x}", u128::from_le_bytes(random)));
            }
        }
        self.handshake = Handshake::default();
        self.batch_error = automatic.then(Vec::new);
        self.transition(match self.profile {
            Profile::Shell { .. } | Profile::RemoteShell { .. } => State::Connected,
            Profile::Custom { .. } => State::Manual,
            _ if self.identity.is_some() => State::Reattaching,
            _ => State::Connecting,
        });
        // Never time out interactive MFA. Bound unattended SSH and local
        // launches in case an older CLI doesn't implement the handshake.
        if !self.input_enabled() && (self.sharing || !self.allows_authentication()) {
            let seconds = if automatic { 150 } else { 60 };
            self.deadline = Some(Instant::now() + Duration::from_secs(seconds));
        }
        Some(action)
    }

    pub(super) fn console_stream(&mut self) -> u64 {
        self.generation += 1;
        self.wire = true;
        self.transition(State::Reattaching);
        self.deadline = Some(Instant::now() + Duration::from_secs(60));
        self.generation
    }

    /// Why a Vitrine workspace that is up can't open pages in Desktop's browser, when Desktop
    /// itself knows (#179). A console whose launch line found no python3 runs one Cellix on the
    /// terminal with no helper under it, and a helper that doesn't carry ports can't forward.
    /// A workspace rejoined without a launch says nothing: it isn't known.
    pub fn pages_blocked(&self) -> Option<String> {
        let Profile::Vitrine { machine, .. } = &self.profile else {
            return None;
        };
        if !self.console_launched || self.identity.is_none() || self.sibling {
            return None;
        }
        if !self.helper_greeted {
            return Some(format!(
                "{machine} has no python3, so its console can't carry pages for Desktop's browser. Install python3 there and reconnect."
            ));
        }
        (!self.share_ports).then(|| {
            format!(
                "Cellix on {machine} is older than the console needs to carry pages for Desktop's browser. Update it there and reconnect."
            )
        })
    }

    /// A console whose launch line ran and whose workspace came up with no helper under it, as
    /// a guest with no python3 does (tests).
    #[cfg(test)]
    pub(super) fn console_came_up_without_a_helper(&mut self, identity: &str) {
        self.console_launched = true;
        self.helper_greeted = false;
        self.identity = Some(identity.into());
    }

    /// The flags a console launch passes through, for a test that sat too long.
    #[cfg(all(test, feature = "cli-smoke"))]
    pub(super) fn stall_words(&self) -> String {
        format!(
            "launch line sent={} helper greeted={} carries ports={} identity={} sharing={}",
            self.console_launched,
            self.helper_greeted,
            self.share_ports,
            self.identity.is_some(),
            self.sharing,
        )
    }

    pub fn console_launch(&mut self) -> Option<Vec<u8>> {
        let Profile::Vitrine {
            theme, directory, ..
        } = &self.profile
        else {
            return None;
        };
        if self.state != State::Console || self.identity.is_some() {
            return None;
        }
        let challenge = self.challenge.as_deref()?;
        let mut line =
            bootstrap::console_line(theme, directory, self.picker(), challenge)?.into_bytes();
        line.push(b'\r');
        self.handshake = Handshake::default();
        self.console_launched = true;
        self.transition(State::Connecting);
        self.setup = Some(STARTING);
        self.record(STARTING);
        self.deadline = Some(Instant::now() + Duration::from_secs(12));
        Some(line)
    }

    pub(super) fn setup_failed(&mut self) -> Option<Action> {
        self.fail(Failure::Bootstrap, true)
    }

    pub fn confirm_custom(&mut self) {
        if self.state == State::Manual {
            self.transition(State::Connected);
        }
    }

    pub fn received(&mut self, generation: u64, bytes: &[u8]) -> Option<Action> {
        if generation != self.generation {
            return None;
        }
        // Vitrine writes this before opening the console. Match only a fixed
        // diagnostic, even across reads. Never buffer a user's login text.
        if !self.sharing && self.console_target().is_some() && self.busy_match < BUSY.len() {
            for &b in bytes {
                if b == BUSY[self.busy_match] {
                    self.busy_match += 1;
                    if self.busy_match == BUSY.len() {
                        break;
                    }
                } else {
                    self.busy_match = usize::from(b == BUSY[0]);
                }
            }
        }
        if matches!(
            self.state,
            State::Connecting | State::Picking | State::Reattaching
        ) {
            // A folder choice and the new broker greeting can share a PTY read.
            for chunk in bytes.split_inclusive(|&byte| byte == b'\\') {
                if let Some(action) = self.receive_chunk(chunk) {
                    return Some(action);
                }
            }
            return None;
        }
        self.receive_chunk(bytes)
    }

    fn receive_chunk(&mut self, bytes: &[u8]) -> Option<Action> {
        if matches!(self.state, State::Connected | State::Restored) {
            self.last_healthy = Some(timestamp());
            return None;
        }
        if !matches!(
            self.state,
            State::Connecting | State::Reattaching | State::Picking
        ) {
            return None;
        }
        // An unattended OpenSSH job can give one short diagnostic before
        // exiting. Never collect interactive prompts or include text in reports.
        if let Some(line) = &mut self.batch_error {
            if bytes.len() <= 512 - line.len() && !bytes.contains(&27) {
                line.extend_from_slice(bytes);
            } else {
                self.batch_error = None;
            }
        }
        let token = match self.handshake.receive(bytes)? {
            Ok(Greeting::Progress(stage)) => {
                self.setup = Some(stage);
                self.record(stage);
                self.deadline = Some(Instant::now() + Duration::from_secs(150));
                return None;
            }
            Ok(Greeting::Share(token, direct, ports))
                if self.state == State::Connecting && self.challenge.as_ref() == Some(&token) =>
            {
                self.challenge = None;
                self.helper_greeted = true;
                self.share_ready = true;
                self.share_direct = direct;
                self.share_ports = ports;
                return None;
            }
            Ok(Greeting::Picker) if self.picker() && self.state == State::Connecting => {
                self.deadline = None;
                self.transition(State::Picking);
                return None;
            }
            Ok(Greeting::Folder(path)) if self.state == State::Picking => {
                let Profile::Vitrine {
                    picker, directory, ..
                } = &mut self.profile
                else {
                    return self.fail(Failure::Unverified, true);
                };
                *picker = false;
                directory.clone_from(&path);
                self.selected_folder = Some(path);
                self.deadline = Some(Instant::now() + Duration::from_secs(60));
                self.transition(State::Connecting);
                return None;
            }
            Ok(Greeting::Cancelled) if self.state == State::Picking => {
                self.cancelled_picker = true;
                return self.disconnect();
            }
            Ok(Greeting::Ready(token)) if !self.picker() && !self.wire => token,
            Ok(Greeting::Console)
                if matches!(self.profile, Profile::Vitrine { .. })
                    && self.state == State::Connecting
                    && self.identity.is_none()
                    && self.slot.is_none() =>
            {
                self.transition(State::Console);
                return None;
            }
            Ok(_) => return self.fail(Failure::Unverified, true),
            Err(Failure::Missing) if self.identity.is_none() => {
                // Older versions used "missing" for every I/O error.
                let why = if self.wire {
                    Failure::Folder
                } else {
                    Failure::LegacyLaunch
                };
                return self.fail(why, true);
            }
            Err(reason) => return self.fail(reason, true),
        };
        self.accept(token)
    }

    /// The server of a link drawn over the protocol said who it is (`Welcome`): as a
    /// terminal's ready handshake, for this generation only.
    pub fn welcomed(&mut self, generation: u64, runtime: &str, folder: &str) -> Option<Action> {
        if generation != self.generation
            || !matches!(self.state, State::Connecting | State::Reattaching)
        {
            return None;
        }
        if !valid(runtime) {
            return self.fail(Failure::Unverified, true);
        }
        let action = self.accept(runtime.to_owned());
        // A live server names its physical workspace. Keep that route for
        // this identity even if the link named on the row goes away.
        if self.input_enabled()
            && self.identity().is_some()
            && folder.len() <= 4096
            && !folder.chars().any(char::is_control)
        {
            match &mut self.profile {
                // A local bridge cannot redirect the next launch to a different
                // project. Only use a spelling this Mac resolves to the same folder.
                Profile::Local { directory, .. }
                    if directory.as_path() != std::path::Path::new(folder)
                        && directory
                            .canonicalize()
                            .is_ok_and(|path| path == std::path::Path::new(folder)) =>
                {
                    *directory = folder.into()
                }
                Profile::Ssh { directory, .. } if folder.starts_with('/') => {
                    *directory = folder.into()
                }
                _ => {}
            }
        }
        action
    }

    /// The server of a link drawn over the protocol wouldn't talk: another server's identity
    /// was asked for, or it speaks another major of the protocol.
    pub fn refused(&mut self, generation: u64, wrong_runtime: bool) -> Option<Action> {
        if generation != self.generation || !self.running() {
            return None;
        }
        let reason = if wrong_runtime {
            Failure::Mismatch
        } else {
            Failure::Unsupported
        };
        self.fail(reason, true)
    }

    /// Takes the identity a connection's server gave and lets input through.
    fn accept(&mut self, token: String) -> Option<Action> {
        if self.identity().is_some_and(|expected| expected != token) {
            return self.fail(Failure::Mismatch, true);
        }
        self.retried_identity = false;
        let restored = self.identity.is_some();
        self.batch_error = None;
        self.slot = None;
        self.deadline = None;
        self.setup = None;
        self.brokerless = token == NO_BROKER;
        self.identity = (!self.brokerless).then_some(token);
        self.attempt = 0;
        self.last_healthy = Some(timestamp());
        self.transition(if restored {
            State::Restored
        } else {
            State::Connected
        });
        None
    }

    fn retryable_stream(&self) -> bool {
        self.wire
            && matches!(self.profile, Profile::Ssh { .. })
            && self.identity.is_some()
            && (self.input_enabled() || self.slot.is_some())
    }

    /// 255 alone cannot distinguish authentication, policy and network errors.
    /// An isolated SSH diagnostic can narrow an unattended failure, but
    /// terminal output alone must never authenticate a host or enable input.
    pub fn terminated(&mut self, generation: u64, status: i32) -> Option<Action> {
        // The CLI reports a lost broker with exit 78 after its ready
        // handshake. The original process may have gone with its terminal.
        let reason =
            if (self.busy_match == BUSY.len() && status != 0) || (self.occupied && status == 69) {
                Failure::ConsoleBusy
            } else if status == 69
                && self.identity.is_some()
                && matches!(self.profile, Profile::Vitrine { .. })
            {
                Failure::CommandUnavailable
            } else if status == 78
                && self.identity.is_some()
                && (self.input_enabled() || self.wire)
                && matches!(self.profile, Profile::Local { .. })
            {
                // Over the protocol the bridge says so before any Welcome as well: the
                // folder's server or the identity asked for is gone.
                Failure::Missing
            } else if status == 75 && self.wire {
                // The bridge was refused for the protocol's version.
                Failure::Unsupported
            } else if status == 0 {
                Failure::Ended
            } else if status < 0 && self.retryable_stream() {
                // ssh can die by signal, including when its pipe closed
                // but the child never delivered an exit status.
                Failure::Network
            } else if status == 255 && self.profile.ssh() {
                if self.input_enabled() {
                    Failure::Network
                } else {
                    let reason = self
                        .batch_error
                        .as_deref()
                        .map(batch_failure)
                        .unwrap_or(Failure::Unverified);
                    if !self.online && reason == Failure::Unverified {
                        Failure::Network
                    } else {
                        reason
                    }
                }
            } else {
                Failure::Unverified
            };
        self.exited(generation, reason)
    }

    pub fn exited(&mut self, generation: u64, reason: Failure) -> Option<Action> {
        if !self.running() || generation != self.generation {
            return None;
        }
        self.fail(reason, false)
    }

    fn fail(&mut self, reason: Failure, cancel: bool) -> Option<Action> {
        if self.input_enabled() {
            self.disconnects += 1;
        }
        self.batch_error = None;
        self.slot = None;
        self.deadline = None;
        if reason != Failure::Network || !self.profile.ssh() || self.identity.is_none() {
            self.transition(State::Blocked(reason));
        } else if !self.online {
            self.transition(State::WaitingForNetwork);
        } else {
            let backoff = [1, 2, 4, 8, 15, 30];
            let seconds = backoff[self.attempt];
            self.attempt = (self.attempt + 1).min(backoff.len() - 1);
            let ns = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .subsec_nanos();
            let jitter = 800 + u64::from(ns % 401);
            self.schedule(Duration::from_millis((seconds * jitter).min(30_000)));
        }
        cancel.then_some(Action::Cancel {
            generation: self.generation,
        })
    }

    fn schedule(&mut self, delay: Duration) {
        self.deadline = Some(Instant::now() + delay);
        self.transition(State::Retrying);
    }

    pub fn tick(&mut self) -> Option<Action> {
        self.tick_at(Instant::now())
    }

    fn tick_at(&mut self, now: Instant) -> Option<Action> {
        if now < self.deadline? {
            return None;
        }
        if self.state == State::Retrying {
            self.start(true)
        } else if self.retryable_stream() {
            // The unattended attempt's deadline can elapse during a sleep
            // or an outage. Cancel this generation and retain the runtime.
            self.fail(Failure::Network, true)
        } else if self.setup == Some(STARTING) {
            self.setup_failed()
        } else {
            self.fail(Failure::Unverified, true)
        }
    }

    /// Path changes are hints. OpenSSH's keepalives determine whether an
    /// established session has actually stopped responding.
    pub fn network(&mut self, online: bool) -> Option<Action> {
        if !self.profile.ssh() || online == self.online {
            return None;
        }
        self.online = online;
        self.record(if online { "online" } else { "offline" });
        if online && self.state == State::WaitingForNetwork {
            return self.start(self.identity.is_some());
        }
        if !online && self.state == State::Retrying {
            self.deadline = None;
            self.transition(State::WaitingForNetwork);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn a_connection_that_goes_20_seconds_without_an_answer_says_what_it_waits_for() {
        let mut r = Recovery::new(
            Profile::Vitrine {
                picker: false,
                machine: "Linux".into(),
                keepalive: 15,
                directory: "~".into(),
                theme: "dark".into(),
            },
            None,
        );
        let (g, _) = launch(r.connect());
        assert_eq!(r.state(), State::Connecting);
        assert!(r.long_wait(Duration::from_secs(19)).is_none(), "not yet");
        let said = r.long_wait(Duration::from_secs(27)).expect("said");
        assert_eq!(
            said,
            "Cellix on Linux hasn't answered for 20 s. It may still be starting."
        );
        // Connected, it says nothing.
        r.received(g, &osc("console"));
        r.state = State::Connected;
        assert!(r.long_wait(Duration::from_secs(300)).is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_local_launch_preserves_configured_tools_and_adds_user_and_brew_bins() {
        use std::{ffi::OsStr, path::Path};
        let path = local_path(
            Some(OsStr::new("/chosen/tools:/usr/bin::.:/opt/homebrew/bin")),
            None,
            Some(Path::new("/Users/Local User")),
        );
        let dirs: Vec<_> = std::env::split_paths(&path).collect();
        assert_eq!(dirs[0], Path::new("/chosen/tools"));
        assert!(dirs.iter().all(|dir| dir.is_absolute()));
        for bin in [
            "/Users/Local User/.local/bin",
            "/opt/homebrew/bin",
            "/usr/local/bin",
        ] {
            assert_eq!(
                dirs.iter()
                    .filter(|d| d.as_path() == Path::new(bin))
                    .count(),
                1
            );
        }
        let paths = local_path(None, None, Some(Path::new("/Users/invalid:name")));
        let mut paths = std::env::split_paths(&paths);
        assert!(paths.any(|d| d == Path::new("/usr/bin")));
        assert!(!paths.any(|d| d.starts_with("/Users")));
        let remote = ssh().command(None, false).unwrap();
        assert!(!remote.get_envs().any(|(name, _)| name == "PATH"));
    }

    /// Desktop opened from the Dock has launchd's PATH. Its local client runs with what the
    /// person's login shell has instead, and finds an agent installed where only that is:
    /// asked of a login shell of the test's own, whose startup files put a stand-in Claude
    /// Code on PATH, as nvm does (0.36.0 found no agents where the terminal ran both). One
    /// that never answers leaves the guesses, and the client is told it wasn't read.
    #[test]
    #[cfg_attr(
        not(target_os = "macos"),
        ignore = "Desktop asks the login shell on macOS"
    )]
    fn the_local_client_runs_with_the_login_shells_path() {
        #[cfg(target_os = "macos")]
        local_client_runs_with_the_login_shells_path();
    }

    #[cfg(target_os = "macos")]
    fn local_client_runs_with_the_login_shells_path() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().canonicalize().unwrap();
        let home = dir.join("home");
        let project = dir.join("project");
        let agents = dir.join("nvm/versions/node/v22.3.0/bin");
        for folder in [&home, &project, &agents] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let write = |path: &std::path::Path, text: &str| {
            std::fs::write(path, text).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        // Started from the Dock, with launchd's PATH: not the runner's own, whose folders
        // beyond the system's come first, and with a real `claude` in ~/.local/bin found that
        // instead (22 December 2026, #186). And a name no machine has, in case.
        const LAUNCHD: &str = "/usr/bin:/bin:/usr/sbin:/sbin";
        TEST_INHERITED_PATH.with(|said| *said.borrow_mut() = Some(LAUNCHD.into()));
        write(
            &agents.join("cellix-test-claude"),
            "#!/bin/sh\necho stand-in\n",
        );
        let shell = dir.join("login-shell");
        write(
            &shell,
            &format!(
                "#!/bin/sh\necho 'Welcome back!'\npwd > '{d}/asked-from'\n\
                 PATH='{a}':\"$PATH\"; export PATH\nfor last; do :; done\nexec /bin/sh -c \"$last\"\n",
                d = dir.display(),
                a = agents.display()
            ),
        );
        // The client: what it finds as that agent, and what it was told of the shell's PATH.
        let client = dir.join("cellix");
        write(
            &client,
            "#!/bin/sh\ncommand -v cellix-test-claude > \"$3/found\"\nprintf %s \"$CELLIX_SHELL_PATH\" > \"$3/said\"\nprintf %s \"$PATH\" > \"$3/path\"\n",
        );
        let local = Profile::Local {
            executable: client,
            directory: project.clone(),
            theme: "dark".into(),
        };
        let run = |asked: ShellPath| {
            TEST_SHELL_PATH.with(|said| *said.borrow_mut() = Some(asked));
            let _ = std::fs::remove_file(project.join("found"));
            let status = local.command(None, false).unwrap().status().unwrap();
            let read = |name: &str| std::fs::read_to_string(project.join(name)).unwrap_or_default();
            (status, read("found"), read("said"), read("path"))
        };

        let asked = ShellPath::ask(&shell, Some(&home), crate::shell_path::WAIT);
        assert_eq!(asked.said, "read");
        assert_eq!(
            std::fs::read_to_string(dir.join("asked-from"))
                .unwrap()
                .trim(),
            home.display().to_string(),
            "asked from the home folder, not a project"
        );
        let (status, found, said, path) = run(asked);
        assert!(status.success());
        assert_eq!(
            found.trim(),
            agents.join("cellix-test-claude").display().to_string()
        );
        assert_eq!(said, "read");
        // launchd's folders are all the system's, so the shell's come first.
        assert!(
            path.starts_with(&format!("{}:", agents.display())),
            "{path}"
        );

        // A failed probe must still let the client start a tool installed by fnm.
        let fnm =
            home.join("Library/Application Support/fnm/node-versions/v22.5.0/installation/bin");
        std::fs::create_dir_all(&fnm).unwrap();
        write(&fnm.join("cellix-test-agent"), "#!/bin/sh\necho fnm\n");
        let output = Command::new("cellix-test-agent")
            .env(
                "PATH",
                local_path(Some("/usr/bin:/bin".as_ref()), None, Some(&home)),
            )
            .output()
            .unwrap();
        assert_eq!(output.stdout, b"fnm\n");

        // A shell that never answers: the client still starts, with the guesses, told so.
        let hung = dir.join("hung-shell");
        write(&hung, "#!/bin/sh\nsleep 60 &\nexec sleep 60\n");
        let began = Instant::now();
        let asked = ShellPath::ask(&hung, Some(&home), Duration::from_millis(500));
        assert!(began.elapsed() < Duration::from_secs(4));
        assert!(asked.path.is_none());
        let (status, found, said, path) = run(asked);
        assert!(status.success());
        // With no shell's, what Desktop started with, then the guesses.
        assert!(
            path == LAUNCHD || path.starts_with(&format!("{LAUNCHD}:")),
            "{path}"
        );
        assert_ne!(
            found.trim(),
            agents.join("cellix-test-claude").display().to_string()
        );
        assert!(
            said.starts_with("failed: ") && said.contains("didn't answer"),
            "{said}"
        );
    }

    fn ssh() -> Profile {
        Profile::Ssh {
            alias: "work".into(),
            keepalive: 15,
            directory: "~/My 'project' $(echo bad)".into(),
            theme: "auto".into(),
        }
    }

    fn osc(message: &str) -> Vec<u8> {
        format!("\x1b]777;cellix;1;{message}\x1b\\").into_bytes()
    }
    fn ready() -> Vec<u8> {
        osc(&format!("ready;{TOKEN}"))
    }

    fn launch(action: Option<Action>) -> (u64, Command) {
        let Some(Action::Launch {
            generation,
            command,
        }) = action
        else {
            panic!("expected launch")
        };
        (generation, command)
    }

    /// A server that stepped down for another over SSH is followed at once to the folder's
    /// new server: the command names the folder it was in, and not the old identity (#116).
    #[test]
    fn a_restarted_ssh_server_is_followed_without_its_old_identity() {
        let mut r = Recovery::new(ssh(), None);
        r.wire = true;
        let (first, _) = launch(r.connect());
        r.welcomed(first, TOKEN, "/physical");
        let (next, command) = launch(r.follow_restart(first));
        assert_ne!(next, first);
        let script = command.get_args().last().unwrap().to_string_lossy();
        assert!(!script.contains(TOKEN), "{script}");
        // The folder the server named when it welcomed this window.
        assert!(script.contains("/physical"), "{script}");
        assert!(r.follow_restart(first).is_none(), "an old generation");
    }

    #[test]
    fn a_sleep_during_ssh_retry_preserves_the_pinned_runtime() {
        let mut r = Recovery::new(ssh(), None);
        r.wire = true;
        let (first, _) = launch(r.connect());
        r.welcomed(first, TOKEN, "/physical");
        r.terminated(first, 255);
        let (second, _) = launch(r.tick_at(r.deadline.unwrap()));
        r.received(second, b"ssh: Could not resolve hostname work: nodename nor servname provided, or not known\r\n");
        r.terminated(second, 255);
        assert_eq!(r.state(), State::Retrying);
        let (stalled, _) = launch(r.tick_at(r.deadline.unwrap()));
        r.network(false);
        let wake = r.deadline.unwrap() + Duration::from_secs(3600);
        assert!(
            matches!(r.tick_at(wake), Some(Action::Cancel { generation }) if generation == stalled)
        );
        assert_eq!(r.state(), State::WaitingForNetwork);
        let (new, command) = launch(r.network(true));
        let script = command.get_args().last().unwrap().to_string_lossy();
        assert!(script.contains("/physical") && script.contains(TOKEN));
        r.welcomed(stalled, TOKEN, "/stale");
        assert!(!r.input_enabled());
        r.welcomed(new, TOKEN, "/physical");
        assert_eq!(r.state(), State::Restored);
        r.terminated(new, 255);
        let (denied, _) = launch(r.tick_at(r.deadline.unwrap()));
        r.received(denied, b"Host key verification failed.\r\n");
        r.terminated(denied, 255);
        assert_eq!(r.state(), State::Blocked(Failure::HostKey));
    }

    #[test]
    fn a_saved_ssh_folder_keeps_its_spelling_when_the_old_bridge_reports_it_expired() {
        for directory in ["~", "~/my project", "worktree", "alias/child", "/srv/link"] {
            let mut profile = ssh();
            let Profile::Ssh {
                directory: route, ..
            } = &mut profile
            else {
                unreachable!()
            };
            *route = directory.to_string();
            let mut r = Recovery::new(profile, Some(TOKEN.into()));
            r.wire = true;
            let (g, _) = launch(r.connect());
            let (fresh, cmd) =
                launch(r.restore_expired_ssh(g, 78, "\x1b]777;cellix;1;mismatch\x1b\\"));
            let script = cmd.get_args().last().unwrap().to_string_lossy();
            assert!(
                script.contains(&bootstrap::remote_path(directory)) && !script.contains(TOKEN),
                "{directory}"
            );
            assert!(!r.input_enabled());
            r.welcomed(fresh, &"b".repeat(32), "/srv/physical");
            assert!(r.input_enabled());
        }
    }

    #[test]
    fn only_a_saved_ssh_launch_can_reopen_an_expired_folder_after_checking_identity() {
        let marker = "\x1b]777;cellix;1;mismatch\x1b\\";
        let profile = Profile::Ssh {
            alias: "dev".into(),
            directory: "/workplace/my project".into(),
            theme: "dark".into(),
            keepalive: 15,
        };
        let mut r = Recovery::new(profile.clone(), Some(TOKEN.into()));
        r.wire = true;
        let (old, _) = launch(r.connect());
        assert!(r.restore_expired_ssh(old + 1, 78, marker).is_none());
        assert!(r.restore_expired_ssh(old, 255, marker).is_none());
        assert!(
            r.restore_expired_ssh(old, 78, "different failure")
                .is_none()
        );
        r.refused(old, true);
        assert!(r.restore_expired_ssh(old, 78, marker).is_none());
        assert_eq!(r.identity(), Some(TOKEN));

        let mut r = Recovery::new(profile, Some(TOKEN.into()));
        r.wire = true;
        let (old, _) = launch(r.connect());
        let (fresh, cmd) = launch(r.restore_expired_ssh(old, 78, marker));
        assert!(fresh > old);
        let script = cmd.get_args().last().unwrap().to_string_lossy();
        assert!(script.contains("/workplace/my project") && !script.contains(TOKEN));
        assert!(!r.input_enabled());
        assert!(r.restore_expired_ssh(fresh, 78, marker).is_none());
        r.welcomed(old, TOKEN, "/wrong");
        assert!(!r.input_enabled());
        r.welcomed(fresh, &"b".repeat(32), "/workplace/my project");
        assert!(r.input_enabled());
    }

    #[test]
    fn ssh_carries_frames_without_a_pty_and_only_welcome_enables_input() {
        let mut r = Recovery::new(ssh(), Some(TOKEN.into()));
        r.wire = true;
        let (generation, cmd) = launch(r.connect());
        let args: Vec<_> = cmd.get_args().map(|arg| arg.to_string_lossy()).collect();
        assert!(args.iter().any(|a| a == "-T"));
        assert!(!args.iter().any(|a| a == "-tt"));
        let script = args.last().unwrap();
        assert!(
            script.contains("--stdio") && script.contains("--runtime") && script.contains(TOKEN)
        );
        r.welcomed(generation + 1, TOKEN, "/wrong");
        assert!(!r.input_enabled());
        r.received(generation, &ready());
        assert!(
            !r.input_enabled(),
            "a message on stderr cannot establish a link"
        );

        let mut r = Recovery::new(ssh(), Some(TOKEN.into()));
        r.wire = true;
        let (generation, _) = launch(r.connect());
        r.welcomed(generation, &"a".repeat(32), "/wrong");
        assert_eq!(r.state(), State::Blocked(Failure::Mismatch));
        assert!(!r.input_enabled());
    }

    #[test]
    fn handshake_survives_fragmentation_and_rejects_malformed_frames() {
        let data = ready();
        for split in 0..=data.len() {
            let mut parser = Handshake::default();
            let got = parser
                .receive(&data[..split])
                .or_else(|| parser.receive(&data[split..]));
            assert_eq!(got, Some(Ok(Greeting::Ready(TOKEN.to_owned()))));
        }
        let mut parser = Handshake::default();
        for invalid in [
            TOKEN.to_uppercase(),
            format!("{TOKEN}a"),
            "a".repeat(10_000),
        ] {
            assert!(parser.receive(&osc(&format!("ready;{invalid}"))).is_none());
        }
        assert_eq!(
            parser.receive(&data),
            Some(Ok(Greeting::Ready(TOKEN.to_owned())))
        );
        assert_eq!(
            Handshake::default().receive(&osc("unsupported")),
            Some(Err(Failure::Unsupported))
        );
    }

    #[test]
    fn guest_folder_selection_stays_on_the_same_console_through_ready() {
        let start = || {
            let mut r = Recovery::new(
                Profile::Vitrine {
                    machine: "Linux".into(),
                    picker: true,
                    keepalive: 15,
                    directory: "~".into(),
                    theme: "dark".into(),
                },
                None,
            );
            let (g, _) = launch(r.connect());
            r.received(g, &osc("console"));
            assert_eq!(r.state(), State::Console);
            r.received(g, &osc("picker"));
            assert_eq!(r.state(), State::Console, "login is not a picker");
            r.console_launch().unwrap();
            r.received(g, &osc("picker"));
            assert_eq!(r.state(), State::Picking);
            assert!(r.input_enabled() && r.identity().is_none());
            (r, g)
        };
        let path = "/home/ws/my project";
        let hex = path
            .as_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let response = [osc(&format!("folder;{hex}")), ready()].concat();
        for split in 0..=response.len() {
            let (mut r, g) = start();
            r.received(g, &response[..split]);
            r.received(g, &response[split..]);
            assert_eq!(r.selected_folder.as_deref(), Some(path));
            assert_eq!(r.identity(), Some(TOKEN));
            assert_eq!(r.state(), State::Connected);
            assert!(
                matches!(r.profile, Profile::Vitrine { picker: false, directory, .. } if directory == path)
            );
        }
        let (mut r, g) = start();
        assert!(matches!(
            r.received(g, &osc("cancelled")),
            Some(Action::Cancel { .. })
        ));
        assert!(r.cancelled_picker && r.selected_folder.is_none());
        for malformed in ["no", "2f0a", "2f2e2e", "61", "2f0", "2fff"] {
            let (mut r, g) = start();
            r.received(g, &osc(&format!("folder;{malformed}")));
            assert_eq!(r.state(), State::Blocked(Failure::Unverified));
            assert!(r.selected_folder.is_none());
        }
    }

    #[test]
    fn busy_console_reports_the_owner_conflict_without_recording_login_output() {
        let diagnostic = b"vitrine: Linux's console is already open in another vitrine console. Only one at a time";
        for split in 0..=diagnostic.len() {
            let mut r = Recovery::new(
                Profile::Vitrine {
                    picker: true,
                    machine: "Linux".into(),
                    keepalive: 15,
                    directory: "~".into(),
                    theme: "dark".into(),
                },
                None,
            );
            let (g, _) = launch(r.connect());
            r.received(g, &osc("console"));
            r.received(g, &diagnostic[..split]);
            r.received(g, &diagnostic[split..]);
            r.terminated(g, 1);
            assert_eq!(r.state(), State::Blocked(Failure::ConsoleBusy));
            assert!(!r.diagnostics().contains("Linux"));
            let (next, _) = launch(r.retry());
            r.received(g, diagnostic);
            r.terminated(next, 1);
            assert_eq!(r.state(), State::Blocked(Failure::Unverified));
        }
    }

    #[test]
    fn shared_console_must_answer_the_current_challenge_and_never_grants_editor_access() {
        let mut r = Recovery::new(
            Profile::Vitrine {
                picker: true,
                machine: "Linux".into(),
                keepalive: 15,
                directory: "~".into(),
                theme: "dark".into(),
            },
            None,
        );
        let (g, _) = launch(r.connect());
        r.received(g, &osc("console"));
        let old = r.challenge.clone().unwrap();
        r.console_launch().unwrap();
        r.disconnect();
        let (next, _) = launch(r.connect());
        r.received(next, &osc("console"));
        r.console_launch().unwrap();
        r.received(next, &osc(&format!("share;{old}")));
        assert!(!r.share_ready && !r.input_enabled());
        let (next, _) = launch(r.retry());
        r.received(next, &osc("console"));
        r.console_launch().unwrap();
        for byte in osc(&format!("share;{}", r.challenge.as_deref().unwrap())) {
            r.received(next, &[byte]);
        }
        assert!(r.share_ready && !r.input_enabled() && r.identity().is_none());
    }

    #[test]
    fn desktop_says_why_a_console_cannot_carry_pages_when_it_knows() {
        let fresh = || {
            Recovery::new(
                Profile::Vitrine {
                    picker: false,
                    machine: "Linux".into(),
                    keepalive: 15,
                    directory: "~".into(),
                    theme: "dark".into(),
                },
                None,
            )
        };
        let mut r = fresh();
        let (g, _) = launch(r.connect());
        r.received(g, &osc("console"));
        // Nothing launched, nothing known.
        assert_eq!(r.pages_blocked(), None);
        r.console_launch().unwrap();
        // The launch line found no python3: Cellix came up on the terminal with no helper.
        r.received(g, &osc("ready;0123456789abcdef0123456789abcdef"));
        let said = r.pages_blocked().expect("no python3 is said");
        assert!(said.contains("Linux") && said.contains("python3"), "{said}");
        // A helper that carries ports says nothing; an older one says so.
        for (word, blocked) in [("grid2", false), ("grid", true)] {
            let mut r = fresh();
            let (g, _) = launch(r.connect());
            r.received(g, &osc("console"));
            r.console_launch().unwrap();
            r.received(
                g,
                &osc(&format!("{word};{}", r.challenge.as_deref().unwrap())),
            );
            r.identity = Some("0123456789abcdef0123456789abcdef".into());
            // The workspace that launched the console runs over its helper as soon as it is
            // greeted, as the terminal sets here: that is not a sibling's ignorance.
            r.sharing = true;
            assert_eq!(r.pages_blocked().is_some(), blocked, "{word}");
            // One that joined a console another launched cannot know, and says nothing.
            r.sibling = true;
            assert_eq!(r.pages_blocked(), None, "{word} as a sibling");
        }
    }

    #[test]
    fn a_helper_that_says_grid2_carries_ports_and_an_older_one_still_draws_the_workspace() {
        for (word, direct, ports) in [
            ("share", false, false),
            ("grid", true, false),
            ("grid2", true, true),
        ] {
            let mut r = Recovery::new(
                Profile::Vitrine {
                    picker: false,
                    machine: "Linux".into(),
                    keepalive: 15,
                    directory: "~".into(),
                    theme: "dark".into(),
                },
                None,
            );
            let (g, _) = launch(r.connect());
            r.received(g, &osc("console"));
            r.console_launch().unwrap();
            r.received(
                g,
                &osc(&format!("{word};{}", r.challenge.as_deref().unwrap())),
            );
            assert!(r.share_ready, "{word}");
            assert_eq!((r.share_direct, r.share_ports), (direct, ports), "{word}");
        }
    }

    #[test]
    fn guest_start_reports_setup_and_failure_without_recording_the_shell() {
        let mut r = Recovery::new(
            Profile::Vitrine {
                picker: false,
                machine: "Linux".into(),
                keepalive: 15,
                directory: "~/dev/maven".into(),
                theme: "auto".into(),
            },
            None,
        );
        let (g, _) = launch(r.connect());
        r.received(g, &osc("console"));
        r.console_launch().unwrap();
        assert_eq!(r.setup, Some(STARTING));
        r.tick_at(Instant::now() + Duration::from_secs(13));
        assert_eq!(r.state(), State::Blocked(Failure::Bootstrap));
        for (marker, failure) in [
            ("download", Failure::Download),
            ("architecture", Failure::Architecture),
            ("integrity", Failure::Integrity),
            ("folder-missing", Failure::Folder),
            ("server-socket", Failure::Socket),
            ("permission", Failure::Permission),
            ("startup", Failure::Startup),
        ] {
            let (g, _) = launch(r.retry());
            r.received(g, &osc("console"));
            r.console_launch().unwrap();
            for byte in osc("checking") {
                r.received(g, &[byte]);
            }
            r.received(g, &[osc("downloading"), osc("verifying")].concat());
            assert!(r.setup.unwrap().contains("checksum"));
            r.received(g, &[b"private prompt".to_vec(), osc(marker)].concat());
            assert_eq!(r.state(), State::Blocked(failure));
            let details = r.diagnostics();
            assert!(details.contains("Downloading") && details.contains(r.state().label()));
            assert!(!details.contains("private prompt"));
        }
    }

    /// A workspace on a console that drops goes back through the console on Retry, rather than
    /// say that rejoining needs SSH; one opened by command keeps asking for its own server.
    #[test]
    fn a_dropped_console_workspace_retries_through_the_console() {
        let profile = Profile::Vitrine {
            picker: false,
            machine: "Linux".into(),
            keepalive: 15,
            directory: "/home/ws/dev/maven".into(),
            theme: "auto".into(),
        };
        let mut r = Recovery::new(profile.clone(), None);
        let (old, _) = launch(r.connect());
        r.received(old, &osc("console"));
        r.console_launch().unwrap();
        r.received(old, &ready());
        assert_eq!(r.identity(), Some(TOKEN));
        r.terminated(old, -1);
        assert!(matches!(r.state(), State::Blocked(_)));
        let (fresh, cmd) = launch(r.retry());
        assert!(cmd.get_args().any(|a| a == "workspace"));
        r.received(fresh, &osc("console"));
        assert_eq!(r.state(), State::Console);
        assert!(r.console_launch().is_some());
        r.received(fresh, &ready());
        assert_eq!(r.identity(), Some(TOKEN), "the same server");

        let mut r = Recovery::new(profile, Some(TOKEN.into()));
        let (old, _) = launch(r.connect());
        r.received(old, &ready());
        r.terminated(old, 1);
        let (_, cmd) = launch(r.retry());
        assert!(cmd.get_args().any(|a| a == "attach"), "{cmd:?}");
        assert_eq!(r.identity(), Some(TOKEN));
    }

    #[test]
    fn a_brokerless_guest_can_retry_and_reopen_its_folder_on_the_console() {
        let mut r = Recovery::new(
            Profile::Vitrine {
                picker: false,
                machine: "Linux".into(),
                keepalive: 15,
                directory: "/home/ws/dev/maven".into(),
                theme: "auto".into(),
            },
            None,
        );
        let (old, _) = launch(r.connect());
        r.received(old, &osc("console"));
        r.console_launch().unwrap();
        r.received(old, &osc(&format!("ready;{NO_BROKER}")));
        assert!(r.input_enabled() && r.identity().is_none());
        r.terminated(old, 0);
        let (fresh, cmd) = launch(r.retry());
        assert!(cmd.get_args().any(|a| a == "workspace"));
        r.received(fresh, &osc("console"));
        r.console_launch().unwrap();
        r.received(fresh, &osc("missing"));
        assert_eq!(r.state(), State::Blocked(Failure::LegacyLaunch));
        assert!(r.can_reopen_folder());
        let (g, _) = launch(r.reopen_folder());
        r.received(g, &osc("console"));
        assert!(r.console_launch().is_some());
        r.received(g, &ready());
        assert_eq!(r.identity(), Some(TOKEN));
    }

    #[test]
    fn vitrine_console_cannot_claim_a_workspace_or_replace_a_reconnect() {
        let profile = Profile::Vitrine {
            picker: false,
            machine: "Fedora Dev".into(),
            keepalive: 15,
            directory: "~".into(),
            theme: "auto".into(),
        };
        let mut r = Recovery::new(profile.clone(), None);
        let (g, _) = launch(r.connect());
        r.received(g, &osc("console"));
        assert_eq!(r.state(), State::Console);
        r.received(g, &ready());
        assert!(r.allows_authentication() && !r.input_enabled() && r.identity().is_none());
        let line = r.console_launch().unwrap();
        assert_eq!(line.last(), Some(&b'\r'));
        assert!(r.console_launch().is_none() && !r.input_enabled());
        r.received(g, &ready());
        assert!(r.input_enabled());
        let mut r = Recovery::new(profile, Some(TOKEN.into()));
        let (g, _) = launch(r.connect());
        assert!(matches!(
            r.received(g, &osc("console")),
            Some(Action::Cancel { .. })
        ));
        assert!(!r.allows_authentication() && !r.input_enabled());
    }

    #[test]
    fn remote_path_is_a_single_argument_and_alias_cannot_inject_options() {
        for alias in ["-V", "work;whoami", "host\nname", "a b", ""] {
            let bad = Profile::Ssh {
                alias: alias.into(),
                keepalive: 15,
                directory: ".".into(),
                theme: "light".into(),
            };
            assert!(bad.command(None, false).is_none());
        }
        let command = ssh().command(None, false).unwrap();
        assert_eq!(command.get_program(), "ssh");
        let remote = command.get_args().last().unwrap().to_str().unwrap();
        assert!(remote.starts_with("exec sh -c "));
        assert!(remote.contains("grep -F -- "));
        assert!(remote.ends_with(r#"'--desktop' 'auto' "$HOME"/'My '\''project'\'' $(echo bad)'"#));
        assert!(ssh().command(None, true).is_none());
        assert!(ssh().command(Some("x"), true).is_none());
        assert!(ssh().command(Some(NO_BROKER), false).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn legacy_peers_cannot_receive_desktop_arguments_and_modern_peers_get_a_literal_path() {
        let command = ssh().command(Some(TOKEN), true).unwrap();
        let remote = command.get_args().last().unwrap().to_str().unwrap();
        let tools = tempfile::tempdir().unwrap();
        crate::bootstrap::tests::executable(
            tools.path(),
            "cellix",
            r#"case "$1" in
                --version) echo "cellix $VERSION" ;;
                --help) echo "$HELP" ;;
                *) printf '%s\n' "$@" ;;
            esac"#,
        );
        // Ensure incompatible hosts cannot download or receive desktop flags.
        crate::bootstrap::tests::executable(tools.path(), "uname", "echo Other");
        let run = |help: &str| {
            Command::new("/bin/sh")
                .arg("-c")
                .arg(remote)
                .env_clear()
                .env("PATH", format!("{}:/usr/bin:/bin", tools.path().display()))
                .env("HOME", "/test home")
                .env("VERSION", env!("CARGO_PKG_VERSION"))
                .env("HELP", help)
                .output()
                .unwrap()
                .stdout
        };
        assert_eq!(run("cellix [files]"), osc("unsupported"));
        let actual = run("cellix --desktop-attach TOKEN dark|light|auto FOLDER");
        assert_eq!(
            String::from_utf8(actual).unwrap(),
            format!("--desktop-attach\n{TOKEN}\nauto\n/test home/My 'project' $(echo bad)\n")
        );
    }

    #[test]
    fn a_hundred_transport_interruptions_reattach_once_each_to_the_same_runtime() {
        let mut r = Recovery::new(ssh(), None);
        let (initial, _) = launch(r.connect());
        assert!(r.connect().is_none() && r.allows_authentication());
        r.received(initial, &ready());
        assert_eq!(r.state(), State::Connected);
        r.received(initial, &osc("missing"));
        assert!(r.input_enabled());
        for _ in 0..100 {
            let old = r.generation();
            assert!(r.network(false).is_none() && r.network(true).is_none());
            assert!(r.input_enabled() && r.generation() == old);
            assert!(r.terminated(old, 255).is_none());
            assert_eq!(r.state(), State::Retrying);
            assert!(!r.input_enabled());
            assert!(r.exited(old, Failure::Authentication).is_none());
            let deadline = r.deadline.unwrap();
            assert!(r.tick_at(deadline - Duration::from_millis(1)).is_none());
            let (new, command) = launch(r.tick_at(deadline));
            assert_ne!(old, new);
            assert_eq!(r.state(), State::Reattaching);
            assert!(!r.allows_authentication());
            let args = command.get_args().collect::<Vec<_>>();
            assert!(args.iter().any(|a| *a == "BatchMode=yes"));
            assert!(args.iter().any(|a| *a == "StrictHostKeyChecking=yes"));
            assert!(
                args.last()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .contains(&format!("'--desktop-attach' '{TOKEN}'"))
            );
            r.received(old, &ready());
            assert!(!r.input_enabled());
            r.received(new, &ready());
            assert!(r.input_enabled() && r.state() == State::Restored);
            assert_eq!(r.identity(), Some(TOKEN));
        }
        assert_eq!((r.disconnects, r.retries), (100, 100));
        assert_eq!(r.events.len(), 64);
        assert!(!r.diagnostics().contains(TOKEN) && !r.diagnostics().contains("project"));
    }

    #[test]
    fn a_connection_says_connecting_reconnecting_or_why_it_couldnt_in_plain_words() {
        let mut r = Recovery::new(ssh(), None);
        assert!(r.remote());
        let (id, _) = launch(r.connect());
        assert_eq!(r.state().progress(), Some("Connecting…"));
        r.received(id, &ready());
        assert_eq!(
            (r.state().progress(), r.state().couldnt_connect()),
            (None, None)
        );
        r.terminated(id, 255);
        assert_eq!(r.state().progress(), Some("Reconnecting…"));
        assert!(r.retry_in().is_some_and(|s| (1..=2).contains(&s)));
        let (id, _) = launch(r.tick_at(r.deadline.unwrap()));
        assert_eq!(r.state(), State::Reattaching);
        assert_eq!(r.state().progress(), Some("Reconnecting…"));
        assert_eq!(r.retry_in(), None);
        r.exited(id, Failure::Authentication);
        assert_eq!(r.state().progress(), None);
        assert_eq!(r.state().couldnt_connect(), Some("Sign in to reconnect"));
        // A session that ended or changed says so itself, not "couldn't connect".
        for ended in [Failure::Ended, Failure::Missing, Failure::Mismatch] {
            assert_eq!(State::Blocked(ended).couldnt_connect(), None);
        }
        assert_eq!(
            State::WaitingForNetwork.progress(),
            Some("Waiting for network…")
        );
        let local = Recovery::new(
            Profile::Local {
                executable: "cellix".into(),
                directory: "/".into(),
                theme: "auto".into(),
            },
            None,
        );
        assert!(!local.remote());
    }

    #[test]
    fn cancellation_authentication_and_mismatch_never_replay_or_create_a_runtime() {
        let mut r = Recovery::new(ssh(), Some(TOKEN.into()));
        let (id, _) = launch(r.connect());
        let mismatch = osc(&format!("ready;{}", "b".repeat(32)));
        assert!(
            matches!(r.received(id, &mismatch), Some(Action::Cancel { generation }) if generation == id)
        );
        assert_eq!(r.state(), State::Blocked(Failure::Mismatch));
        r.terminated(id, 255);
        assert_eq!(r.state(), State::Blocked(Failure::Mismatch));
        let (id, _) = launch(r.retry());
        assert!(matches!(
            r.received(id, &osc("missing")),
            Some(Action::Cancel { .. })
        ));
        assert_eq!(r.state(), State::Blocked(Failure::Missing));
        for cause in [
            Failure::Authentication,
            Failure::HostKey,
            Failure::Unverified,
            Failure::Ended,
        ] {
            let (id, command) = launch(r.retry());
            assert!(r.allows_authentication());
            assert!(!command.get_args().any(|arg| arg == "BatchMode=yes"));
            r.exited(id, cause);
            assert!(r.network(false).is_none() && r.network(true).is_none());
            assert_eq!(r.state(), State::Blocked(cause));
            assert!(
                r.tick_at(Instant::now() + Duration::from_secs(600))
                    .is_none()
            );
        }
        let (id, _) = launch(r.retry());
        r.received(id, &ready());
        r.terminated(id, 255);
        let deadline = r.deadline.unwrap();
        r.disconnect();
        assert!(r.tick_at(deadline).is_none());
        assert_eq!(r.state(), State::Disconnected);
    }

    #[test]
    fn offline_recovery_waits_and_transient_errors_back_off_while_unknown_errors_stop() {
        let mut r = Recovery::new(ssh(), Some(TOKEN.into()));
        let (id, _) = launch(r.connect());
        r.network(false);
        r.terminated(id, 255);
        assert_eq!(r.state(), State::WaitingForNetwork);
        launch(r.network(true));
        for seconds in [1, 2, 4, 8, 15, 30, 30] {
            assert!(r.network(true).is_none());
            let start = Instant::now();
            r.exited(r.generation(), Failure::Network);
            let deadline = r.deadline.unwrap();
            assert!(deadline >= start + Duration::from_millis(800 * seconds));
            assert!(
                deadline <= Instant::now() + Duration::from_millis((1200 * seconds).min(30_000))
            );
            launch(r.tick_at(deadline));
        }
        let id = r.generation();
        r.received(id, b"ssh: connect to host private-domain port 22: ");
        r.received(id, b"Connection timed out\r\n");
        r.terminated(id, 255);
        assert_eq!(r.state(), State::Retrying);
        assert!(!r.diagnostics().contains("private-domain"));
        for (error, expected) in [
            ("Host key verification failed.", Failure::HostKey),
            (
                "user@host: Permission denied (publickey).",
                Failure::Authentication,
            ),
            (
                "banner\nssh: connect to host private-domain port 22: Connection refused",
                Failure::Unverified,
            ),
            ("", Failure::Unverified),
        ] {
            let (id, _) = launch(r.tick_at(r.deadline.unwrap()));
            r.received(id, error.as_bytes());
            r.terminated(id, 255);
            assert_eq!(r.state(), State::Blocked(expected));
            let (new, _) = launch(r.retry());
            r.received(new, &ready());
            r.terminated(new, 255);
        }
    }

    #[test]
    fn lost_local_broker_requires_an_explicit_reopen_to_leave_the_old_identity() {
        let root = tempfile::tempdir().unwrap();
        let mut r = Recovery::new(
            Profile::Local {
                executable: "cellix".into(),
                directory: root.path().into(),
                theme: "dark".into(),
            },
            Some(TOKEN.into()),
        );
        let (g, _) = launch(r.connect());
        r.received(g, &ready());
        assert!(r.reopen_folder().is_none());
        r.terminated(g, 78);
        assert!(r.can_reopen_folder());
        let (attempt, cmd) = launch(r.retry());
        assert_eq!(cmd.get_args().nth(1).unwrap(), TOKEN);
        r.received(attempt, &osc("missing"));
        let (fresh, cmd) = launch(r.reopen_folder());
        assert_eq!(cmd.get_args().next().unwrap(), "--desktop");
        assert!(r.identity().is_none() && !r.input_enabled());
        r.received(attempt, &ready());
        assert!(!r.input_enabled());
        r.received(fresh, &osc("ready;1234567890abcdef1234567890abcdef"));
        assert!(r.input_enabled());
        let mut remote = Recovery::new(ssh(), Some(TOKEN.into()));
        let (g, _) = launch(remote.connect());
        remote.received(g, &osc("missing"));
        assert!(remote.can_reopen_folder());
        let (fresh, command) = launch(remote.reopen_folder());
        assert!(!format!("{command:?}").contains(TOKEN));
        assert!(fresh > g && remote.identity().is_none());
        remote.received(g, &ready());
        assert!(!remote.input_enabled());
        remote.received(fresh, &ready());
        assert!(remote.input_enabled());
    }

    #[test]
    fn local_legacy_cli_times_out_and_windows_without_broker_retry_fresh() {
        let profile = Profile::Local {
            executable: "cellix".into(),
            directory: "space here".into(),
            theme: "dark".into(),
        };
        let mut r = Recovery::new(profile, None);
        let (id, command) = launch(r.connect());
        assert_eq!(command.get_args().last().unwrap(), "space here");
        assert!(
            matches!(r.tick_at(r.deadline.unwrap()), Some(Action::Cancel { generation }) if generation == id)
        );
        assert_eq!(r.state(), State::Blocked(Failure::Unverified));
        let (new, _) = launch(r.retry());
        r.received(new, &osc(&format!("ready;{NO_BROKER}")));
        assert!(r.input_enabled() && r.identity().is_none());
        r.terminated(new, 255);
        let (fresh, command) = launch(r.retry());
        assert_eq!(command.get_args().next().unwrap(), "--desktop");
        assert!(fresh > new && !r.input_enabled() && r.identity().is_none());
        r.received(fresh, &ready());
        assert_eq!(r.identity(), Some(TOKEN));
    }

    #[test]
    fn custom_commands_need_manual_confirmation_and_shells_need_no_handshake() {
        let mut r = Recovery::new(
            Profile::Custom {
                executable: "custom".into(),
                args: vec!["connect".into()],
            },
            None,
        );
        let (id, _) = launch(r.connect());
        r.received(id, &ready());
        assert!(r.state() == State::Manual && r.allows_authentication());
        r.confirm_custom();
        r.network(false);
        assert!(r.input_enabled() && r.identity().is_none());
        r.exited(id, Failure::Network);
        assert_eq!(r.state(), State::Blocked(Failure::Network));
        let mut shell = Recovery::new(
            Profile::Shell {
                executable: "sh".into(),
                directory: "/tmp".into(),
            },
            None,
        );
        let (id, cmd) = launch(shell.connect());
        assert!(shell.input_enabled());
        assert_eq!(cmd.get_current_dir(), Some(std::path::Path::new("/tmp")));
        assert!(
            matches!(shell.disconnect(), Some(Action::Cancel { generation }) if generation == id)
        );
        assert!(!shell.input_enabled());
    }

    #[test]
    fn a_test_cache_goes_though_what_the_test_started_still_writes_in_it() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        let own = test_cache::Own::new().unwrap();
        let root = own.path().to_owned();
        let state = root.join("cellix").join("state");
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(root.join("made-by-this-test"), "").unwrap();
        // As the server writes its state while it ends: into the folder while it's there.
        let stop = Arc::new(AtomicBool::new(false));
        let writer = {
            let (stop, state) = (stop.clone(), state.clone());
            std::thread::spawn(move || {
                let mut n = 0u64;
                while !stop.load(Ordering::Relaxed) {
                    let _ = std::fs::write(state.join(n.to_string()), "x");
                    n += 1;
                }
            })
        };
        while std::fs::read_dir(&state).unwrap().count() < 1000 {
            std::thread::yield_now();
        }
        // It ends 200 ms into the test's own ending.
        let ends = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(200));
                stop.store(true, Ordering::Relaxed);
            })
        };
        drop(own);
        ends.join().unwrap();
        writer.join().unwrap();
        assert!(!root.exists(), "{} outlived its test", root.display());
    }
}
