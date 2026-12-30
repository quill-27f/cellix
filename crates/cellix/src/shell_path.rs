//! The PATH the person's own terminal has, for finding and starting agents.
//!
//! What starts Cellix doesn't always give it that PATH. An app opened from Finder or the Dock,
//! and a job launchd starts, get launchd's: `/usr/bin:/bin:/usr/sbin:/sbin`. A command run
//! over SSH gets a shell that is neither a login nor interactive, which reads none of the
//! startup files that add `~/.local/bin`, nvm, fnm, asdf, pnpm and the like. Claude Code and
//! Codex then run in the person's terminal and Cellix found neither (0.36.0, on a Mac's Desktop
//! and on a new workspace over SSH).
//!
//! As VS Code does, the person's login shell is asked for its PATH: once, interactive so it
//! reads what a terminal reads, from the home folder (not a project, where direnv and the like
//! would act), with nothing to read on stdin, in a session of its own with no terminal, and a
//! few seconds to answer. What it prints between two markers is its PATH, whatever its startup
//! files print around them. That comes first, then the folders agents are often installed in,
//! as a fallback. Where it can't be read, the fallback alone, and `VAR` says so, for where
//! agents are listed to say it plainly.
//!
//! Desktop compiles this same file by its path, so it holds only `std` and `libc`.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What came of asking the login shell, for what this process starts: `read`, or `failed:`
/// and why. Set, nothing started from here asks again.
pub const VAR: &str = "CELLIX_SHELL_PATH";
/// Set for the shell while it's asked, so its startup files can tell, as VS Code's
/// `VSCODE_RESOLVING_ENVIRONMENT` lets them.
pub const ASKING_VAR: &str = "CELLIX_RESOLVING_ENVIRONMENT";
/// How long the login shell has to answer.
pub const WAIT: Duration = Duration::from_secs(5);
/// What `VAR` says when the shell's PATH was read.
pub const READ: &str = "read";
/// What `VAR` starts with when it wasn't.
pub const FAILED: &str = "failed: ";
/// What a list of agents says where the shell's PATH couldn't be read.
pub const NOTE: &str =
    "Couldn't read your shell's PATH: agents installed by nvm or similar may be missing";

/// Folders agents are often installed in, looked in after the shell's PATH, or alone where it
/// couldn't be read. A home folder with a `:` in its name would split, so it's left out.
pub fn guessed(home: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) =
        home.filter(|p| p.is_absolute() && !p.as_os_str().as_encoded_bytes().contains(&b':'))
    {
        for bin in [
            ".local/bin",
            "bin",
            ".npm-global/bin",
            ".volta/bin",
            ".bun/bin",
            ".cargo/bin",
            ".local/share/mise/shims",
            ".asdf/shims",
            "Library/pnpm",
            ".local/share/pnpm",
        ] {
            dirs.push(home.join(bin));
        }
        // A terminal's version manager normally selects one of these. When
        // startup didn't finish, keep node beside the agents installed with it.
        for (root, suffix) in [
            (".nvm/versions/node", "bin"),
            (".config/nvm/versions/node", "bin"),
            (
                "Library/Application Support/fnm/node-versions",
                "installation/bin",
            ),
            (".local/share/fnm/node-versions", "installation/bin"),
            (".fnm/node-versions", "installation/bin"),
            (".asdf/installs/nodejs", "bin"),
        ] {
            let mut found: Vec<_> = std::fs::read_dir(home.join(root))
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path())
                .filter(|dir| dir.join(suffix).is_dir())
                .collect();
            found.sort_by_key(|dir| std::cmp::Reverse(version_of(dir)));
            dirs.extend(found.into_iter().map(|dir| dir.join(suffix)));
        }
    }
    for dir in ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"] {
        dirs.push(dir.into());
    }
    dirs
}

