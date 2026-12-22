//! Starting what must outlive the terminal or app that started Cellix: a folder's broker and
//! each session's host. A session of its own (`setsid`) keeps a hang-up from reaching them, but
//! not what the system does when the terminal goes:
//!
//! - macOS: every process started under an app stays in that app's launchd job and resource
//!   coalition, setsid or not, and a terminal's quit took Cellix's hosts and their agents with
//!   it. Each is started as a launchd job of its own in the person's GUI domain instead, so it
//!   is no longer the terminal's; it takes its job away as it ends.
//! - Linux: logind can end everything in a login session when it ends (`KillUserProcesses`),
//!   setsid or not. With lingering on, the person's own systemd outlives their logins, so each
//!   is started in a scope of its own under it, which logind leaves alone. With lingering off
//!   that systemd stops at the last logout and would take the scope with it, so a session of
//!   its own stays the better bet: it survives a logout unless logind kills at logout, and then
//!   nothing a person starts does (Cellix offers to turn lingering on).
//! - Elsewhere, and whenever the better way can't be had, a session of its own, as before.

#[cfg(unix)]
use std::ffi::{OsStr, OsString};
#[cfg(unix)]
use std::io;
use std::path::Path;

/// Set in a process started as a launchd job, to the job's label, so it can take the job away
/// as it ends. Read once and cleared, so nothing it starts inherits it.
pub const LABEL_VAR: &str = "CELLIX_APART_LABEL";
/// `launchd`, `scope` or `session` chooses the way, as a test does to show what the old way
/// did; anything else, or nothing, lets Cellix choose.
pub const WAY_VAR: &str = "CELLIX_APART";
/// What every label and unit of Cellix's starts with.
const PREFIX: &str = "dev.cellix.apart";

/// How a process is started apart from the one starting it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// A launchd job of its own in the person's GUI domain, on macOS.
    Launchd,
    /// A transient systemd scope under the person's own systemd, on Linux with lingering on.
    Scope,
    /// A session of its own, the child of no one: what Cellix did before.
    Session,
}

impl Way {
    fn forced(text: &str) -> Option<Way> {
        match text {
            "launchd" => Some(Way::Launchd),
            "scope" => Some(Way::Scope),
            "session" => Some(Way::Session),
            _ => None,
        }
    }
}

/// The way to start a process apart on Linux: forced, or a scope when the person's systemd
/// outlives their logins and answers, or else a session of its own. `scope_works` is asked
/// only when it would decide.
pub fn choose_on_linux(
    forced: Option<&str>,
    lingering: bool,
    scope_works: impl FnOnce() -> bool,
) -> Way {
    match forced.and_then(Way::forced) {
        Some(Way::Launchd) | None => {}
        Some(way) => return way,
    }
    if lingering && scope_works() {
        Way::Scope
    } else {
        Way::Session
    }
}

/// The way to start a process apart on macOS: forced, or else a launchd job.
pub fn choose_on_macos(forced: Option<&str>) -> Way {
    match forced.and_then(Way::forced) {
        Some(Way::Scope) | None => Way::Launchd,
        Some(way) => way,
    }
}

/// The way this machine starts a process apart now.
pub fn way() -> Way {
    let forced = std::env::var(WAY_VAR).ok();
    if cfg!(target_os = "macos") {
        choose_on_macos(forced.as_deref())
    } else if cfg!(target_os = "linux") {
        choose_on_linux(forced.as_deref(), lingering(), scope_works)
    } else {
        Way::Session
    }
}

/// Whether lingering is on for the person running Cellix, so their own systemd runs on when
/// they log out. logind marks it with a file named for them.
fn lingering() -> bool {
    let user = std::env::var("USER").or_else(|_| std::env::var("LOGNAME"));
    user.is_ok_and(|user| {
        !user.is_empty() && Path::new("/var/lib/systemd/linger").join(user).exists()
    })
}