/// `v22.3.1` of `…/v22.3.1/bin`, as numbers to sort by.
fn version_of(dir: &Path) -> Vec<u64> {
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    name.trim_start_matches('v')
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

/// A folder the system puts on every PATH, which says nothing of the person's own.
fn system(dir: &Path) -> bool {
    let text = dir.to_string_lossy();
    matches!(
        text.as_ref(),
        "/usr/bin"
            | "/bin"
            | "/usr/sbin"
            | "/sbin"
            | "/usr/local/bin"
            | "/usr/local/sbin"
            | "/usr/games"
            | "/usr/local/games"
            | "/snap/bin"
            | "/opt/homebrew/bin"
            | "/opt/homebrew/sbin"
    ) || [
        "/System/",
        "/Library/Apple/",
        "/var/run/com.apple",
        "/private/var/run/com.apple",
    ]
    .iter()
    .any(|start| text.starts_with(start))
}

/// Whether `path` is a thin one: nothing on it but the system's folders, the guesses and
/// `own`, Cellix's own folder, as launchd and a command run over SSH give. A PATH a terminal
/// gave has more, and is the shell's already.
pub fn thin(path: &OsStr, home: Option<&Path>, own: Option<&Path>) -> bool {
    let guessed = guessed(home);
    std::env::split_paths(path)
        .filter(|dir| !dir.as_os_str().is_empty())
        .all(|dir| system(&dir) || guessed.contains(&dir) || own == Some(dir.as_path()))
}

/// Two markers no startup file prints, around the PATH the shell is asked for.
pub fn markers() -> (String, String) {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let id = format!("{}_{nanos}", std::process::id());
    (
        format!("CELLIX_PATH_START_{id}"),
        format!("CELLIX_PATH_END_{id}"),
    )
}

/// What the shell runs: its PATH on a line between the markers. One `printf`, which sh, bash,
/// zsh and fish all have, and fish joins its PATH list with colons in quotes.
pub fn script(start: &str, end: &str) -> String {
    format!("printf '%s\\n' {start} \"$PATH\" {end}")
}

/// The PATH printed between the markers: the last start, as startup files may print anything
/// before it, and the first end after it. None where there's none, or it names no folder.
pub fn parse(out: &[u8], start: &str, end: &str) -> Option<OsString> {
    let find = |hay: &[u8], needle: &[u8]| hay.windows(needle.len()).position(|w| w == needle);
    let rfind = |hay: &[u8], needle: &[u8]| hay.windows(needle.len()).rposition(|w| w == needle);
    let from = rfind(out, start.as_bytes())? + start.len();
    let rest = &out[from..];
    let to = find(rest, end.as_bytes())?;
    let path = rest[..to].trim_ascii();
    let path = OsString::from(String::from_utf8_lossy(path).into_owned());
    std::env::split_paths(&path)
        .any(|dir| dir.is_absolute() || dir.starts_with("~"))
        .then_some(path)
}

/// What `read` takes from the person's entry in the user database, if they have one.
#[cfg(unix)]
fn account<T>(read: impl FnOnce(&libc::passwd) -> Option<T>) -> Option<T> {
    // SAFETY: getpwuid_r writes only into the buffers given, and the entry's strings point
    // into `buf`, which outlives their use in `read`.
    unsafe {
        let mut entry: libc::passwd = std::mem::zeroed();
        let mut buf = vec![0 as libc::c_char; 4096];
        let mut found: *mut libc::passwd = std::ptr::null_mut();
        let failed = libc::getpwuid_r(
            libc::getuid(),
            &mut entry,
            buf.as_mut_ptr(),
            buf.len(),
            &mut found,
        );
        (failed == 0 && !found.is_null())
            .then(|| read(&entry))
            .flatten()
    }
}

/// The person's own folder as the user database has it, whatever `HOME` says: a Cellix given
/// a home of its own still shares the machine with programs that keep to the real one.
#[cfg(target_os = "macos")]
pub fn account_home() -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let home = account(|entry| {
        // SAFETY: a string of the entry's, or null.
        (!entry.pw_dir.is_null()).then(|| unsafe {
            let dir = std::ffi::CStr::from_ptr(entry.pw_dir);
            PathBuf::from(std::ffi::OsStr::from_bytes(dir.to_bytes()))
        })
    })?;
    home.is_absolute().then_some(home)
}

/// The person's login shell: `SHELL`, or what the user database says, or `/bin/sh`.
#[cfg(unix)]
pub fn login_shell() -> PathBuf {
    if let Some(shell) = std::env::var_os("SHELL").map(PathBuf::from)
        && shell.is_absolute()
    {
        return shell;
    }
    let shell = account(|entry| {
        // SAFETY: a string of the entry's, or null.
        (!entry.pw_shell.is_null()).then(|| unsafe {
            let shell = std::ffi::CStr::from_ptr(entry.pw_shell);
            PathBuf::from(shell.to_string_lossy().into_owned())
        })
    });
    if let Some(shell) = shell
        && shell.is_absolute()
    {
        return shell;
    }
    "/bin/sh".into()
}

/// Asks `shell`, started as a login and interactive shell in `home`, for its PATH, giving it
/// `wait` to answer. Why not, where it can't be read.
#[cfg(unix)]
pub fn ask(shell: &Path, home: &Path, wait: Duration) -> Result<OsString, String> {
    let began = std::time::Instant::now();
    let result = probe(shell, home, wait, true);
    // An interactive startup may exit on a failed prompt with stdin closed.
    // The login profile alone can still give us PATH. Share the original deadline.
    match (result, wait.checked_sub(began.elapsed())) {
        (Err(_), Some(left)) if !left.is_zero() => probe(shell, home, left, false),
        (result, _) => result,
    }
}

#[cfg(unix)]
fn probe(shell: &Path, home: &Path, wait: Duration, interactive: bool) -> Result<OsString, String> {
    use std::io::Read;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let (start, end) = markers();
    let mut command = Command::new(shell);
    command.arg("-l");
    if interactive {
        command.arg("-i");
    }
    if std::env::var_os("TERM").is_none() {
        command.env("TERM", "dumb");
    }
    command
        .args(["-c", &script(&start, &end)])
        .current_dir(home)
        .env(ASKING_VAR, "1")
        .env_remove(VAR)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // SAFETY: setsid is async-signal-safe. A session of its own has no terminal, so an
    // interactive shell can't take the one Cellix runs in, or wait on it; and what its
    // startup files start can be ended with it, as one group.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("{} didn't start: {e}", shell.display()))?;
    let mut stdout = child.stdout.take().ok_or("no output")?;
    let (sent, said) = std::sync::mpsc::channel();
    let marks = (start.clone(), end.clone());
    std::thread::spawn(move || {
        // Done at the end marker, or the end of its output: something its startup files left
        // running in the background may hold that open long after.
        let mut out = Vec::new();
        let mut chunk = [0u8; 4096];
        while let Ok(n) = stdout.read(&mut chunk) {
            if n == 0 {
                break;
            }
            out.extend_from_slice(&chunk[..n]);
            if parse(&out, &marks.0, &marks.1).is_some() {
                break;
            }
        }
        let _ = sent.send(out);
    });
    let pid = child.id() as libc::pid_t;
    let out = said.recv_timeout(wait);
    // Whatever it started goes with it: something left holding its output would keep the
    // reading thread waiting.
    // SAFETY: killpg sends a signal to the group this child leads, which is its own.
    unsafe {
        libc::killpg(pid, libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
    let Ok(out) = out else {
        return Err(format!(
            "{} didn't answer in {} seconds",
            shell.display(),
            wait.as_secs()
        ));
    };
    parse(&out, &start, &end).ok_or_else(|| format!("{} printed no PATH", shell.display()))
}

/// One PATH from what was inherited, the shell's and the guesses. Folders the inherited PATH
/// holds beyond the system's come first, as a PATH set on purpose; then the shell's, in its
/// order; then the rest of the inherited; then the guesses. Absolute folders only, each once.
pub fn merge(inherited: Option<&OsStr>, shell: Option<&OsStr>, home: Option<&Path>) -> OsString {
    let fallback = OsStr::new("/usr/bin:/bin:/usr/sbin:/sbin");
    let folders = |value: &OsStr| {
        std::env::split_paths(value)
            .map(|dir| match (dir.strip_prefix("~"), home) {
                (Ok(rest), Some(home)) => home.join(rest),
                _ => dir,
            })
            .filter(|dir| dir.is_absolute())
            .collect::<Vec<_>>()
    };
    let inherited = folders(inherited.unwrap_or(fallback));
    let shell = folders(shell.unwrap_or_default());
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut add = |dir: &PathBuf| {
        let fits = !dir.as_os_str().as_encoded_bytes().contains(&b':');
        if fits && !dirs.contains(dir) {
            dirs.push(dir.clone());
        }
    };
    inherited
        .iter()
        .filter(|dir| !system(dir))
        .for_each(&mut add);
    shell.iter().for_each(&mut add);
    inherited.iter().for_each(&mut add);
    if inherited.is_empty() && shell.is_empty() {
        std::env::split_paths(fallback).for_each(|dir| add(&dir));
    }
    guessed(home).iter().for_each(&mut add);
    std::env::join_paths(dirs).expect("no folder holds the separator")
}

/// The PATH to run with and what `VAR` says of it: the login shell asked, and what it says
/// merged with what was inherited and the guesses.
#[cfg(unix)]
pub fn resolve(
    inherited: Option<&OsStr>,
    home: Option<&Path>,
    shell: &Path,
    wait: Duration,
) -> (OsString, String) {
    let asked = match home {
        Some(home) if home.is_dir() => ask(shell, home, wait),
        _ => Err("no home folder to ask from".to_string()),
    };
    let said = match &asked {
        Ok(_) => READ.to_string(),
        Err(why) => format!("{FAILED}{why}"),
    };
    let shell = asked.ok();
    (merge(inherited, shell.as_deref(), home), said)
}

/// What Cellix, started with a thin PATH and nothing having asked, runs with instead: the
/// login shell's merged in, and what `VAR` says of it. None where it has what it needs:
/// `said` is `VAR` as inherited.
#[cfg(unix)]
pub fn wanted(
    (path, said): (Option<&OsStr>, Option<&OsStr>),
    home: Option<&Path>,
    own: Option<&Path>,
    shell: &Path,
    wait: Duration,
) -> Option<(OsString, String)> {
    if said.is_some_and(|s| !s.is_empty()) {
        return None;
    }
    if !thin(path.unwrap_or_default(), home, own) {
        // A quoted tilde survives some startup files. Never look up an
        // executable under a workspace-relative directory named "~".
        return std::env::split_paths(path.unwrap_or_default())
            .any(|dir| dir.starts_with("~"))
            .then(|| (merge(path, None, home), READ.into()));
    }
    Some(resolve(path, home, shell, wait))
}

/// Whether the login shell's PATH couldn't be read, as `VAR` says: what agents' lists say.
pub fn failed(said: Option<&str>) -> bool {
    said.is_some_and(|s| s.starts_with(FAILED))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tests stand in a HOME of their own, as the preview does, and Vitrine doesn't follow it.
    #[test]
    #[cfg(target_os = "macos")]
    fn the_accounts_folder_is_not_the_home_this_cellix_was_given() {
        let home = account_home().expect("the person has an entry");
        assert!(home.is_dir(), "{home:?}");
        assert_ne!(Some(home.into_os_string()), std::env::var_os("HOME"));
    }

    #[test]
    #[cfg(unix)]
    fn paths_from_the_shell_and_launch_environment_expand_home_but_never_relative_tools() {
        let home = Path::new("/Users/Local User");
        let merged = merge(
            Some(OsStr::new("~/own/bin:./tools:/bin")),
            Some(OsStr::new("~/agents:~/own/bin:~other/tools:.:/bin")),
            Some(home),
        );
        let paths = std::env::split_paths(&merged).collect::<Vec<_>>();
        assert_eq!(
            &paths[..3],
            &[
                home.join("own/bin"),
                home.join("agents"),
                PathBuf::from("/bin")
            ]
        );
        assert!(paths.iter().all(|p| p.is_absolute()));
        assert_eq!(
            parse(b"start\n~/tools\nend", "start", "end"),
            Some("~/tools".into())
        );
        let expanded = wanted(
            (Some(OsStr::new("/full/path:~/node/bin:/bin")), None),
            Some(home),
            None,
            Path::new("/never/ask"),
            Duration::ZERO,
        )
        .unwrap();
        assert!(std::env::split_paths(&expanded.0).any(|p| p == home.join("node/bin")));
    }

    #[test]
    fn the_path_between_the_last_markers_is_read_whatever_startup_files_print() {
        let (start, end) = ("S_1", "E_1");
        let noise =
            b"Welcome!\nS_1 is a word here too\n\x1b]0;title\x07S_1\n/a/bin:/usr/bin\nE_1\nbye\n";
        assert_eq!(
            parse(noise, start, end).as_deref(),
            Some(OsStr::new("/a/bin:/usr/bin"))
        );
        // Through a terminal, lines end in \r\n.
        let crlf = b"S_1\r\n/b:/usr/bin\r\nE_1\r\n";
        assert_eq!(
            parse(crlf, start, end).as_deref(),
            Some(OsStr::new("/b:/usr/bin"))
        );
        for bad in [
            &b"no markers"[..],
            b"S_1\n/a/bin\n",
            b"S_1\n\nE_1\n",
            b"S_1\n$PATH\nE_1\n",
        ] {
            assert_eq!(
                parse(bad, start, end),
                None,
                "{:?}",
                String::from_utf8_lossy(bad)
            );
        }
        let script = script(start, end);
        assert_eq!(script, "printf '%s\\n' S_1 \"$PATH\" E_1");
        let (a, b) = markers();
        assert_ne!(a, b);
        assert!(a.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'));
    }

    #[test]
    fn the_shells_path_comes_before_the_guesses_and_a_chosen_folder_before_both() {
        let home = Path::new("/Users/Local User");
        let split = |p: &OsStr| std::env::split_paths(p).collect::<Vec<_>>();
        // From Finder: the shell's order, then the system's rest, then the guesses.
        let path = merge(
            Some(OsStr::new("/usr/bin:/bin:/usr/sbin:/sbin")),
            Some(OsStr::new(
                "/Users/Local User/.nvm/versions/node/v22/bin:/opt/homebrew/bin:/usr/bin:/bin",
            )),
            Some(home),
        );
        let dirs = split(&path);
        assert_eq!(
            dirs[0],
            Path::new("/Users/Local User/.nvm/versions/node/v22/bin")
        );
        assert_eq!(dirs[1], Path::new("/opt/homebrew/bin"));
        assert_eq!(dirs[2], Path::new("/usr/bin"));
        let at = |want: &str| dirs.iter().position(|d| d == Path::new(want)).unwrap();
        assert!(at("/usr/sbin") < at("/Users/Local User/.local/bin"));
        for dir in &dirs {
            assert_eq!(
                dirs.iter().filter(|d| *d == dir).count(),
                1,
                "{dir:?} twice"
            );
        }
        // A folder put on PATH on purpose stays first; relative ones go.
        let path = merge(
            Some(OsStr::new("/chosen/tools:/usr/bin::.")),
            Some(OsStr::new("/shell/bin:/usr/bin")),
            Some(home),
        );
        let dirs = split(&path);
        assert_eq!(
            &dirs[..3],
            [
                Path::new("/chosen/tools"),
                Path::new("/shell/bin"),
                Path::new("/usr/bin")
            ]
        );
        assert!(dirs.iter().all(|d| d.is_absolute()));
        // With no shell's, as before: what was inherited, then the guesses.
        let path = merge(None, None, Some(Path::new("/Users/invalid:name")));
        let dirs = split(&path);
        assert_eq!(dirs[0], Path::new("/usr/bin"));
        assert!(dirs.contains(&PathBuf::from("/opt/homebrew/bin")));
        assert!(!dirs.iter().any(|d| d.starts_with("/Users")));
    }

    #[test]
    fn a_thin_path_is_the_systems_and_the_guesses_alone() {
        let home = Some(Path::new("/home/dev"));
        let own = Some(Path::new("/home/dev/.local/share/cellix/desktop/v1/x"));
        for thin_one in [
            "/usr/bin:/bin:/usr/sbin:/sbin",
            "/home/dev/.local/share/cellix/desktop/v1/x:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/usr/games:/usr/local/games:/snap/bin",
            "/usr/bin:/bin:/home/dev/.local/bin:/opt/homebrew/bin:/System/Cryptexes/App/usr/bin",
            "",
        ] {
            assert!(thin(OsStr::new(thin_one), home, own), "{thin_one}");
        }
        for full in [
            "/home/dev/.nvm/versions/node/v22.1.0/bin:/usr/bin:/bin",
            "/home/dev/go/bin:/usr/bin",
        ] {
            assert!(!thin(OsStr::new(full), home, own), "{full}");
        }
        assert!(failed(Some("failed: zsh didn't answer in 5 seconds")));
        assert!(!failed(Some(READ)) && !failed(None));
    }

    #[test]
    fn nvm_versions_are_guessed_newest_first() {
        let home = tempfile::tempdir().unwrap();
        for version in ["v9.11.2", "v22.3.0", "v18.20.1"] {
            std::fs::create_dir_all(
                home.path()
                    .join(".nvm/versions/node")
                    .join(version)
                    .join("bin"),
            )
            .unwrap();
        }
        let dirs = guessed(Some(home.path()));
        let nvm: Vec<String> = dirs
            .iter()
            .filter(|d| d.starts_with(home.path().join(".nvm")))
            .map(|d| {
                d.parent()
                    .unwrap()
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(nvm, ["v22.3.0", "v18.20.1", "v9.11.2"]);
    }
}