/// Whether the person's own systemd starts a scope here: asked once, by starting `true` in
/// one. A container, a machine without systemd, or a session with no way to reach it says no.
fn scope_works() -> bool {
    static WORKS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WORKS.get_or_init(|| {
        std::process::Command::new("systemd-run")
            .args(["--user", "--scope", "--quiet", "--collect", "--", "true"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    })
}

#[cfg_attr(not(unix), allow(dead_code))]
/// A new name for a job or unit: what it is, when, by whom, and a count. The time leads, so a
/// sweep can leave alone what was named a moment ago and may not have started yet.
fn new_label(what: &str) -> String {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    format!(
        "{PREFIX}.{what}.{}.{}.{}",
        now.as_secs(),
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    )
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
/// When a label was made, in seconds since the epoch.
fn label_time(label: &str) -> Option<u64> {
    let rest = label.strip_prefix(PREFIX)?.strip_prefix('.')?;
    let mut parts = rest.split('.');
    parts.next()?;
    parts.next()?.parse().ok()
}

/// Starts `program` with `args` in `dir`, apart from this process, its terminal and its app,
/// by the way this machine has. Returns once it's started, with how; what it does then, such
/// as answer on a socket, the caller waits for. `what` names it in the job's label.
#[cfg(unix)]
pub fn start(program: &Path, args: &[&OsStr], dir: &Path, what: &str) -> io::Result<Way> {
    start_watched(program, args, dir, what).map(|(way, _)| way)
}

/// What was started apart, to ask whether it still runs: its process, or its launchd job.
#[cfg(unix)]
#[derive(Debug)]
pub enum Started {
    Process(i32),
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Job {
        label: String,
        at: std::time::Instant,
    },
}

#[cfg(unix)]
impl Started {
    /// Whether it still runs; None while that can't be told yet.
    pub fn running(&self) -> Option<bool> {
        match self {
            // SAFETY: kill with signal 0 only asks whether the process is there.
            Self::Process(pid) => Some(
                unsafe { libc::kill(*pid, 0) } == 0
                    || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM),
            ),
            #[cfg(target_os = "macos")]
            Self::Job { label, at } => launchd::running(label, at.elapsed()),
            #[cfg(not(target_os = "macos"))]
            Self::Job { .. } => None,
        }
    }

    /// Ends it, if it still runs: asked to, as a logout would, by SIGTERM or by unloading
    /// its job. Its process is the child of none, reaped as it ends, so a number it no longer
    /// holds is free only once it has ended, and it's asked whether it runs just before.
    pub fn end(&self) {
        match self {
            Self::Process(pid) => {
                if self.running() == Some(true) {
                    // SAFETY: a signal to a process started here, still running as just asked.
                    unsafe { libc::kill(*pid, libc::SIGTERM) };
                }
            }
            #[cfg(target_os = "macos")]
            Self::Job { label, .. } => launchd::remove(label),
            #[cfg(not(target_os = "macos"))]
            Self::Job { .. } => {}
        }
    }
}

/// `start`, and what it started, to watch.
#[cfg(unix)]
pub fn start_watched(
    program: &Path,
    args: &[&OsStr],
    dir: &Path,
    what: &str,
) -> io::Result<(Way, Started)> {
    let way = way();
    #[cfg(target_os = "macos")]
    // Refused, as with no GUI domain over SSH with nobody logged in at the screen: a session
    // of its own is what's left.
    if way == Way::Launchd
        && let Ok(label) = launchd::start(program, args, dir, what)
    {
        let at = std::time::Instant::now();
        return Ok((Way::Launchd, Started::Job { label, at }));
    }
    if way == Way::Scope {
        let unit = new_label(what);
        let mut wrapped: Vec<OsString> = [
            "--user",
            "--scope",
            "--quiet",
            "--collect",
            &format!("--unit={unit}"),
            "--",
        ]
        .iter()
        .map(OsString::from)
        .collect();
        wrapped.push(program.as_os_str().to_os_string());
        wrapped.extend(args.iter().map(|a| a.to_os_string()));
        let wrapped: Vec<&OsStr> = wrapped.iter().map(OsString::as_os_str).collect();
        // systemd-run with --scope becomes the program, so its process is the program's.
        let pid = in_session(Path::new("systemd-run"), &wrapped, dir, what)?;
        return Ok((Way::Scope, Started::Process(pid)));
    }
    let pid = in_session(program, args, dir, what)?;
    Ok((Way::Session, Started::Process(pid)))
}

/// What a program started apart is given that this process no longer has in its environment:
/// the input trace's file, to the server alone (`what` "broker"), so it traces into the same
/// file while the shells and agents started here don't.
#[cfg(unix)]
fn given(what: &str) -> Option<(&'static str, &'static OsStr)> {
    (what == "broker")
        .then(crate::input_trace::for_server)
        .flatten()
}

/// Starts it in a session of its own, the child of no one: it forks again and the one between
/// ends at once, so no thread here waits on it, and the system reaps it. Nothing this process
/// had open goes with it but nulls.
#[cfg(unix)]
fn in_session(program: &Path, args: &[&OsStr], dir: &Path, what: &str) -> io::Result<i32> {
    use std::io::Read;
    use std::os::unix::io::FromRawFd;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    // The child between says its child's process down this pipe, as it ends.
    let mut ends = [0; 2];
    // SAFETY: pipe fills the two descriptors it makes, or fails.
    if unsafe { libc::pipe(ends.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let (reading, writing) = (ends[0], ends[1]);
    for end in ends {
        // SAFETY: on descriptors this owns; a program started elsewhere won't hold them.
        unsafe { libc::fcntl(end, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
    // SAFETY: the reading end is this process's, taken once, and closed with the file.
    let mut said = unsafe { std::fs::File::from_raw_fd(reading) };
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(dir)
        .env_remove(LABEL_VAR)
        .envs(given(what))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: fork, _exit, setsid, getrlimit and close are async-signal-safe, and this runs in
    // the child before it execs.
    unsafe {
        command.pre_exec(move || {
            match libc::fork() {
                -1 => return Err(io::Error::last_os_error()),
                0 => {}
                pid => {
                    let bytes = pid.to_ne_bytes();
                    libc::write(writing, bytes.as_ptr().cast(), bytes.len());
                    libc::_exit(0)
                }
            }
            if libc::setsid() < 0 {
                return Err(io::Error::last_os_error());
            }
            // A handle on a terminal this process inherited, as on an SSH session's, would
            // keep that terminal from hanging up for as long as it runs.
            let mut most = libc::rlimit {
                rlim_cur: 0,
                rlim_max: 0,
            };
            let most = if libc::getrlimit(libc::RLIMIT_NOFILE, &mut most) == 0 {
                most.rlim_cur.min(65_536) as libc::c_int
            } else {
                1024
            };
            for fd in 3..most {
                libc::close(fd);
            }
            Ok(())
        });
    }
    // The child between, which ends as soon as it has forked.
    let ran = command.spawn().and_then(|mut child| child.wait());
    // SAFETY: the writing end is this process's, closed once, so the read below ends.
    unsafe { libc::close(writing) };
    ran?;
    let mut bytes = [0; 4];
    said.read_exact(&mut bytes)?;
    Ok(i32::from_ne_bytes(bytes))
}

static LABEL: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();

/// Takes the label this process was started under, if it was started as a launchd job, and
/// clears it so nothing it starts inherits it. The first thing a host or a broker does.
pub fn take_label() {
    let label = std::env::var(LABEL_VAR).ok().filter(|l| !l.is_empty());
    // SAFETY: called first thing in main, before any other thread exists.
    unsafe { std::env::remove_var(LABEL_VAR) };
    let _ = LABEL.set(label);
}

/// Takes away the launchd job this process runs in, as it ends, so no job is left behind. It
/// only unloads the job: launchd ends none of what it started, and this process is ending.
pub fn release() {
    #[cfg(target_os = "macos")]
    if let Some(Some(label)) = LABEL.get() {
        launchd::remove(label);
    }
}

#[cfg(target_os = "macos")]
mod launchd {
    use super::*;
    use std::process::{Command, Stdio};

    const LAUNCHCTL: &str = "/bin/launchctl";

    /// Starts it as a launchd job of its own in the person's GUI domain, from a property list
    /// that exists only while launchd reads it.
    /// Whether the job `label` runs: its process listed by launchd. A job that isn't listed,
    /// or lists none, has ended, once it has had `GRACE` to start.
    pub(super) fn running(label: &str, since: std::time::Duration) -> Option<bool> {
        const GRACE: std::time::Duration = std::time::Duration::from_secs(2);
        let listed = Command::new(LAUNCHCTL)
            .args(["list", label])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if listed.status.success() && listed_pid(&String::from_utf8_lossy(&listed.stdout)).is_some()
        {
            Some(true)
        } else if since < GRACE {
            None
        } else {
            Some(false)
        }
    }

    #[test]
    fn a_running_job_lists_its_process_and_an_ended_one_none() {
        let running = "{\n\t\"LimitLoadToSessionType\" = \"Aqua\";\n\t\"PID\" = 4242;\n};\n";
        assert_eq!(listed_pid(running), Some(4242));
        let ended = "{\n\t\"LastExitStatus\" = 256;\n\t\"Label\" = \"x\";\n};\n";
        assert_eq!(listed_pid(ended), None);
    }

    /// The process `launchctl list <label>` says the job runs as: its `"PID" = n;` line.
    pub(super) fn listed_pid(listed: &str) -> Option<i32> {
        listed.lines().find_map(|line| {
            let value = line.trim().strip_prefix("\"PID\" = ")?;
            value.trim_end_matches(';').trim().parse().ok()
        })
    }

    pub(super) fn start(
        program: &Path,
        args: &[&OsStr],
        dir: &Path,
        what: &str,
    ) -> io::Result<String> {
        sweep();
        let label = new_label(what);
        let mut words = vec![text(program.as_os_str())?];
        for arg in args {
            words.push(text(arg)?);
        }
        let mut env: Vec<(String, String)> = std::env::vars_os()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
            .filter(|(k, v)| k != LABEL_VAR && fits_xml(k) && fits_xml(v))
            .collect();
        env.push((LABEL_VAR.to_string(), label.clone()));
        if let Some((name, value)) = super::given(what)
            && let Some(value) = value.to_str().filter(|v| fits_xml(v))
        {
            env.push((name.to_string(), value.to_string()));
        }
        let files = open_files();
        let list = plist(&label, &words, &text(dir.as_os_str())?, &env, files);
        let folder = crate::hold::sessions_base().join("launchd");
        private_folder(&folder)?;
        let file = folder.join(format!("{label}.plist"));
        write_private(&file, list.as_bytes())?;
        // SAFETY: getuid has no preconditions.
        let uid = unsafe { libc::getuid() };
        let loaded = Command::new(LAUNCHCTL)
            .arg("bootstrap")
            .arg(format!("gui/{uid}"))
            .arg(&file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .output();
        let _ = std::fs::remove_file(&file);
        let loaded = loaded?;
        if loaded.status.success() {
            Ok(label)
        } else {
            Err(io::Error::other(format!(
                "launchctl bootstrap gui/{uid}: {}",
                String::from_utf8_lossy(&loaded.stderr).trim()
            )))
        }
    }

    /// Unloads a job, without waiting: launchd may end the caller, which is ending anyway.
    pub(super) fn remove(label: &str) {
        let _ = Command::new(LAUNCHCTL)
            .args(["remove", label])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }

    /// Unloads, once a process, Cellix's jobs that no longer run: a host or broker killed
    /// before it could take its own away leaves its job loaded. One named in the last minute
    /// may only not have started yet, and is left.
    fn sweep() {
        static SWEPT: std::sync::Once = std::sync::Once::new();
        SWEPT.call_once(|| {
            std::thread::spawn(|| {
                let Ok(listed) = Command::new(LAUNCHCTL)
                    .arg("list")
                    .stdin(Stdio::null())
                    .stderr(Stdio::null())
                    .output()
                else {
                    return;
                };
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                for label in idle(&String::from_utf8_lossy(&listed.stdout), now) {
                    let _ = Command::new(LAUNCHCTL)
                        .args(["remove", &label])
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
            });
        });
    }

    fn text(word: &OsStr) -> io::Result<String> {
        word.to_str()
            .filter(|w| fits_xml(w))
            .map(str::to_string)
            .ok_or_else(|| io::Error::other("a word a launchd job can't carry"))
    }

    /// The soft and hard limits on open files here, which a launchd job would otherwise have
    /// at launchd's 256: an agent's build that ran in the terminal runs the same in its job.
    fn open_files() -> Option<(u64, u64)> {
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: getrlimit writes only the struct it's given.
        (unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } == 0)
            .then_some((limit.rlim_cur, limit.rlim_max))
    }

    fn private_folder(folder: &Path) -> io::Result<()> {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)?;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))
    }

    /// It holds the environment, which can hold keys, so only the person reads it.
    fn write_private(file: &Path, bytes: &[u8]) -> io::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(file)?;
        out.write_all(bytes)
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
/// Whether text can go in a property list as it is: XML 1.0 has no place for most control
/// characters.
fn fits_xml(text: &str) -> bool {
    !text.chars().any(|c| {
        (c < ' ' && !matches!(c, '\t' | '\n' | '\r')) || c == '\u{FFFE}' || c == '\u{FFFF}'
    })
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
/// The property list of a job that runs `words` in `dir` with `env`, once, as soon as it's
/// loaded. It leaves alone what its program starts when it ends (`AbandonProcessGroup`), and
/// runs as an app's work does, not as a background job macOS may slow down.
fn plist(
    label: &str,
    words: &[String],
    dir: &str,
    env: &[(String, String)],
    files: Option<(u64, u64)>,
) -> String {
    let string = |s: &str| format!("<string>{}</string>", escape(s));
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\"><dict>\n",
    );
    out += &format!("<key>Label</key>{}\n", string(label));
    out += "<key>ProgramArguments</key><array>";
    for word in words {
        out += &string(word);
    }
    out += "</array>\n";
    out += &format!("<key>WorkingDirectory</key>{}\n", string(dir));
    out += "<key>EnvironmentVariables</key><dict>";
    for (key, value) in env {
        out += &format!("<key>{}</key>{}", escape(key), string(value));
    }
    out += "</dict>\n";
    out += "<key>RunAtLoad</key><true/>\n<key>KeepAlive</key><false/>\n";
    out += "<key>AbandonProcessGroup</key><true/>\n";
    out += "<key>ProcessType</key><string>Interactive</string>\n";
    if let Some((soft, hard)) = files {
        // launchd takes a signed 32-bit count; "unlimited" is left to its own default.
        let fit = |n: u64| (n <= i32::MAX as u64).then_some(n);
        if let Some(soft) = fit(soft) {
            out += &format!(
                "<key>SoftResourceLimits</key><dict><key>NumberOfFiles</key>\
                 <integer>{soft}</integer></dict>\n"
            );
        }
        if let Some(hard) = fit(hard) {
            out += &format!(
                "<key>HardResourceLimits</key><dict><key>NumberOfFiles</key>\
                 <integer>{hard}</integer></dict>\n"
            );
        }
    }
    out += "</dict></plist>\n";
    out
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
/// From `launchctl list`, Cellix's jobs that aren't running and weren't named in the last
/// minute.
fn idle(listed: &str, now: u64) -> Vec<String> {
    listed
        .lines()
        .filter_map(|line| {
            let mut columns = line.split('\t');
            let pid = columns.next()?.trim();
            columns.next()?;
            let label = columns.next()?.trim();
            let made = label_time(label)?;
            (pid == "-" && now.saturating_sub(made) >= 60).then(|| label.to_string())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_takes_a_scope_only_when_the_persons_systemd_outlives_their_logins() {
        let never = || -> bool { panic!("asked whether a scope works when it can't decide") };
        // Lingering off: the person's systemd stops at the last logout and would take a scope
        // with it, so a session of its own, without asking systemd anything.
        assert_eq!(choose_on_linux(None, false, never), Way::Session);
        // Lingering on and systemd answering: a scope.
        assert_eq!(choose_on_linux(None, true, || true), Way::Scope);
        // Lingering on but no systemd to reach, as in a container: a session of its own.
        assert_eq!(choose_on_linux(None, true, || false), Way::Session);
        // Forced either way; launchd isn't Linux's, so it's chosen as if unforced.
        assert_eq!(choose_on_linux(Some("session"), true, never), Way::Session);
        assert_eq!(choose_on_linux(Some("scope"), false, never), Way::Scope);
        assert_eq!(choose_on_linux(Some("launchd"), false, never), Way::Session);
        assert_eq!(choose_on_linux(Some("nonsense"), true, || true), Way::Scope);
    }

    #[test]
    fn macos_takes_a_launchd_job_unless_told_to_take_a_session() {
        assert_eq!(choose_on_macos(None), Way::Launchd);
        assert_eq!(choose_on_macos(Some("session")), Way::Session);
        assert_eq!(choose_on_macos(Some("scope")), Way::Launchd);
        assert_eq!(choose_on_macos(Some("")), Way::Launchd);
    }

    #[test]
    fn a_job_runs_its_words_once_with_the_environment_and_leaves_its_children() {
        let env = vec![
            ("PATH".to_string(), "/a:/b".to_string()),
            ("ODD".to_string(), "x<y & z>".to_string()),
        ];
        let words = vec!["/bin/cellix".to_string(), "session-host".to_string()];
        let list = plist(
            "dev.cellix.apart.host.1.2.3",
            &words,
            "/w",
            &env,
            Some((4096, 8192)),
        );
        for part in [
            "<key>Label</key><string>dev.cellix.apart.host.1.2.3</string>",
            "<array><string>/bin/cellix</string><string>session-host</string></array>",
            "<key>WorkingDirectory</key><string>/w</string>",
            "<key>ODD</key><string>x&lt;y &amp; z&gt;</string>",
            "<key>RunAtLoad</key><true/>",
            "<key>KeepAlive</key><false/>",
            "<key>AbandonProcessGroup</key><true/>",
            "<key>NumberOfFiles</key><integer>4096</integer>",
            "<key>NumberOfFiles</key><integer>8192</integer>",
        ] {
            assert!(list.contains(part), "{part} missing from {list}");
        }
        // An unlimited hard limit is left to launchd.
        let unlimited = plist("l", &words, "/w", &env, Some((256, u64::MAX)));
        assert!(!unlimited.contains("HardResourceLimits"));
        assert!(!fits_xml("a\u{1b}[0m"));
        assert!(fits_xml("tab\tand\nline"));
    }

    #[test]
    fn a_sweep_takes_only_cellixs_jobs_that_stopped_more_than_a_minute_after_naming() {
        let listed = "PID\tStatus\tLabel\n\
             -\t0\tdev.cellix.apart.host.1000.5.0\n\
             123\t0\tdev.cellix.apart.host.1000.5.1\n\
             -\t0\tdev.cellix.apart.broker.1990.5.2\n\
             -\t0\tcom.example.other\n\
             -\t-9\tdev.cellix.apart.broker.900.7.0\n";
        assert_eq!(
            idle(listed, 2000),
            vec![
                "dev.cellix.apart.host.1000.5.0".to_string(),
                "dev.cellix.apart.broker.900.7.0".to_string()
            ]
        );
        let label = new_label("host");
        assert!(label.starts_with("dev.cellix.apart.host."));
        assert!(label_time(&label).is_some_and(|t| t > 1_700_000_000));
    }
}
